use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const WORKTREE_META_SCHEMA_VERSION: i32 = 1;
pub const WORKTREE_ARCHIVE_STATE_VERSION: i32 = 1;
pub const OPEN_SESSIONS_STATE_VERSION: i32 = 1;
pub const ROOT_TAB_ID: &str = "root";
/// The worktree's reviewer/test agent tab. Fixed id: there is at most one.
pub const REVIEWER_TAB_ID: &str = "reviewer";
/// The always-present operator shell tab.
pub const TERMINAL_TAB_ID: &str = "terminal";
/// Label of the root tab: the worktree's work agent.
pub const ROOT_TAB_LABEL: &str = "Work";

/// `WorktreeMeta::agent` value for the repository's own checkout, which runs no
/// agent.
///
/// A sentinel rather than making the field `Option<String>`: that would change the
/// on-disk shape of *every* existing `meta.json` to `"agent": null`, which an older
/// binary cannot deserialize — it would then read the worktree as unmanaged and
/// overwrite its meta. The sentinel never reaches the UI, because reconciliation
/// forces `agent_name: None` for the main entry.
pub const MAIN_REPO_AGENT_SENTINEL: &str = "none";

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeConversationProvider {
    #[serde(rename = "codexAppServer")]
    CodexAppServer,
    #[serde(rename = "claudeCode")]
    ClaudeCode,
    /// Bare `grok`, following `opencode`: the codex/claude names identify a *transport*
    /// (an app server, a CLI protocol) where more than one existed. grok needs no such
    /// distinction, so the agent id is the provider id.
    #[serde(rename = "grok")]
    Grok,
    #[serde(rename = "opencode")]
    Opencode,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "provider")]
pub enum WorktreeConversationMeta {
    #[serde(rename = "codexAppServer")]
    Codex {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        cwd: String,
        #[serde(rename = "lastSeenAt")]
        last_seen_at: String,
        #[serde(rename = "threadId")]
        thread_id: String,
    },
    #[serde(rename = "claudeCode")]
    Claude {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        cwd: String,
        #[serde(rename = "lastSeenAt")]
        last_seen_at: String,
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    /// grok records the id Sebenza pinned with `-s` at launch, cross-checked against the id
    /// its SessionStart hook reports.
    #[serde(rename = "grok")]
    Grok {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        cwd: String,
        #[serde(rename = "lastSeenAt")]
        last_seen_at: String,
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    /// opencode records the id Sebenza was told at launch, because it cannot be
    /// discovered afterwards: `project_id` is per-repository and `opencode session list`
    /// has no directory column, so neither identifies this worktree's session.
    #[serde(rename = "opencode")]
    Opencode {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        cwd: String,
        #[serde(rename = "lastSeenAt")]
        last_seen_at: String,
        #[serde(rename = "sessionId")]
        session_id: String,
    },
}

impl WorktreeConversationMeta {
    pub fn conversation_session_id(&self) -> &str {
        match self {
            Self::Codex { thread_id, .. } => thread_id,
            Self::Claude { session_id, .. } => session_id,
            Self::Grok { session_id, .. } => session_id,
            Self::Opencode { session_id, .. } => session_id,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeTabKind {
    Root,
    /// A continuation of the root conversation, so it is bound to the worktree's
    /// own agent and needs session-id discovery to exist.
    Fork,
    /// A plain managed shell — no agent.
    Shell,
    /// A *fresh* session of any configured agent, built-in or custom. Unlike a
    /// fork it starts a new conversation, so it carries no session lineage and
    /// can run an agent other than the worktree's own.
    Agent,
    /// The worktree's reviewer/test agent (`WorktreeMeta::reviewer`): a fresh,
    /// long-lived session that reviews the work agent's output on request.
    Reviewer,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeTab {
    pub tab_id: String,
    pub kind: WorktreeTabKind,
    pub label: String,
    pub seq: Option<i32>,
    pub session_id: Option<String>,
    // `paneId` is `.optional()` in the contract (omitted when absent), not nullable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
    /// The agent whose session runs in this tab's pane. `None` on shell tabs and
    /// on tabs written before per-tab agents existed; readers must fall back to
    /// `WorktreeMeta::agent` via `tab_logic::tab_agent_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeSource {
    Ui,
    Oneshot,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OneshotMeta {
    pub auto_close_on_done: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeMeta {
    pub schema_version: i32,
    pub worktree_id: String,
    pub branch: String,
    pub label: Option<String>,
    pub base_branch: Option<String>,
    pub created_at: String,
    pub profile: String,
    pub agent: String,
    pub runtime: String, // "host" | "docker" | "lxc" | "apple"
    pub startup_env_values: HashMap<String, String>,
    pub allocated_ports: HashMap<String, u16>,
    pub source: Option<WorktreeSource>,
    pub oneshot: Option<OneshotMeta>,
    pub conversation: Option<WorktreeConversationMeta>,
    pub agent_terminal_stale: Option<bool>,
    pub tabs: Option<Vec<WorktreeTab>>,
    pub active_tab_id: Option<String>,
    pub fork_counter: Option<i32>,
    /// The model the work agent runs; unset uses the agent's default. Additive:
    /// absent on metas written before work/reviewer pairs existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_model: Option<String>,
    /// The worktree's independent reviewer/test agent. `None` on older metas and
    /// on the main checkout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<crate::domain::solution::AgentProfile>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedWorktreeEntry {
    pub path: String,
    pub archived_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeArchiveState {
    pub schema_version: i32,
    pub entries: Vec<ArchivedWorktreeEntry>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OpenSessionsState {
    pub schema_version: i32,
    pub saved_at: String,
    pub branches: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeStoragePaths {
    pub git_dir: String,
    pub sebenza_dir: String,
    pub meta_path: String,
    pub runtime_env_path: String,
    pub control_env_path: String,
    pub prs_path: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AgentLifecycle {
    Closed,
    Starting,
    Running,
    Idle,
    /// Blocked mid-turn on a permission decision the agent is showing in its own UI.
    ///
    /// Distinct from `Idle` on purpose: both mean "this worktree wants you", but they call
    /// for different actions — `Idle` wants your next prompt, this wants you to approve or
    /// reject something already proposed. With many parallel worktrees, that difference is
    /// the difference between a legible queue and a wall of identical "waiting" badges.
    ///
    /// Sebenza cannot answer the prompt for you: opencode's `permission.ask` hook does not
    /// fire (verified on 1.18.9), so this state is observational only.
    AwaitingPermission,
    /// Sebenza cannot tell: the agent's own status source is unreachable (the OpenCode
    /// service is down, or the agent runs in a container). Never means finished.
    Unknown,
    Stopped,
    Error,
}

/// Whether a worktree is waiting on an explicit human response, independent of
/// [`AgentLifecycle`].
///
/// Provider-neutral on purpose. It is not merely a restatement of
/// `AwaitingPermission`: an agent that asks a free-text question is still `Running`,
/// so the lifecycle alone cannot express "this one needs a human". Keeping the answer
/// in one field means the dashboard reads a single signal rather than unioning two
/// orthogonal concepts.
///
/// Set only from observable runtime events. Never inferred from idleness, CI/PR state,
/// errors, or unread notifications — a false "needs you" badge is worse than none.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgentFeedbackState {
    /// Nothing is waiting on the user.
    #[default]
    None,
    /// Blocked on a permission decision the agent is showing in its own UI.
    PermissionRequest,
    /// The agent asked a free-text question awaiting a human answer.
    ///
    /// Reserved. No built-in adapter can observe such an event today, so nothing sets
    /// this yet; consumers must still render it correctly if it ever appears.
    UserQuestion,
}

impl AgentFeedbackState {
    /// The stable wire/log spelling, matching what serde emits.
    ///
    /// Shared by the snapshot mapping and the transition log so the two can never
    /// disagree about what a state is called.
    pub fn as_str(self) -> &'static str {
        match self {
            AgentFeedbackState::None => "none",
            AgentFeedbackState::PermissionRequest => "permission_request",
            AgentFeedbackState::UserQuestion => "user_question",
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GitWorktreeRuntimeState {
    pub exists: bool,
    pub branch: String,
    pub dirty: bool,
    pub ahead_count: i32,
    pub current_commit: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SessionRuntimeState {
    pub exists: bool,
    pub session_name: Option<String>,
    pub window_name: String,
    pub pane_count: i32,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AgentRuntimeState {
    pub runtime: String, // "host" | "docker" | "lxc" | "apple"
    pub lifecycle: AgentLifecycle,
    /// Written in the same `apply_event` arm as `lifecycle`, never from a separate path,
    /// so the two cannot drift apart.
    #[serde(default)]
    pub feedback_state: AgentFeedbackState,
    pub last_started_at: Option<String>,
    pub last_event_at: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ServiceRuntimeState {
    pub name: String,
    pub port: Option<u16>,
    pub running: bool,
    pub url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PrComment {
    pub r#type: String, // "comment" | "inline"
    pub author: String,
    pub body: String,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub line: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_hunk: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_reply: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CiCheck {
    pub name: String,
    pub status: String, // "pending" | "success" | "failed" | "skipped"
    pub url: Option<String>,
    pub run_id: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PrEntry {
    pub repo: String,
    pub number: i32,
    pub state: String, // "open" | "closed" | "merged"
    pub url: String,
    pub updated_at: String,
    pub ci_status: String, // "none" | "pending" | "success" | "failed"
    pub ci_checks: Vec<CiCheck>,
    pub comments: Vec<PrComment>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeCreationPhase {
    CreatingWorktree,
    PreparingRuntime,
    RunningPostCreateHook,
    StartingSession,
    Reconciling,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CreatingWorktreeState {
    pub branch: String,
    pub base_branch: Option<String>,
    pub path: String,
    pub profile: Option<String>,
    pub agent_name: Option<String>,
    pub phase: WorktreeCreationPhase,
    pub source: WorktreeSource,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeCreationSnapshot {
    pub phase: WorktreeCreationPhase,
}

/// Whether an entry is the repository's own checkout or a linked worktree.
///
/// The main checkout is a real, openable session but is not a worktree anyone may
/// merge, archive or remove — this discriminator is what the guards key off.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeKind {
    Main,
    #[default]
    Linked,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ManagedWorktreeRuntimeState {
    pub worktree_id: String,
    pub kind: WorktreeKind,
    pub branch: String,
    pub label: Option<String>,
    pub base_branch: Option<String>,
    pub path: String,
    pub profile: Option<String>,
    pub agent_name: Option<String>,
    pub source: WorktreeSource,
    pub oneshot: Option<OneshotMeta>,
    pub agent_terminal_stale: bool,
    pub tabs: Vec<WorktreeTab>,
    pub active_tab_id: Option<String>,
    pub git: GitWorktreeRuntimeState,
    pub session: SessionRuntimeState,
    pub agent: AgentRuntimeState,
    pub services: Vec<ServiceRuntimeState>,
    pub prs: Vec<PrEntry>,
    /// Session id reported by the agent at creation, for agents whose id cannot be
    /// discovered from disk afterwards (opencode). `None` for claude/codex, whose ids are
    /// recovered by scanning their session logs.
    pub reported_session_id: Option<String>,
}

/// An agent's capabilities on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCapabilitiesWire {
    pub terminal: bool,
    pub in_app_chat: bool,
    pub conversation_history: bool,
    pub interrupt: bool,
    pub resume: bool,
    pub fork: bool,
    pub pinnable_session_id: bool,
    pub permission_interception: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeSnapshot {
    pub branch: String,
    pub kind: WorktreeKind,
    pub label: Option<String>,
    // `baseBranch` is `.optional()` in the contract (omitted when absent), not nullable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    pub path: String,
    pub dir: String,
    pub archived: bool,
    pub profile: Option<String>,
    pub agent_name: Option<String>,
    pub agent_label: Option<String>,
    pub agent_terminal_stale: bool,
    pub mux: bool,
    pub dirty: bool,
    pub unpushed: bool,
    pub pane_count: i32,
    pub status: String,
    /// Whether a human is being waited on, which `status` cannot express on its own:
    /// an agent asking a free-text question is still `running`.
    ///
    /// `#[serde(default)]` so a payload from a server predating the field loads as
    /// `None` instead of being rejected.
    #[serde(default)]
    pub feedback_state: AgentFeedbackState,
    /// What this worktree's agent can do where it runs. `None` without a known agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<AgentCapabilitiesWire>,
    pub elapsed: String,
    pub services: Vec<ServiceRuntimeState>,
    pub prs: Vec<PrEntry>,
    pub creation: Option<WorktreeCreationSnapshot>,
    pub source: WorktreeSource,
    pub oneshot: Option<OneshotMeta>,
    pub tabs: Vec<WorktreeTab>,
    pub active_tab_id: Option<String>,
    /// Session id the agent reported at creation, for agents whose id cannot be recovered
    /// from disk (opencode). Not serialized to the frontend: it is an internal correlation
    /// key, and adding it to the wire contract would expand the surface for no UI benefit.
    #[serde(skip)]
    pub reported_session_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSnapshot {
    pub project: ProjectInfo,
    pub worktrees: Vec<WorktreeSnapshot>,
    pub notifications: Vec<NotificationView>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub name: String,
    pub main_branch: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NotificationView {
    pub id: i64,
    pub branch: String,
    pub r#type: String, // "agent_stopped" | "pr_opened" | "runtime_error" | "worktree_auto_removed" | "inbox_request"
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub timestamp: i64,
}

/// Version 2 adds `priority` and `priority_source`; version 3 splits the body
/// into typed notes ([`crate::domain::note_codec`]); version 4 adds `kind` and
/// `factory` ([`crate::domain::solution`]). Readers accept any version; the
/// store refuses to write a draft whose version is newer than this.
pub const INBOX_DRAFT_SCHEMA_VERSION: i32 = 4;

/// The version a plain note is stamped with. v4 is stamped lazily, only on
/// items that use a v4 field, so legacy notes stay writable by older binaries.
pub const NOTE_DRAFT_SCHEMA_VERSION: i32 = 3;

/// Inbox item priority, `P0` most urgent. Orders `P0 < P1 < P2 < P3`.
#[derive(
    Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default,
)]
pub enum Priority {
    P0,
    P1,
    #[default]
    P2,
    P3,
}

/// Who last set an item's priority. An operator value is sticky: the system
/// agent may only write priority while the source is `Agent`.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PrioritySource {
    #[default]
    Agent,
    Operator,
}

/// Inbox draft status in on-disk YAML (`Draft` / `Promoted` / `Dropped`).
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub enum DraftStatus {
    Draft,
    Promoted,
    Dropped,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct ProjectRef {
    pub path: String,
}

/// Hash of the markdown body, used to detect concurrent edits. Not stored in
/// frontmatter — computed from the body bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRevision {
    pub body_hash: String,
}

impl FileRevision {
    pub fn of_body(body: &str) -> Self {
        use sha1::{Digest, Sha1};
        let digest = Sha1::digest(body.as_bytes());
        Self {
            body_hash: hex::encode(digest),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct InboxDraftFrontmatter {
    pub schema_version: i32,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectRef>,
    pub status: DraftStatus,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub conversions: Vec<serde_yaml::Value>,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default)]
    pub priority_source: PrioritySource,
    /// v4: absent means a note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::domain::solution::DraftKind>,
    /// v4: per-item agent profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub factory: Option<crate::domain::solution::FactoryOverrides>,
    /// Keys this binary does not know, kept so a rewrite never drops them.
    #[serde(flatten, default)]
    pub extra: serde_yaml::Mapping,
}

impl InboxDraftFrontmatter {
    pub fn kind(&self) -> crate::domain::solution::DraftKind {
        self.kind.unwrap_or_default()
    }

    /// The lowest version that can hold this frontmatter: 4 for a solution
    /// item or one with factory overrides, else 3.
    pub fn required_schema_version(&self) -> i32 {
        let solution = self.kind() == crate::domain::solution::DraftKind::Solution;
        let overrides = self.factory.as_ref().is_some_and(|f| !f.is_empty());
        if solution || overrides {
            INBOX_DRAFT_SCHEMA_VERSION
        } else {
            NOTE_DRAFT_SCHEMA_VERSION
        }
    }
}

/// Inbox list order: priority (`P0` first), then newest `created_at` first.
/// Unparseable drafts sort after every parsed one, newest id first.
pub fn inbox_order(a: &InboxDraftView, b: &InboxDraftView) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (InboxDraftView::Parsed(x), InboxDraftView::Parsed(y)) => x
            .frontmatter
            .priority
            .cmp(&y.frontmatter.priority)
            .then_with(|| y.frontmatter.created_at.cmp(&x.frontmatter.created_at))
            .then_with(|| y.id.cmp(&x.id)),
        (InboxDraftView::Parsed(_), InboxDraftView::Raw { .. }) => Ordering::Less,
        (InboxDraftView::Raw { .. }, InboxDraftView::Parsed(_)) => Ordering::Greater,
        (InboxDraftView::Raw { id: x, .. }, InboxDraftView::Raw { id: y, .. }) => y.cmp(x),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InboxDraft {
    pub id: String,
    pub frontmatter: InboxDraftFrontmatter,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InboxDraftView {
    Parsed(InboxDraft),
    Raw {
        id: String,
        raw_text: String,
        error: String,
    },
}

/// Split `---\nfrontmatter\n---\nbody`. Missing fences or invalid YAML become [`InboxDraftView::Raw`].
pub fn parse_inbox_file(id: &str, text: &str) -> InboxDraftView {
    let raw = |error: String| InboxDraftView::Raw {
        id: id.to_string(),
        raw_text: text.to_string(),
        error,
    };

    let Some(rest) = text.strip_prefix("---\n") else {
        return raw("missing opening frontmatter fence".into());
    };
    let Some((yaml, body)) = rest.split_once("\n---\n") else {
        return raw("missing closing frontmatter fence".into());
    };
    match serde_yaml::from_str::<InboxDraftFrontmatter>(yaml) {
        Ok(frontmatter) => InboxDraftView::Parsed(InboxDraft {
            id: id.to_string(),
            frontmatter,
            body: body.to_string(),
        }),
        Err(err) => raw(err.to_string()),
    }
}

pub fn render_inbox_file(draft: &InboxDraft) -> String {
    let yaml = serde_yaml::to_string(&draft.frontmatter).unwrap_or_else(|_| String::new());
    let yaml = yaml
        .strip_prefix("---\n")
        .unwrap_or(yaml.as_str())
        .trim_end();
    format!("---\n{yaml}\n---\n{}", draft.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feedback_state_as_str_matches_its_wire_spelling() {
        // `as_str` feeds the transition log while serde feeds the snapshot. If they ever
        // disagreed, a log line and the dashboard would name the same state differently
        // and neither would be wrong on its own — so pin them to each other.
        for state in [
            AgentFeedbackState::None,
            AgentFeedbackState::PermissionRequest,
            AgentFeedbackState::UserQuestion,
        ] {
            let json = serde_json::to_string(&state).expect("state should serialize");
            assert_eq!(
                json,
                format!("\"{}\"", state.as_str()),
                "as_str and serde disagree about {state:?}"
            );
        }
    }

    #[test]
    fn feedback_state_wire_spelling_is_snake_case() {
        // Matches the `status` field's convention, which is produced by an explicit
        // mapping rather than serde. The frontend contract keys off these literals.
        assert_eq!(AgentFeedbackState::None.as_str(), "none");
        assert_eq!(
            AgentFeedbackState::PermissionRequest.as_str(),
            "permission_request"
        );
        assert_eq!(AgentFeedbackState::UserQuestion.as_str(), "user_question");
    }

    #[test]
    fn agent_state_written_before_feedback_existed_still_loads() {
        // Backward compatibility: `~/.ai/sebenza` registries and any persisted agent state
        // predate this field, and a reader that refused them would strand the worktree.
        let legacy = serde_json::json!({
            "runtime": "host",
            "lifecycle": "idle",
            "lastStartedAt": null,
            "lastEventAt": null,
            "lastError": null,
        });

        let state: AgentRuntimeState =
            serde_json::from_value(legacy).expect("legacy agent state must still deserialize");

        assert_eq!(state.feedback_state, AgentFeedbackState::None);
        assert_eq!(state.lifecycle, AgentLifecycle::Idle);
    }

    const SAMPLE_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

    fn sample_source() -> String {
        concat!(
            "---\n",
            "schema_version: 1\n",
            "title: Design the inbox\n",
            "status: Draft\n",
            "project:\n",
            "  path: /home/u/sebenza\n",
            "created_at: \"2026-09-14T00:00:00Z\"\n",
            "updated_at: \"2026-09-14T00:00:00Z\"\n",
            "conversions: []\n",
            "---\n",
            "# Hello\n",
            "\n",
            "A paragraph.\n",
        )
        .to_string()
    }

    #[test]
    fn inbox_draft_frontmatter_round_trips() {
        let view = parse_inbox_file(SAMPLE_ID, &sample_source());
        let InboxDraftView::Parsed(draft) = view else {
            panic!("expected parsed draft, got {view:?}");
        };
        assert_eq!(draft.id, SAMPLE_ID);
        assert_eq!(draft.frontmatter.schema_version, 1);
        assert_eq!(draft.frontmatter.title, "Design the inbox");
        assert_eq!(draft.frontmatter.status, DraftStatus::Draft);
        assert_eq!(
            draft.frontmatter.project.as_ref().map(|p| p.path.as_str()),
            Some("/home/u/sebenza")
        );
        assert_eq!(draft.body, "# Hello\n\nA paragraph.\n");

        let rendered = render_inbox_file(&draft);
        let again = parse_inbox_file(SAMPLE_ID, &rendered);
        let InboxDraftView::Parsed(round) = again else {
            panic!("round-trip must parse");
        };
        assert_eq!(round.frontmatter.title, draft.frontmatter.title);
        assert_eq!(round.frontmatter.status, draft.frontmatter.status);
        assert_eq!(round.body, draft.body);
        assert_eq!(
            FileRevision::of_body(&round.body),
            FileRevision::of_body(&draft.body)
        );
    }

    #[test]
    fn inbox_draft_status_enum_round_trips() {
        for status in [
            DraftStatus::Draft,
            DraftStatus::Promoted,
            DraftStatus::Dropped,
        ] {
            let yaml = serde_yaml::to_string(&status).expect("status yaml");
            let back: DraftStatus = serde_yaml::from_str(&yaml).expect("status parse");
            assert_eq!(back, status);
        }
        let parsed: DraftStatus = serde_yaml::from_str("Promoted").expect("Promoted");
        assert_eq!(parsed, DraftStatus::Promoted);
    }

    #[test]
    fn inbox_draft_tolerates_unknown_schema_version() {
        let source = sample_source().replacen("schema_version: 1", "schema_version: 99", 1);
        let view = parse_inbox_file(SAMPLE_ID, &source);
        let InboxDraftView::Parsed(draft) = view else {
            panic!("future schema_version must still parse known fields, got {view:?}");
        };
        assert_eq!(draft.frontmatter.schema_version, 99);
        assert_eq!(draft.frontmatter.title, "Design the inbox");
        assert_eq!(draft.body, "# Hello\n\nA paragraph.\n");
    }

    #[test]
    fn inbox_draft_unparseable_yaml_degrades_to_raw() {
        let source = "---\nstatus: [unterminated\n---\nbody\n";
        let view = parse_inbox_file(SAMPLE_ID, source);
        match view {
            InboxDraftView::Raw {
                id,
                raw_text,
                error,
            } => {
                assert_eq!(id, SAMPLE_ID);
                assert_eq!(raw_text, source);
                assert!(!error.is_empty());
            }
            other => panic!("expected raw degradation, got {other:?}"),
        }
    }

    fn draft_with(id: &str, priority: Priority, created_at: &str) -> InboxDraftView {
        let mut view = parse_inbox_file(SAMPLE_ID, &sample_source());
        let InboxDraftView::Parsed(ref mut d) = view else {
            panic!("sample must parse");
        };
        d.id = id.to_string();
        d.frontmatter.priority = priority;
        d.frontmatter.created_at = created_at.to_string();
        view
    }

    fn ids(views: &[InboxDraftView]) -> Vec<String> {
        views
            .iter()
            .map(|v| match v {
                InboxDraftView::Parsed(d) => d.id.clone(),
                InboxDraftView::Raw { id, .. } => id.clone(),
            })
            .collect()
    }

    // TS-07: priority first, then newest created_at; default is P2.
    #[test]
    fn inbox_order_is_priority_then_newest_created() {
        let mut views = vec![
            draft_with("a", Priority::P3, "2026-09-01T00:00:00Z"),
            draft_with("b", Priority::P0, "2026-09-01T00:00:00Z"),
            draft_with("c", Priority::P2, "2026-09-03T00:00:00Z"),
            draft_with("d", Priority::P2, "2026-09-05T00:00:00Z"),
            InboxDraftView::Raw {
                id: "z".into(),
                raw_text: String::new(),
                error: "bad".into(),
            },
            draft_with("e", Priority::P0, "2026-09-02T00:00:00Z"),
        ];
        views.sort_by(inbox_order);
        assert_eq!(ids(&views), ["e", "b", "d", "c", "a", "z"]);
        assert_eq!(Priority::default(), Priority::P2);
    }

    // TS-53: a v1 file loads additively with defaults and keeps unknown keys.
    #[test]
    fn v1_draft_upgrades_additively_and_preserves_unknown_keys() {
        let source = sample_source().replacen("title:", "future_key: kept\ntitle:", 1);
        let InboxDraftView::Parsed(draft) = parse_inbox_file(SAMPLE_ID, &source) else {
            panic!("v1 must parse");
        };
        assert_eq!(draft.frontmatter.priority, Priority::P2);
        assert_eq!(draft.frontmatter.priority_source, PrioritySource::Agent);
        let rendered = render_inbox_file(&draft);
        assert!(rendered.contains("future_key: kept"), "{rendered}");
        let InboxDraftView::Parsed(round) = parse_inbox_file(SAMPLE_ID, &rendered) else {
            panic!("round trip must parse");
        };
        assert_eq!(round.frontmatter, draft.frontmatter);
    }

    #[test]
    fn priority_wire_spelling() {
        assert_eq!(serde_yaml::to_string(&Priority::P1).unwrap().trim(), "P1");
        assert_eq!(
            serde_yaml::to_string(&PrioritySource::Operator)
                .unwrap()
                .trim(),
            "operator"
        );
    }
}
