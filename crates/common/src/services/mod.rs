pub mod agent_registry;
pub mod agent_service;
pub mod agents_ui;
pub mod archive_service;
pub mod auto_name_service;
pub mod auto_pull_service;
pub mod brief;
pub mod claude_conversation_service;
pub mod codex_conversation_service;
pub mod config_view;
pub mod content_scan;
pub mod conversation_router;
pub mod diagram_checks;
pub mod diagram_library;
pub mod diagram_space;
pub mod grok_conversation_service;
pub mod inbox_convert;
pub mod inbox_limits;
pub mod inbox_service;
pub mod init_authoring;
pub mod lifecycle_service;
pub mod llm_spawn;
pub mod opencode_conversation_service;
pub mod opencode_service;
pub mod portfolio_service;
pub mod pr_service;
pub mod project_runtime;
pub mod reconciliation;
pub mod remote_diagram_space;
pub mod resolution_delivery;
pub mod sandbox;
pub mod session_restore_service;
pub mod session_service;
pub mod snapshot;
pub mod tab_logic;
pub mod task_graph;
pub mod worktree_service;

#[cfg(test)]
mod admission_tests;
#[cfg(test)]
mod brief_tests;
#[cfg(test)]
mod diagram_library_tests;
#[cfg(test)]
mod diagram_space_tests;
#[cfg(test)]
mod remote_diagram_space_tests;
#[cfg(test)]
mod uml_note_tests;
