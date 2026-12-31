//! Agent registry.
//! Resolves built-in (claude/grok/codex/opencode) and custom agent definitions used when
//! building a worktree's agent launch command.

use crate::domain::config::{CustomAgentConfig, ProjectConfig};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentCapabilities {
    pub terminal: bool,
    pub in_app_chat: bool,
    pub conversation_history: bool,
    pub interrupt: bool,
    pub resume: bool,
    /// Can branch a new session off an existing one, keeping its history.
    /// Claude: `--resume <id> --fork-session`. Codex: `fork <id>`.
    pub fork: bool,
    /// Sebenza can choose the session id at launch, so it never has to discover it.
    /// Claude accepts `--session-id`; Codex assigns its own and must be polled for
    /// (`capture_new_session_id`).
    pub pinnable_session_id: bool,
    /// The agent's hook layer can *gate* a tool call — deny or allow it — rather than
    /// only observing after the fact. False for every current built-in: Claude's and
    /// Codex's hooks observe, and Codex's PermissionRequest only signals a lifecycle
    /// change. Reserved for an agent that can genuinely block.
    pub permission_interception: bool,
}

/// A built-in agent, i.e. one Sebenza knows how to launch, hook and read history for.
///
/// An enum rather than a `String` so every dispatch site is exhaustiveness-checked:
/// adding a variant turns each unhandled site into a compile error instead of a silent
/// fallthrough. That is the defect class that made Codex interrupt inoperable — see
/// `conversation_router`.
///
/// Third-party extensibility is *not* this type's job; that is
/// `AgentImplementation::Custom`, which stays data-driven via command templates.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BuiltinAgentId {
    Claude,
    Grok,
    Codex,
    Opencode,
}

impl BuiltinAgentId {
    /// Every built-in agent, in the order they are offered.
    pub const ALL: &'static [BuiltinAgentId] = &[
        BuiltinAgentId::Claude,
        BuiltinAgentId::Grok,
        BuiltinAgentId::Codex,
        BuiltinAgentId::Opencode,
    ];

    /// The stable wire/config id. Part of the ts-rest contract and of user config
    /// (`workspace.defaultAgent`), so these strings must not change.
    pub fn as_str(self) -> &'static str {
        match self {
            BuiltinAgentId::Claude => "claude",
            BuiltinAgentId::Grok => "grok",
            BuiltinAgentId::Codex => "codex",
            BuiltinAgentId::Opencode => "opencode",
        }
    }

    /// Human-facing label shown in the agent picker.
    pub fn label(self) -> &'static str {
        match self {
            BuiltinAgentId::Claude => "Claude",
            BuiltinAgentId::Grok => "Grok",
            BuiltinAgentId::Codex => "Codex",
            BuiltinAgentId::Opencode => "OpenCode",
        }
    }

    /// Parse a wire/config id. Case-sensitive; `None` for anything that is not a
    /// built-in (custom agent ids included).
    pub fn from_wire(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|a| a.as_str() == id)
    }
}

#[derive(Clone)]
pub enum AgentImplementation {
    /// A built-in agent Sebenza launches directly.
    Builtin(BuiltinAgentId),
    Custom(CustomAgentConfig),
}

#[derive(Clone)]
pub struct AgentDefinition {
    pub id: String,
    pub label: String,
    /// `"builtin"` | `"custom"`.
    pub kind: &'static str,
    pub capabilities: AgentCapabilities,
    pub implementation: AgentImplementation,
}

/// Per-agent capabilities, from verified behaviour. See the design's comparison table
/// and `spec.md` → *Verified findings*.
pub fn capabilities_for(id: BuiltinAgentId) -> AgentCapabilities {
    match id {
        BuiltinAgentId::Claude => AgentCapabilities {
            terminal: true,
            in_app_chat: true,
            conversation_history: true,
            interrupt: true,
            resume: true,
            fork: true,
            // `--session-id` lets Sebenza choose the id up front.
            pinnable_session_id: true,
            permission_interception: false,
        },
        // grok arrives incrementally, like opencode did: the terminal and hook-driven
        // status work as soon as the agent is registered, while chat and history depend on
        // the streaming provider and the updates.jsonl adapter landing in later phases.
        // Each flag is flipped by the phase that makes it true, so the UI never advertises
        // something that does not work yet.
        BuiltinAgentId::Grok => AgentCapabilities {
            terminal: true,
            // `--output-format streaming-messages-json` IS the Messages `stream-json` wire
            // format, so StreamProvider::Grok reuses `parse_claude_stream_line` verbatim
            // (verified against grok 1.0.5).
            in_app_chat: true,
            // The updates.jsonl adapter plus the pinned `-s` id and the SessionStart hook
            // round trip both landed.
            conversation_history: true,
            // The streaming provider kills the child process, same as claude's.
            interrupt: true,
            // `-r/--resume <id>`, or `-c/--continue` for the newest session in the cwd.
            resume: true,
            // `--resume <id> --fork-session`, the same shape as claude.
            fork: true,
            // `-s/--session-id <uuid>` pins a new session, so the id never has to be
            // discovered by polling.
            pinnable_session_id: true,
            // grok's PreToolUse hook genuinely CAN deny a tool call - it is the first
            // built-in that could claim this - but answering a permission prompt from the
            // dashboard needs a UI, not just a flag. Deferred; see TODO.md.
            permission_interception: false,
        },
        BuiltinAgentId::Codex => AgentCapabilities {
            terminal: true,
            in_app_chat: true,
            conversation_history: true,
            interrupt: true,
            resume: true,
            fork: true,
            // Codex assigns its own id; it must be discovered by polling.
            pinnable_session_id: false,
            permission_interception: false,
        },
        // opencode arrives incrementally: the terminal works as soon as the agent is
        // registered, while chat, history and lifecycle status depend on the generated
        // plugin and the export-based adapter landing later in this phase. Each flag is
        // flipped by the task that makes it true, so the UI never advertises something
        // that does not work yet.
        BuiltinAgentId::Opencode => AgentCapabilities {
            terminal: true,
            // Chat still needs a StreamProvider; history does not.
            in_app_chat: false,
            // Enabled by phase-2 tasks 5-7: the export-based adapter plus the
            // session.created -> agentctl -> runtime-state round trip.
            conversation_history: true,
            interrupt: false,
            // `-c` / `--session <id>` resume works from launch.
            resume: true,
            // `--fork` plus session.parent_id lineage.
            fork: true,
            // No pin flag, but `session.created` (plugin event) and `run --format json`
            // both surface the id at creation, so no polling is needed either.
            pinnable_session_id: true,
            // `permission.ask` has a mutable status in the plugin types, but
            // phase-0-task-2 could not observe it firing. Stays false until the
            // phase-3 spike proves it drivable.
            permission_interception: false,
        },
    }
}

/// The runtime whose agents Sebenza can chat with, interrupt and fork.
pub const HOST_RUNTIME: &str = "host";

/// Runtimes a worktree can launch any agent in, as a terminal at least.
pub const SUPPORTED_RUNTIMES: &[&str] = &[HOST_RUNTIME, "lxc", "apple"];

/// What `agent` can do in `runtime` (the `meta.json` value). The only source for server
/// checks, snapshots and the UI: outside the host an agent's process and sessions are out
/// of Sebenza's reach, so chat, interrupt and fork are off there. OpenCode's history lives
/// behind its service, which is equally unreachable. An unrecognised runtime is treated
/// like a container.
pub fn effective_capabilities(agent: &AgentDefinition, runtime: &str) -> AgentCapabilities {
    let mut caps = agent.capabilities.clone();
    if runtime != HOST_RUNTIME {
        caps.in_app_chat = false;
        caps.interrupt = false;
        caps.fork = false;
        if is_opencode(agent) {
            caps.conversation_history = false;
        }
    }
    caps
}

/// Whether this is the built-in OpenCode agent.
pub fn is_opencode(agent: &AgentDefinition) -> bool {
    matches!(
        agent.implementation,
        AgentImplementation::Builtin(BuiltinAgentId::Opencode)
    )
}

impl From<AgentCapabilities> for AgentCapabilitiesWire {
    fn from(c: AgentCapabilities) -> Self {
        AgentCapabilitiesWire {
            terminal: c.terminal,
            in_app_chat: c.in_app_chat,
            conversation_history: c.conversation_history,
            interrupt: c.interrupt,
            resume: c.resume,
            fork: c.fork,
            pinnable_session_id: c.pinnable_session_id,
            permission_interception: c.permission_interception,
        }
    }
}

fn builtin(id: BuiltinAgentId) -> AgentDefinition {
    AgentDefinition {
        id: id.as_str().to_string(),
        label: id.label().to_string(),
        kind: "builtin",
        capabilities: capabilities_for(id),
        implementation: AgentImplementation::Builtin(id),
    }
}

fn builtin_definitions() -> Vec<AgentDefinition> {
    BuiltinAgentId::ALL.iter().copied().map(builtin).collect()
}

fn build_custom_definition(id: &str, config: &CustomAgentConfig) -> AgentDefinition {
    AgentDefinition {
        id: id.to_string(),
        label: config.label.clone(),
        kind: "custom",
        capabilities: AgentCapabilities {
            terminal: true,
            in_app_chat: false,
            conversation_history: false,
            interrupt: false,
            resume: config.resume_command.is_some(),
            fork: false,
            pinnable_session_id: false,
            permission_interception: false,
        },
        implementation: AgentImplementation::Custom(config.clone()),
    }
}

/// Custom-agent ids that a built-in now shadows, so the caller can tell the user their
/// configuration has stopped taking effect.
///
/// This matters because it is a silent breaking change: `.ai/sebenza.example.yaml` used to
/// ship an `opencode:` custom agent, so anyone who started from it has an entry that the
/// filter in `list_agent_definitions` now discards. Reporting it is the difference between
/// "my custom command mysteriously stopped working" and an actionable message. The escape
/// hatch is to rename the key, since `agents` is keyed by an arbitrary string.
pub fn shadowed_custom_agent_ids(config: &ProjectConfig) -> Vec<String> {
    let mut ids: Vec<String> = config
        .agents
        .keys()
        .filter(|id| BuiltinAgentId::from_wire(id).is_some())
        .cloned()
        .collect();
    ids.sort();
    ids
}

/// Built-in agents followed by custom agents (sorted by label, then id),
/// excluding any custom entry that shadows a built-in id.
pub fn list_agent_definitions(config: &ProjectConfig) -> Vec<AgentDefinition> {
    let builtin_ids: std::collections::HashSet<&str> =
        BuiltinAgentId::ALL.iter().map(|a| a.as_str()).collect();
    let mut custom: Vec<(&String, &CustomAgentConfig)> = config
        .agents
        .iter()
        .filter(|(id, _)| !builtin_ids.contains(id.as_str()))
        .collect();
    custom.sort_by(|(l_id, l), (r_id, r)| l.label.cmp(&r.label).then_with(|| l_id.cmp(r_id)));

    let mut defs = builtin_definitions();
    defs.extend(
        custom
            .into_iter()
            .map(|(id, cfg)| build_custom_definition(id, cfg)),
    );
    defs
}

pub fn get_agent_definition(config: &ProjectConfig, agent_id: &str) -> Option<AgentDefinition> {
    list_agent_definitions(config)
        .into_iter()
        .find(|agent| agent.id == agent_id)
}

pub fn is_builtin_agent_id(agent_id: &str) -> bool {
    BuiltinAgentId::from_wire(agent_id).is_some()
}

/// Slug a label into a custom agent id (`[^a-z0-9]+` → `-`, trimmed), or `agent`.
pub fn normalize_custom_agent_id(label: &str) -> String {
    let lowered = label.trim().to_lowercase();
    let mut out = String::with_capacity(lowered.len());
    let mut prev_dash = false;
    for ch in lowered.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "agent".to_string()
    } else {
        trimmed
    }
}

// --- Wire types ---

pub use crate::domain::model::AgentCapabilitiesWire;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDetailsWire {
    pub id: String,
    pub label: String,
    pub kind: &'static str,
    pub capabilities: AgentCapabilitiesWire,
    pub supported_runtimes: Vec<&'static str>,
    // `.nullable()` in the contract → emit `null` (not omitted) for built-ins.
    pub start_command: Option<String>,
    pub resume_command: Option<String>,
}

fn to_details(agent: AgentDefinition) -> AgentDetailsWire {
    let (start_command, resume_command) = match &agent.implementation {
        AgentImplementation::Custom(config) => (
            Some(config.start_command.clone()),
            config.resume_command.clone(),
        ),
        AgentImplementation::Builtin(_) => (None, None),
    };
    AgentDetailsWire {
        id: agent.id,
        label: agent.label,
        kind: agent.kind,
        capabilities: agent.capabilities.into(),
        supported_runtimes: SUPPORTED_RUNTIMES.to_vec(),
        start_command,
        resume_command,
    }
}

pub fn list_agent_details(config: &ProjectConfig) -> Vec<AgentDetailsWire> {
    list_agent_definitions(config)
        .into_iter()
        .map(to_details)
        .collect()
}

pub fn get_agent_details(config: &ProjectConfig, agent_id: &str) -> Option<AgentDetailsWire> {
    get_agent_definition(config, agent_id).map(to_details)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidateCustomAgentResult {
    pub normalized_id: String,
    pub warnings: Vec<String>,
}

/// Warn about custom-agent commands that won't receive prompts / can't resume.
pub fn validate_custom_agent_input(
    label: &str,
    start_command: &str,
    resume_command: Option<&str>,
) -> ValidateCustomAgentResult {
    let mut warnings = Vec::new();
    if !start_command.contains("${PROMPT}") && !start_command.contains("${SYSTEM_PROMPT}") {
        warnings.push("Start command does not reference ${PROMPT} or ${SYSTEM_PROMPT}; initial prompts will not be passed automatically".to_string());
    }
    if resume_command.map(str::trim).unwrap_or("").is_empty() {
        warnings.push(
            "Resume command is not configured; reopening the worktree will restart the agent"
                .to_string(),
        );
    }
    ValidateCustomAgentResult {
        normalized_id: normalize_custom_agent_id(label),
        warnings,
    }
}

/// Config builders shared by tests in this crate.
#[cfg(test)]
pub mod tests_support {
    use crate::domain::config::*;
    use indexmap::IndexMap;
    use std::collections::HashMap;

    /// A ProjectConfig with no profiles, agents, services or hooks — the minimum that
    /// deserializes. Mutate the fields a test cares about.
    pub fn minimal_config() -> ProjectConfig {
        ProjectConfig {
            name: "p".to_string(),
            workspace: WorkspaceConfig {
                main_branch: "main".to_string(),
                worktree_root: "/wt".to_string(),
                default_agent: "claude".to_string(),
                auto_pull: AutoPullConfig {
                    enabled: false,
                    interval_seconds: 0,
                },
            },
            profiles: IndexMap::new(),
            agents: HashMap::new(),
            launchers: HashMap::new(),
            services: Vec::new(),
            startup_envs: HashMap::new(),
            integrations: IntegrationConfig {
                github: GitHubIntegrationConfig {
                    linked_repos: Vec::new(),
                    auto_remove_on_merge: false,
                },
            },
            lifecycle_hooks: LifecycleHooksConfig {
                post_create: None,
                pre_remove: None,
            },
            auto_name: None,
            oneshot: OneshotConfig {
                system_prompt: String::new(),
            },
        }
    }

    /// A custom agent definition; `resume` grants the resume capability.
    pub fn custom_agent(label: &str, resume: Option<&str>) -> CustomAgentConfig {
        CustomAgentConfig {
            label: label.to_string(),
            start_command: "run".to_string(),
            resume_command: resume.map(str::to_string),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::tests_support::{custom_agent, minimal_config};
    use super::*;

    fn config_with(agents: &[(&str, crate::domain::config::CustomAgentConfig)]) -> ProjectConfig {
        let mut c = minimal_config();
        for (id, cfg) in agents {
            c.agents.insert(id.to_string(), cfg.clone());
        }
        c
    }

    fn custom(label: &str, resume: Option<&str>) -> crate::domain::config::CustomAgentConfig {
        custom_agent(label, resume)
    }

    /// The verified per-agent capability matrix. `fork` and `pinnable_session_id` differ
    /// across the built-ins; `permission_interception` is false for all of them, because
    /// Claude's and Codex's hooks only observe, opencode's `permission.ask` was never seen
    /// firing, and grok's `PreToolUse` can deny but has no dashboard UI to answer with.
    #[test]
    fn builtin_capability_matrix_matches_verified_behaviour() {
        let config = config_with(&[]);
        let defs = list_agent_definitions(&config);

        let claude = defs
            .iter()
            .find(|d| d.id == "claude")
            .expect("claude is builtin");
        assert!(
            claude.capabilities.fork,
            "claude forks via --resume ID --fork-session"
        );
        assert!(
            claude.capabilities.pinnable_session_id,
            "claude accepts --session-id, so Sebenza can pin the id at launch"
        );
        assert!(
            !claude.capabilities.permission_interception,
            "claude hooks observe; they cannot deny a tool call"
        );

        let grok = defs
            .iter()
            .find(|d| d.id == "grok")
            .expect("grok is builtin");
        assert!(
            grok.capabilities.terminal,
            "the terminal works from registration"
        );
        assert!(
            grok.capabilities.resume,
            "`-r/--resume <id>` and `-c/--continue` both work from launch"
        );
        assert!(
            grok.capabilities.fork,
            "grok forks via --resume <id> --fork-session, the same shape as claude"
        );
        assert!(
            grok.capabilities.pinnable_session_id,
            "grok accepts -s/--session-id <uuid> for a new session, so the id is pinned at launch"
        );
        assert!(
            !grok.capabilities.permission_interception,
            "grok's PreToolUse CAN deny, but answering a prompt from the dashboard has no UI yet"
        );
        assert!(
            grok.capabilities.in_app_chat,
            "StreamProvider::Grok reuses the Messages stream-json parser"
        );
        assert!(
            grok.capabilities.conversation_history,
            "the updates.jsonl adapter and the pinned session id both landed"
        );
        assert!(
            grok.capabilities.interrupt,
            "the streaming provider kills the child, same as claude's"
        );

        let codex = defs
            .iter()
            .find(|d| d.id == "codex")
            .expect("codex is builtin");
        assert!(codex.capabilities.fork, "codex forks via `fork <id>`");
        assert!(
            !codex.capabilities.pinnable_session_id,
            "codex assigns its own session id, so it must be discovered by polling"
        );
        assert!(
            !codex.capabilities.permission_interception,
            "codex's PermissionRequest hook only signals; it cannot deny"
        );

        let oc = defs
            .iter()
            .find(|d| d.id == "opencode")
            .expect("opencode is builtin");
        assert!(
            oc.capabilities.terminal,
            "the terminal works from registration"
        );
        assert!(
            oc.capabilities.resume,
            "`-c` / `--session <id>` resume works from launch"
        );
        assert!(
            oc.capabilities.fork,
            "`--fork` plus session.parent_id lineage"
        );
        assert!(
            oc.capabilities.pinnable_session_id,
            "no pin flag, but session.created and `run --format json` both surface the id \
             at creation, so no polling is needed"
        );
        // These three are enabled by later tasks in this phase. They must stay false until
        // the code behind them exists, or the UI advertises features that do not work.
        assert!(
            !oc.capabilities.in_app_chat,
            "chat depends on the generated plugin + export adapter, not yet landed"
        );
        assert!(
            oc.capabilities.conversation_history,
            "the export-based adapter and the session.created round trip both landed"
        );
        assert!(
            !oc.capabilities.interrupt,
            "interrupt needs the streaming provider"
        );
        assert!(
            !oc.capabilities.permission_interception,
            "permission.ask was not observed firing (phase-0-task-2); gated on the phase-3 spike"
        );
    }

    #[test]
    fn a_custom_entry_shadowed_by_a_builtin_is_reported_not_silently_dropped() {
        // Anyone who started from the shipped example config has an `opencode:` entry.
        let config = config_with(&[
            ("opencode", custom("My OpenCode", Some("opencode -c"))),
            ("goose", custom("Goose", None)),
            ("mine", custom("Mine", None)),
        ]);
        // goose is NOT builtin in this track, so its entry still applies.
        assert_eq!(
            shadowed_custom_agent_ids(&config),
            vec!["opencode".to_string()]
        );

        // And the builtin wins in the listing, so the custom one really is inert.
        let defs = list_agent_definitions(&config);
        let oc = defs
            .iter()
            .find(|d| d.id == "opencode")
            .expect("opencode listed");
        assert_eq!(
            oc.kind, "builtin",
            "the builtin must win over the shadowed entry"
        );
        assert!(defs.iter().any(|d| d.id == "goose" && d.kind == "custom"));
        assert!(defs.iter().any(|d| d.id == "mine" && d.kind == "custom"));
    }

    /// Every new capability must be explicitly false for custom agents. The wire schema
    /// declares them non-optional booleans, so a missing field fails schema parse.
    #[test]
    fn custom_agents_declare_every_new_capability_as_false() {
        let config = config_with(&[("mine", custom("Mine", Some("resume")))]);
        let defs = list_agent_definitions(&config);
        let mine = defs
            .iter()
            .find(|d| d.id == "mine")
            .expect("custom agent listed");

        assert!(!mine.capabilities.fork);
        assert!(!mine.capabilities.pinnable_session_id);
        assert!(!mine.capabilities.permission_interception);
        // Unchanged pre-existing behaviour: resume is granted by a resume_command.
        assert!(mine.capabilities.resume);
        assert!(!mine.capabilities.in_app_chat);
    }

    /// The new fields must reach the frontend, not just exist in Rust: they are part of
    /// AgentCapabilitiesSchema in the ts-rest contract.
    #[test]
    fn new_capabilities_are_serialized_on_the_wire_in_camel_case() {
        let config = config_with(&[]);
        let details = get_agent_details(&config, "claude").expect("claude details");
        let json = serde_json::to_value(&details.capabilities).expect("serializes");

        for field in ["fork", "pinnableSessionId", "permissionInterception"] {
            assert!(
                json.get(field).is_some(),
                "wire payload must carry {field}; got {json}"
            );
        }
        assert_eq!(json.get("fork"), Some(&serde_json::json!(true)));
        assert_eq!(
            json.get("pinnableSessionId"),
            Some(&serde_json::json!(true))
        );
        assert_eq!(
            json.get("permissionInterception"),
            Some(&serde_json::json!(false))
        );
    }

    /// TS-03: chat, interrupt, history and fork per agent and runtime.
    #[test]
    fn effective_capabilities_match_the_design_table() {
        for id in BuiltinAgentId::ALL.iter().copied() {
            let agent = builtin(id);
            assert_eq!(effective_capabilities(&agent, "host"), agent.capabilities);
            for runtime in ["lxc", "apple", "docker", "something-new"] {
                let c = effective_capabilities(&agent, runtime);
                assert!(c.terminal && c.resume, "{id:?} {runtime}");
                assert!(!c.in_app_chat && !c.interrupt && !c.fork, "{id:?} {runtime}");
                assert_eq!(
                    c.conversation_history,
                    id != BuiltinAgentId::Opencode,
                    "{id:?} {runtime}"
                );
                assert!(!c.permission_interception);
            }
        }
        assert!(BuiltinAgentId::from_wire("agy").is_none());
    }
}
