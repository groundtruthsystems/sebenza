//! The conversation of an OpenCode worktree: the root tab's saved session, read with
//! `opencode session export`. Reading never starts the service, and never falls back to
//! another session: when there is nothing to show, the reason is the answer.

use crate::adapters::opencode_session_log::parse_export;
use crate::domain::model::{ROOT_TAB_ID, WorktreeSnapshot, WorktreeTab};
use crate::services::agents_ui::{
    AgentsUiConversationResponse, ConversationState, build_worktree_summary,
};
use crate::services::opencode_service::{
    OpencodeError, OpencodeService, is_session_id, same_directory, usable_session,
};

pub const NO_SAVED_SESSION: &str =
    "This worktree has no saved OpenCode session. Close and reopen the worktree to start one";
const NOT_FOUND: &str = "OpenCode no longer has this worktree's saved session. Close and reopen the worktree to start one";

/// The session id saved on the root tab, when it is a real one.
pub fn root_session_id(tabs: &[WorktreeTab]) -> Option<&str> {
    tabs.iter()
        .find(|t| t.tab_id == ROOT_TAB_ID)?
        .session_id
        .as_deref()
        .filter(|id| is_session_id(id))
}

/// Which session is this worktree's, without its messages. Cheap: no service, no process.
pub fn conversation_of(worktree: &WorktreeSnapshot) -> AgentsUiConversationResponse {
    AgentsUiConversationResponse {
        worktree: build_worktree_summary(worktree),
        conversation: ConversationState {
            provider: "opencode".to_string(),
            conversation_id: root_session_id(&worktree.tabs)
                .map(str::to_string)
                .unwrap_or_else(|| format!("opencode-pending:{}", worktree.path)),
            cwd: worktree.path.clone(),
            running: false,
            active_turn_id: None,
            messages: Vec::new(),
        },
    }
}

/// The root tab's session, confirmed by the service to exist in this worktree; or the
/// status and reason a route answers with. Only with `start` is a stopped service started.
pub fn confirmed_root_session(
    service: &dyn OpencodeService,
    worktree: &WorktreeSnapshot,
    start: bool,
) -> Result<String, (u16, String)> {
    let refused = |e: OpencodeError| (e.status(), e.message().to_string());
    let id = root_session_id(&worktree.tabs).ok_or((409, NO_SAVED_SESSION.to_string()))?;
    service.check_cli().map_err(refused)?;
    if start {
        service.ensure_running().map_err(refused)?;
    }
    match usable_session(service, Some(id), &worktree.path).map_err(refused)? {
        Some(session) => Ok(session.id),
        None => Err((409, NOT_FOUND.to_string())),
    }
}

/// Blocking: asks the service, then runs the export.
pub fn read_worktree_conversation(
    service: &dyn OpencodeService,
    worktree: &WorktreeSnapshot,
) -> Result<AgentsUiConversationResponse, (u16, String)> {
    // `session export` would start a stopped service, so it is asked first.
    let id = confirmed_root_session(service, worktree, false)?;
    let export = service
        .export(&id, &worktree.path)
        .map_err(|e| (e.status(), e.message().to_string()))?;
    let session = parse_export(&export)
        .filter(|s| {
            s.id == id
                && s.directory
                    .as_deref()
                    .is_some_and(|d| same_directory(d, &worktree.path))
        })
        .ok_or((
            503,
            "OpenCode's export of this conversation could not be read".to_string(),
        ))?;
    let mut response = conversation_of(worktree);
    response.conversation.messages = session.messages;
    Ok(response)
}
