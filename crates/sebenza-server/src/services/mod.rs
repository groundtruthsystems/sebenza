#[allow(unused_imports)]
pub use common::services::{
    agent_registry, agent_service, agents_ui, archive_service, auto_name_service,
    auto_pull_service, claude_conversation_service, codex_conversation_service, config_view,
    inbox_convert, inbox_limits, inbox_service, init_authoring, lifecycle_service, llm_spawn,
    pr_service, project_runtime, reconciliation, session_restore_service, session_service,
    snapshot, tab_logic, worktree_service,
};

pub mod active_worktrees;
pub mod agent_stream;
pub mod chat;
pub mod completion_reconciler;
pub mod diagram_chat;
pub mod inbox_graph;
pub mod inbox_jobs;
pub mod notice_dispatcher;
pub mod oneshot_watcher_service;
pub mod opencode_service;
pub mod pane_delivery;
pub mod project_init_service;
pub mod project_manager;
pub mod project_review;
pub mod review_snapshot;
#[cfg(test)]
pub mod review_test_repo;
pub mod role_runner;
pub mod solution;
pub mod solution_jobs;
pub mod solution_workspace;
pub mod standards_review;
pub mod system_agent;
pub mod track_completion;
pub mod tracks_projection;
