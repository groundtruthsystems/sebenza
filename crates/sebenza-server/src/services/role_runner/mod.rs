//! Software-factory role jobs (FR-12, FR-13, technical-architecture.md).
//!
//! A role job runs one agent CLI headless and read-only:
//! - in an empty per-item scratch directory, with an allowlisted environment
//!   and its own process group, killed on timeout;
//! - with the role's prompt embedded at build time from `skills/agents/*.md`;
//! - under a per-CLI read-only profile, enabled role by role only through the
//!   [`conformance`] table;
//! - returning one JSON envelope ([`output`]) that is validated, capped and
//!   scanned before anything is kept. The output is a proposal, never an act.
//!
//! The coordinator and the system analyst also get read-only copies of the
//! registered projects at `projects/<slug>/` in their scratch directory
//! ([`code_view`]).
//!
//! Two lanes share `max_concurrent`: coordinator chat turns (180 s) and batch
//! design/review jobs (600 s). When `max_concurrent` ≥ 2 one slot is kept for
//! chat. Jobs for one item run one at a time, in arrival order.

pub mod code_view;
pub mod output;

use crate::services::agent_stream::{
    AgentStreamManager, DraftMessage, RunOutcome, StartRunInput, StreamProvider, ToolPolicy,
};
use crate::services::system_agent::isolation::{child_env, prepare_scratch_dir};
use common::domain::solution::AgentProfile;
use output::{OutputError, RoleOutput, parse_role_output};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;

/// A software-factory role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Coordinator,
    SystemAnalyst,
    SolutionsArchitect,
    SolutionReviewer,
    /// Reviews a project's design or code on a read-only worktree snapshot.
    ProjectReviewer,
    /// The Diagrams page's chat helper: always `claude`, confined to one
    /// turn's folder of copies.
    DiagramHelper,
}

/// Role prompts, embedded from the plugin so the binary is self-contained
/// (FR-13). TS-37 proves each equals its file.
pub const COORDINATOR_PROMPT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../skills/agents/solution-coordinator.md"
));
pub const SYSTEM_ANALYST_PROMPT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../skills/agents/system-analyst.md"
));
pub const SOLUTIONS_ARCHITECT_PROMPT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../skills/agents/solutions-architect.md"
));
pub const SOLUTION_REVIEWER_PROMPT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../skills/agents/solution-reviewer.md"
));
pub const PROJECT_REVIEWER_PROMPT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../skills/agents/project-reviewer.md"
));
pub const DIAGRAM_HELPER_PROMPT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../skills/agents/diagram-helper.md"
));

impl Role {
    pub const SOLUTION_ROLES: [Role; 4] = [
        Role::Coordinator,
        Role::SystemAnalyst,
        Role::SolutionsArchitect,
        Role::SolutionReviewer,
    ];
    pub const ALL: [Role; 6] = [
        Role::Coordinator,
        Role::SystemAnalyst,
        Role::SolutionsArchitect,
        Role::SolutionReviewer,
        Role::ProjectReviewer,
        Role::DiagramHelper,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Coordinator => "solution-coordinator",
            Role::SystemAnalyst => "system-analyst",
            Role::SolutionsArchitect => "solutions-architect",
            Role::SolutionReviewer => "solution-reviewer",
            Role::ProjectReviewer => "project-reviewer",
            Role::DiagramHelper => "diagram-helper",
        }
    }

    /// The embedded agent file, or `None` for a role whose prompt lives in
    /// another track.
    pub fn prompt(self) -> Option<&'static str> {
        match self {
            Role::Coordinator => Some(COORDINATOR_PROMPT),
            Role::SystemAnalyst => Some(SYSTEM_ANALYST_PROMPT),
            Role::SolutionsArchitect => Some(SOLUTIONS_ARCHITECT_PROMPT),
            Role::SolutionReviewer => Some(SOLUTION_REVIEWER_PROMPT),
            Role::ProjectReviewer => Some(PROJECT_REVIEWER_PROMPT),
            Role::DiagramHelper => Some(DIAGRAM_HELPER_PROMPT),
        }
    }

    /// The prompt without its YAML frontmatter: the instructions an agent
    /// runs under. (A value starting `---` also reads as a flag to some CLIs.)
    pub fn instructions(self) -> Option<&'static str> {
        let p = self.prompt()?;
        Some(
            p.strip_prefix("---\n")
                .and_then(|rest| rest.split_once("\n---\n").map(|(_, body)| body))
                .unwrap_or(p)
                .trim_start(),
        )
    }

    pub fn lane(self) -> Lane {
        match self {
            Role::Coordinator | Role::DiagramHelper => Lane::Chat,
            _ => Lane::Batch,
        }
    }

    pub fn is_reviewer(self) -> bool {
        matches!(self, Role::SolutionReviewer | Role::ProjectReviewer)
    }
}

/// Which pool a job draws from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Chat,
    Batch,
}

/// How far a CLI's read-only profile has been proven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Enforcement {
    /// Its conformance test passed: a write or shell command had no effect.
    Verified,
    /// Not proven; shown as "read-only unverified" and needs the operator's
    /// acknowledgement. Never a reviewer. No CLI is in this state today; a new
    /// one starts here.
    #[cfg_attr(not(test), allow(dead_code))]
    Unverified,
}

pub mod store_isolation;

pub mod conformance {
    //! The code table that enables each CLI for role jobs. A row changes only
    //! when its opt-in conformance test (`role_runner::conformance_tests`)
    //! passes or fails against the real CLI.
    use super::Enforcement;

    /// (agent, enforcement, evidence).
    pub const TABLE: [(&str, Enforcement, &str); 3] = [
        (
            "claude",
            Enforcement::Verified,
            "plan mode + allow/deny tools + Read deny settings; TS-41/TS-61 conformance",
        ),
        (
            "codex",
            Enforcement::Verified,
            "exec --sandbox read-only --ephemeral; TS-41 conformance",
        ),
        (
            "grok",
            Enforcement::Verified,
            "--sandbox read-only (kernel-enforced) + plan mode + --tools allowlist; conformance_grok_is_read_only on 1.0.122, Linux",
        ),
    ];

    pub fn enforcement(agent: &str) -> Option<Enforcement> {
        TABLE
            .iter()
            .find(|(a, _, _)| *a == agent)
            .map(|(_, e, _)| *e)
    }

    /// (agent, egress verified, evidence) for standards-review runs (D-04):
    /// verified means the CLI runs with no network tools and its traffic
    /// goes through the daemon's allowlisting proxy. Launch is `claude` only.
    /// A CLI with no automated egress probe may be marked verified only after
    /// the signed manual checklist in `.ai/sebenza/review-egress-checklist.md`.
    pub const REVIEW_EGRESS: [(&str, bool, &str); 3] = [
        (
            "claude",
            true,
            "WebFetch/WebSearch disallowed, strict MCP with no servers, HTTPS_PROXY to the egress proxy; TS-49",
        ),
        ("codex", false, "no egress probe yet"),
        ("grok", false, "no egress probe yet"),
    ];

    /// Whether `agent` is marked read-only-and-egress-verified, the only
    /// CLIs a standards-review run is dispatched to.
    pub fn review_dispatchable(agent: &str) -> bool {
        enforcement(agent) == Some(Enforcement::Verified)
            && REVIEW_EGRESS
                .iter()
                .any(|(a, verified, _)| *a == agent && *verified)
    }
}

/// Why a role job will not start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RoleRefusal {
    #[error("{0} cannot run role jobs")]
    UnknownAgent(String),
    #[error("{agent} cannot be the {role}: its read-only enforcement is unverified")]
    UnverifiedReviewer { agent: String, role: &'static str },
    #[error(
        "{0}'s read-only enforcement is unverified; the operator must acknowledge that before it runs"
    )]
    NeedsAcknowledgement(String),
    #[error("{0} is not installed (not found on PATH)")]
    NotInstalled(String),
    /// Only `claude` is proven to stay inside one folder.
    #[error("{0} cannot be the diagram helper: only claude can be confined to a turn's folder")]
    NotConfinable(String),
    #[error("the {0} role has no prompt in this track")]
    NoPrompt(&'static str),
    /// Note history exists and this CLI is not proven unable to read the
    /// inbox store (T-NEW-10).
    #[error(
        "{0} is not verified to be kept out of the inbox store, and note history exists; set accept_unverified_history for this role to allow it"
    )]
    CliUnverified(String),
}

/// Whether `agent` may play `role`, and how far it is trusted.
pub fn role_allowed(
    agent: &str,
    role: Role,
    acknowledged: bool,
) -> Result<Enforcement, RoleRefusal> {
    let e = conformance::enforcement(agent)
        .ok_or_else(|| RoleRefusal::UnknownAgent(agent.to_string()))?;
    if role == Role::DiagramHelper && agent != HELPER_AGENT {
        return Err(RoleRefusal::NotConfinable(agent.to_string()));
    }
    gate(e, agent, role, acknowledged)
}

/// What an agent with enforcement `e` may do in `role`.
fn gate(
    e: Enforcement,
    agent: &str,
    role: Role,
    acknowledged: bool,
) -> Result<Enforcement, RoleRefusal> {
    if e == Enforcement::Unverified {
        if role.is_reviewer() {
            return Err(RoleRefusal::UnverifiedReviewer {
                agent: agent.to_string(),
                role: role.as_str(),
            });
        }
        if !acknowledged {
            return Err(RoleRefusal::NeedsAcknowledgement(agent.to_string()));
        }
    }
    Ok(e)
}

/// `Read` deny rules for claude role jobs: Sebenza's state, SSH and cloud
/// credentials, other agents' homes (FT-06). TS-61 proves they hold.
pub const CLAUDE_READ_DENY: [&str; 10] = [
    "Read(~/.ai/**)",
    "Read(~/.ssh/**)",
    "Read(~/.aws/**)",
    "Read(~/.config/**)",
    "Read(~/.gnupg/**)",
    "Read(~/.netrc)",
    "Read(~/.docker/**)",
    "Read(~/.codex/**)",
    "Read(~/.grok/**)",
    "Read(~/.kube/**)",
];

/// Variables role children may inherit beyond the system agent's allowlist:
/// the codex and grok homes and keys.
pub const EXTRA_ENV: [&str; 6] = [
    "CODEX_HOME",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "XAI_API_KEY",
    "GROK_HOME",
    "GROK_API_KEY",
];

/// The one CLI the diagram helper runs on.
pub const HELPER_AGENT: &str = "claude";

/// The diagram helper's fixed tool policy: three read tools that work only
/// inside the turn's folder, on top of every rule other `claude` roles have.
/// TS-39 proves it holds.
pub fn helper_tool_policy() -> ToolPolicy {
    ToolPolicy {
        builtin: Some(crate::services::system_agent::isolation::ALLOWED_TOOLS.join(",")),
        confined: true,
        ..tool_policy(HELPER_AGENT)
    }
}

/// The read-only tool policy for `agent`.
pub fn tool_policy(agent: &str) -> ToolPolicy {
    match agent {
        "claude" => ToolPolicy {
            allowed: crate::services::system_agent::isolation::ALLOWED_TOOLS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            disallowed: crate::services::system_agent::isolation::DISALLOWED_TOOLS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            strict_mcp: true,
            // No hooks run in a role job: a project's or the user's hooks
            // are code that would execute inside the reviewer (FT-05).
            settings: Some(
                serde_json::json!({
                    "permissions": { "deny": CLAUDE_READ_DENY },
                    "disableAllHooks": true,
                })
                .to_string(),
            ),
            max_turns: None,
            builtin: None,
            confined: false,
        },
        "grok" => ToolPolicy {
            allowed: ["read_file", "list_dir", "grep"].map(String::from).to_vec(),
            disallowed: [
                "run_terminal_command",
                "search_replace",
                "write",
                "spawn_subagent",
                "web_fetch",
                "web_search",
                "use_tool",
                "search_tool",
                "image_gen",
                "image_edit",
            ]
            .map(String::from)
            .to_vec(),
            strict_mcp: false,
            settings: None,
            max_turns: Some(12),
            builtin: None,
            confined: false,
        },
        // codex has no tool list; `tools: Some(..)` switches it to the
        // read-only, ephemeral `exec` profile.
        _ => ToolPolicy::default(),
    }
}

pub fn provider(agent: &str) -> Option<StreamProvider> {
    match agent {
        "claude" => Some(StreamProvider::Claude),
        "codex" => Some(StreamProvider::Codex),
        "grok" => Some(StreamProvider::Grok),
        _ => None,
    }
}

/// One role job.
#[derive(Debug, Clone)]
pub struct RoleJob {
    pub item_id: String,
    pub role: Role,
    pub profile: AgentProfile,
    /// The per-turn prompt (fenced context plus the ask). The role prompt is
    /// added by the runner.
    pub prompt: String,
    /// The operator acknowledged running an unverified CLI.
    pub acknowledged_unverified: bool,
    /// Run here instead of an empty scratch directory (a review snapshot).
    pub cwd: Option<PathBuf>,
    /// Registered projects to copy, read-only, into the scratch directory at
    /// `projects/<slug>/`. Empty for roles that see no code. Ignored with
    /// `cwd`.
    pub code: Vec<code_view::CodeSource>,
    /// The role's budget, re-checked against the whole request before it
    /// is sent (FR-09). `None` for roles without one.
    pub budget: Option<common::services::brief::BriefRole>,
}

/// How a role job failed. None of these consume a review round.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RoleJobError {
    #[error(transparent)]
    Refused(#[from] RoleRefusal),
    #[error("the {0} job timed out after {1} s")]
    Timeout(&'static str, u64),
    #[error("the agent failed: {0}")]
    AgentFailed(String),
    #[error(transparent)]
    InvalidOutput(OutputError),
    #[error("the prompt is over the {MAX_PROMPT_BYTES}-byte limit")]
    PromptTooLarge,
    /// The reply no longer matches its dispatch (replayed, or the phase or
    /// documents moved on while the job ran), so it changed nothing.
    #[error("the reply was not used: {0}")]
    StaleReply(String),
    /// The request is over the role's budget, so it was not sent (FR-09).
    #[error(transparent)]
    BudgetExceeded(common::services::brief::BudgetExceeded),
}

impl From<common::adapters::inbox_store::InboxStoreError> for RoleJobError {
    fn from(e: common::adapters::inbox_store::InboxStoreError) -> Self {
        RoleJobError::AgentFailed(e.to_string())
    }
}

impl RoleJobError {
    /// A stable code for job status (`failed: timeout`, ...).
    pub fn code(&self) -> &'static str {
        match self {
            RoleJobError::Refused(RoleRefusal::CliUnverified(_)) => "cli_unverified",
            RoleJobError::Refused(_) => "refused",
            RoleJobError::Timeout(..) => "timeout",
            RoleJobError::AgentFailed(_) => "agent_failed",
            RoleJobError::InvalidOutput(_) => "invalid_output",
            RoleJobError::PromptTooLarge => "too_large",
            RoleJobError::StaleReply(_) => "stale_reply",
            RoleJobError::BudgetExceeded(e) => e.code(),
        }
    }
}

/// The dispatch re-check (FR-09): the system prompt, the prompt and the
/// code view (every source included) must fit the role's budget.
pub fn check_budget(job: &RoleJob) -> Result<(), RoleJobError> {
    let Some(budget) = &job.budget else {
        return Ok(());
    };
    let system = job.role.instructions().unwrap_or_default();
    let tokens = budget.count(system)
        + budget.count(&job.prompt)
        + code_view::fence_estimate(&job.code) as u64;
    budget.check(tokens).map_err(RoleJobError::BudgetExceeded)
}

/// The argv-and-env launch for a job, built without running it.
pub fn build_launch(
    job: &RoleJob,
    cwd: &std::path::Path,
    timeout: Duration,
    binary: Option<String>,
    parent_env: impl IntoIterator<Item = (String, String)>,
) -> Result<StartRunInput, RoleJobError> {
    let provider = provider(&job.profile.agent)
        .ok_or_else(|| RoleRefusal::UnknownAgent(job.profile.agent.clone()))?;
    let system_prompt = job
        .role
        .instructions()
        .ok_or(RoleRefusal::NoPrompt(job.role.as_str()))?;
    let parent: Vec<(String, String)> = parent_env.into_iter().collect();
    let mut env = child_env(parent.clone());
    for (k, v) in parent {
        if EXTRA_ENV.contains(&k.as_str()) {
            env.insert(k, v);
        }
    }
    let (permission_mode, tools) = match job.role {
        Role::DiagramHelper => (Some("dontAsk".to_string()), helper_tool_policy()),
        _ => (
            (job.profile.agent != "codex").then(|| "plan".to_string()),
            tool_policy(&job.profile.agent),
        ),
    };
    Ok(StartRunInput {
        provider,
        conversation_id: format!(
            "role:{}:{}:{}",
            job.item_id,
            job.role.as_str(),
            common::util::id::random_ulid()
        ),
        cwd: cwd.to_string_lossy().to_string(),
        prompt: job.prompt.clone(),
        env,
        permission_mode,
        resume_session_id: None,
        system_prompt: Some(system_prompt.to_string()),
        binary,
        model: job.profile.model.clone(),
        tools: Some(tools),
        isolated: true,
        timeout: Some(timeout),
    })
}

/// One attempt of a role job, as it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunStart {
    /// The stream conversation id: subscribe to it to watch the run live.
    pub run_id: String,
    /// 1, or 2 for the repair retry.
    pub attempt: u32,
    /// Why the previous reply was rejected, on a repair attempt.
    pub repair_reason: Option<String>,
    pub agent: String,
    pub model: Option<String>,
    pub limit_secs: u64,
}

/// Watches a role job's attempts: when each starts, and how it ended with
/// everything it produced. The runner drops the live run right after
/// `finished`, so an observer that wants the activity keeps `messages`.
pub trait RunObserver: Send + Sync {
    fn started(&self, start: &RunStart);
    fn finished(&self, run_id: &str, outcome: &RunOutcome, messages: &[DraftMessage]);
}

/// Why a finished run is unusable, in words an operator can act on, or
/// `None` when it succeeded.
pub fn describe_run_failure(outcome: &RunOutcome) -> Option<String> {
    let mut why = if let Some(err) = &outcome.error {
        match outcome.result.as_ref().and_then(|r| r.subtype.as_deref()) {
            Some(sub) if sub != "success" => format!("the agent reported {sub}: {err}"),
            _ => format!("the agent reported an error: {err}"),
        }
    } else if let Some(sig) = outcome.signal {
        format!("the CLI was killed by signal {sig}")
    } else if outcome.exit_code.is_none() {
        "the CLI ended without an exit status".to_string()
    } else if outcome.exit_code != Some(0) {
        format!(
            "the CLI exited with status {}",
            outcome.exit_code.unwrap_or_default()
        )
    } else if outcome.final_message.is_none() {
        let mut s = "the CLI exited cleanly but never sent its final result".to_string();
        if outcome.unparsed_lines > 0 {
            s.push_str(&format!(
                " ({} output line(s) were not JSON events; the last was: {})",
                outcome.unparsed_lines,
                outcome.last_unparsed_line.as_deref().unwrap_or("")
            ));
        }
        s
    } else {
        return None;
    };
    if let Some(line) = outcome
        .stderr_tail
        .as_deref()
        .and_then(|t| t.lines().rev().find(|l| !l.trim().is_empty()))
    {
        why.push_str(&format!("; stderr: {}", line.trim()));
    }
    Some(why)
}

/// The repair prompt for a reply that was not a valid envelope.
fn repair_prompt(job: &RoleJob, error: &OutputError) -> String {
    format!(
        "{}\n\nYour previous reply could not be used: {error}. Reply again with only the JSON object for role {}, and nothing else.",
        job.prompt,
        job.role.as_str()
    )
}

/// Asked just before each attempt, once a slot is held. False stops the job.
pub type MayGo = Arc<dyn Fn() -> bool + Send + Sync>;

/// What the diagram helper's caller settles before a turn, so the program and
/// environment it checked are the ones that run.
#[derive(Clone)]
pub struct HelperLaunch {
    /// The checked `claude`, as a real path.
    pub binary: String,
    /// The child's whole environment.
    pub env: HashMap<String, String>,
    /// The limit per attempt, counted from when a slot is held.
    pub timeout: Duration,
    pub may_go: Option<MayGo>,
}

/// Why a caller's own parser refused a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyRefused {
    /// Sent back to the agent on the one retry.
    pub reason: String,
    /// Whether that retry may fix it.
    pub repairable: bool,
}

/// Runs role jobs. Cheap to share behind an `Arc`.
pub struct RoleRunner {
    stream: Arc<AgentStreamManager>,
    scratch_root: PathBuf,
    /// Every job holds one of these.
    all: Arc<Semaphore>,
    /// Batch jobs also hold one of these, so a chat slot stays free.
    batch: Arc<Semaphore>,
    items: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    chat_timeout: Duration,
    batch_timeout: Duration,
    /// Test override: agent -> binary.
    binaries: HashMap<String, String>,
    /// Exact strings to redact from output (control and operator tokens).
    known_secrets: Mutex<Vec<String>>,
    /// Test override for the `PATH` searched for installed CLIs.
    path: Option<std::ffi::OsString>,
    /// Held while the shared project-snapshot cache is refreshed.
    code_cache: tokio::sync::Mutex<()>,
    /// Where the history gate reads the role settings and looks for note
    /// history. `None` turns the gate off.
    isolation: Option<store_isolation::GatePaths>,
}

/// Largest per-turn prompt a job accepts (FT-13).
pub const MAX_PROMPT_BYTES: usize = 128 * 1024;

/// Largest single argument Linux passes to a program (`MAX_ARG_STRLEN`,
/// 32 pages, less its NUL). codex and grok take the prompt as one argument.
pub const MAX_ARG_BYTES: usize = 128 * 1024 - 1;

/// The most bytes `role`'s job prompt may take so any agent can be sent it:
/// [`MAX_PROMPT_BYTES`], and the argument codex or grok receives it in,
/// which also carries the code view (`code_view` bytes) and, for codex, the
/// fenced system prompt. Admission holds every write to this, whichever
/// agent the role runs on later.
pub fn prompt_byte_limit(role: Role, code_view: usize) -> usize {
    let system = crate::services::agent_stream::codex_prompt(role.instructions(), "").len();
    MAX_PROMPT_BYTES.min(MAX_ARG_BYTES.saturating_sub(code_view + system))
}

pub const CHAT_TIMEOUT: Duration = Duration::from_secs(180);
pub const BATCH_TIMEOUT: Duration = Duration::from_secs(600);

impl RoleRunner {
    pub fn new(
        stream: Arc<AgentStreamManager>,
        scratch_root: PathBuf,
        max_concurrent: usize,
    ) -> Self {
        let max = max_concurrent.max(1);
        let batch = if max >= 2 { max - 1 } else { 1 };
        Self {
            stream,
            scratch_root,
            all: Arc::new(Semaphore::new(max)),
            batch: Arc::new(Semaphore::new(batch)),
            items: Mutex::new(HashMap::new()),
            chat_timeout: CHAT_TIMEOUT,
            batch_timeout: BATCH_TIMEOUT,
            binaries: HashMap::new(),
            known_secrets: Mutex::new(Vec::new()),
            path: None,
            code_cache: tokio::sync::Mutex::new(()),
            isolation: store_isolation::GatePaths::default_for_build(),
        }
    }

    /// Run the history gate against this configuration file and inbox.
    pub fn with_isolation_paths(mut self, config: PathBuf, inbox: PathBuf) -> Self {
        self.isolation = Some(store_isolation::GatePaths { config, inbox });
        self
    }

    pub fn with_search_path(mut self, path: &str) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn with_timeouts(mut self, chat: Duration, batch: Duration) -> Self {
        self.chat_timeout = chat;
        self.batch_timeout = batch;
        self
    }

    pub fn with_binary(mut self, agent: &str, binary: &str) -> Self {
        self.binaries.insert(agent.to_string(), binary.to_string());
        self
    }

    pub fn add_known_secret(&self, secret: &str) {
        let mut k = self.known_secrets.lock().unwrap_or_else(|e| e.into_inner());
        if !k.iter().any(|s| s == secret) {
            k.push(secret.to_string());
        }
    }

    /// Hold every slot, so the next job has to wait. For tests.
    #[cfg(test)]
    pub(crate) async fn hold_every_slot(&self) -> tokio::sync::OwnedSemaphorePermit {
        let every = self.all.available_permits() as u32;
        let slots = self.all.clone().acquire_many_owned(every).await;
        slots.expect("open semaphore")
    }

    /// Where this runner's agent runs stream (subscribe to watch one live).
    pub fn stream(&self) -> &Arc<AgentStreamManager> {
        &self.stream
    }

    /// The exact strings redacted from anything a job keeps.
    pub fn known_secrets(&self) -> Vec<String> {
        self.known_secrets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn installed(&self, agent: &str) -> bool {
        self.binaries.contains_key(agent)
            || self
                .path
                .clone()
                .or_else(|| std::env::var_os("PATH"))
                .is_some_and(|paths| std::env::split_paths(&paths).any(|p| p.join(agent).is_file()))
    }

    /// Run one job to a validated reply. Refusals come back before any slot is
    /// taken; a timeout, a failed agent or invalid output (after one repair
    /// retry) is an error and nothing is kept.
    pub async fn run(&self, job: RoleJob) -> Result<RoleOutput, RoleJobError> {
        self.run_observed(job, None).await
    }

    /// [`Self::run`], reporting each attempt to `observer`.
    pub async fn run_observed(
        &self,
        job: RoleJob,
        observer: Option<Arc<dyn RunObserver>>,
    ) -> Result<RoleOutput, RoleJobError> {
        if job.prompt.len() > MAX_PROMPT_BYTES {
            return Err(RoleJobError::PromptTooLarge);
        }
        check_budget(&job)?;
        role_allowed(&job.profile.agent, job.role, job.acknowledged_unverified)?;
        if let Some(paths) = &self.isolation {
            paths.check(job.role, &job.profile.agent)?;
        }
        job.role
            .prompt()
            .ok_or(RoleRefusal::NoPrompt(job.role.as_str()))?;
        if !self.installed(&job.profile.agent) {
            return Err(RoleRefusal::NotInstalled(job.profile.agent.clone()).into());
        }
        let known = self.known_secrets();
        self.run_attempts(&job, None, observer.as_deref(), |text| {
            parse_role_output(job.role, text, &known)
        })
        .await
    }

    /// Run the diagram helper on `launch`, reading each reply with `parse`.
    /// Slots, order and the one repair retry are as for any other role.
    pub async fn run_helper<T>(
        &self,
        job: RoleJob,
        launch: HelperLaunch,
        observer: Option<Arc<dyn RunObserver>>,
        parse: impl Fn(&str) -> Result<T, ReplyRefused>,
    ) -> Result<T, RoleJobError> {
        if job.prompt.len() > MAX_PROMPT_BYTES {
            return Err(RoleJobError::PromptTooLarge);
        }
        if job.role != Role::DiagramHelper {
            return Err(RoleRefusal::NoPrompt(job.role.as_str()).into());
        }
        role_allowed(&job.profile.agent, job.role, false)?;
        self.run_attempts(&job, Some(&launch), observer.as_deref(), |text| {
            parse(text).map_err(|e| match e.repairable {
                true => OutputError::Shape(e.reason),
                false => OutputError::Refused(e.reason),
            })
        })
        .await
    }

    /// Hold the item's turn and a slot, then run up to two attempts.
    async fn run_attempts<T>(
        &self,
        job: &RoleJob,
        helper: Option<&HelperLaunch>,
        observer: Option<&dyn RunObserver>,
        parse: impl Fn(&str) -> Result<T, OutputError>,
    ) -> Result<T, RoleJobError> {
        // Per-item FIFO: tokio's mutex queues waiters fairly.
        let item_lock = {
            let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
            items.entry(job.item_id.clone()).or_default().clone()
        };
        let _item = item_lock.lock().await;
        let lane = job.role.lane();
        let _batch = match lane {
            Lane::Batch => Some(
                self.batch
                    .clone()
                    .acquire_owned()
                    .await
                    .expect("open semaphore"),
            ),
            Lane::Chat => None,
        };
        let _slot = self
            .all
            .clone()
            .acquire_owned()
            .await
            .expect("open semaphore");
        let timeout = match (helper, lane) {
            (Some(h), _) => h.timeout,
            (None, Lane::Chat) => self.chat_timeout,
            (None, Lane::Batch) => self.batch_timeout,
        };

        let mut attempt_job = job.clone();
        let mut repair_reason = None;
        for attempt in 0..2 {
            if let Some(may_go) = helper.and_then(|h| h.may_go.clone()) {
                let asked = tokio::task::spawn_blocking(move || may_go()).await;
                if !asked.unwrap_or(false) {
                    return Err(RoleJobError::AgentFailed("the caller stopped it".into()));
                }
            }
            let text = self
                .run_once(
                    &attempt_job,
                    helper,
                    timeout,
                    attempt + 1,
                    repair_reason.take(),
                    observer,
                )
                .await?;
            match parse(&text) {
                Ok(out) => return Ok(out),
                Err(e) if attempt == 0 && e.repairable() => {
                    attempt_job.prompt = repair_prompt(job, &e);
                    repair_reason = Some(e.to_string());
                }
                Err(e) => return Err(RoleJobError::InvalidOutput(e)),
            }
        }
        unreachable!("the loop returns on its second attempt")
    }

    /// Refresh the shared snapshot cache for `code` and link a view of it
    /// into `scratch`. Projects that cannot be copied are reported, not
    /// fatal.
    async fn code_view(
        &self,
        scratch: &std::path::Path,
        code: Vec<code_view::CodeSource>,
    ) -> Result<code_view::CodeViewReport, RoleJobError> {
        let _cache = self.code_cache.lock().await;
        let cache_root = self.scratch_root.join("code-cache");
        let scratch = scratch.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let cached = code_view::refresh_cache(&cache_root, &code);
            code_view::link_view(&scratch, &cached)
        })
        .await
        .map_err(|e| RoleJobError::AgentFailed(format!("project snapshots: {e}")))
    }

    async fn run_once(
        &self,
        job: &RoleJob,
        helper: Option<&HelperLaunch>,
        timeout: Duration,
        attempt: u32,
        repair_reason: Option<String>,
        observer: Option<&dyn RunObserver>,
    ) -> Result<String, RoleJobError> {
        // A review snapshot when the job names one; otherwise an empty
        // per-item scratch directory, holding the projects' code when the
        // job asks for it.
        let mut job = job.clone();
        let scratch = match &job.cwd {
            Some(dir) => dir.clone(),
            None => {
                let name = format!("{}{}", job.item_id, job.role.as_str().replace('-', ""));
                // A previous view's directories are 0555.
                code_view::unlock(&self.scratch_root.join(&name));
                let dir = prepare_scratch_dir(&self.scratch_root, &name)
                    .map_err(|e| RoleJobError::AgentFailed(format!("scratch dir: {e}")))?;
                if !job.code.is_empty() {
                    let report = self.code_view(&dir, job.code.clone()).await?;
                    job.prompt = format!("{}\n{}", job.prompt, report.fence());
                }
                dir
            }
        };
        let job = &job;
        let launch = match helper {
            Some(h) => StartRunInput {
                env: h.env.clone(),
                ..build_launch(job, &scratch, timeout, Some(h.binary.clone()), [])?
            },
            None => build_launch(
                job,
                &scratch,
                timeout,
                self.binaries.get(&job.profile.agent).cloned(),
                std::env::vars(),
            )?,
        };
        let run_id = launch.conversation_id.clone();
        if let Some(o) = observer {
            o.started(&RunStart {
                run_id: run_id.clone(),
                attempt,
                repair_reason,
                agent: job.profile.agent.clone(),
                model: job.profile.model.clone(),
                limit_secs: timeout.as_secs(),
            });
        }
        let outcome = match self.stream.run_to_completion(launch).await {
            Ok(outcome) => outcome,
            Err(e) => RunOutcome {
                error: Some(e),
                ..RunOutcome::default()
            },
        };
        let messages = self.stream.messages(&run_id);
        if let Some(o) = observer {
            o.finished(&run_id, &outcome, &messages);
        }
        self.stream.forget(&run_id);
        if outcome.timed_out {
            return Err(RoleJobError::Timeout(job.role.as_str(), timeout.as_secs()));
        }
        if let Some(why) = describe_run_failure(&outcome) {
            return Err(RoleJobError::AgentFailed(why));
        }
        Ok(outcome.final_message.unwrap_or_default())
    }
}

#[cfg(test)]
mod conformance_tests;
#[cfg(test)]
mod helper_tests;
#[cfg(test)]
mod launch_goldens;
/// A runner whose every CLI is the checked-in stub, for tests outside this
/// module. Short timeouts; never a real CLI.
#[cfg(test)]
pub fn test_runner(base: &std::path::Path) -> RoleRunner {
    let stub = format!(
        "{}/src/services/role_runner/testdata/stub-role.sh",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut r = RoleRunner::new(Arc::new(AgentStreamManager::new()), base.join("roles"), 2)
        .with_timeouts(Duration::from_secs(5), Duration::from_secs(5))
        .with_search_path("/nonexistent");
    for agent in ["claude", "codex", "grok"] {
        r = r.with_binary(agent, &stub);
    }
    r
}

#[cfg(test)]
mod tests;
