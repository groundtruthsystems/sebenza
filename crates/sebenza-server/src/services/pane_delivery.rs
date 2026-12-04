//! The tmux [`PaneSink`]: how a confirmed resolution reaches its origin
//! worktree's agent pane (FR-27, T-11).
//!
//! It is handed to [`InboxService::set_pane_sink`] at startup and called only
//! through `ResolutionDelivery`, which `InboxService` reaches only from
//! confirm and redeliver. It resolves the pane from the request's own
//! worktree key (project path + branch) rather than from anything the caller
//! sends, and refuses a main checkout or a worktree with no agent.

use crate::adapters::terminal::TerminalManager;
use crate::domain::inbox_events::WorktreeKey;
use crate::server::{resolve_terminal_target, submit_delay_for_agent, submit_delay_for_branch};
use crate::services::project_manager::ProjectManager;
use common::domain::solution::AgentProfile;
use common::services::resolution_delivery::PaneSink;
use std::sync::Arc;

#[cfg(doc)]
use crate::services::inbox_service::InboxService;

/// Pastes into the agent pane of a registered project's worktree.
pub struct TmuxPaneSink {
    manager: Arc<ProjectManager>,
    terminal: Arc<TerminalManager>,
}

impl TmuxPaneSink {
    pub fn new(manager: Arc<ProjectManager>, terminal: Arc<TerminalManager>) -> Self {
        Self { manager, terminal }
    }
}

impl PaneSink for TmuxPaneSink {
    fn send(&self, worktree: &WorktreeKey, text: &str) -> Result<(), String> {
        let app = self
            .manager
            .list()
            .into_iter()
            .find(|app| app.path == worktree.project)
            .ok_or_else(|| format!("no registered project at {}", worktree.project))?;
        // The main checkout's pane is a login shell: pasting there would run
        // the text as commands.
        if app.lifecycle().is_main_branch(&worktree.branch) {
            return Err(format!(
                "{} is the main checkout, which has no agent pane",
                worktree.branch
            ));
        }
        // Resolve first: it reconciles a stale runtime view of the session.
        let resolved = resolve_terminal_target(&app, &worktree.branch)?;
        let runtime = app
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_worktree_by_branch(&worktree.branch)
            .ok_or_else(|| format!("Worktree not found: {}", worktree.branch))?;
        if runtime.worktree_id != resolved.worktree_id || runtime.branch != worktree.branch {
            return Err(format!(
                "the pane found for {} belongs to another worktree",
                worktree.branch
            ));
        }
        if runtime.agent_name.is_none() {
            return Err(format!("{} has no agent pane", worktree.branch));
        }
        let delay = submit_delay_for_branch(&app, &worktree.branch);
        // The work agent's own pane, even while another tab (the reviewer, a
        // shell) is on-screen; pane 0 for a worktree whose root pane is not
        // recorded yet.
        if let Some(pane) = app.lifecycle().work_pane_id(&worktree.branch) {
            return self.terminal.send_prompt_to_pane(&pane, text, delay);
        }
        self.terminal
            .send_prompt(&resolved.attach_target, text, 0, None, delay)
    }
}

/// A worktree's own work/reviewer pair and its reviewer pane, as the project
/// review service needs them. A trait so the service can be tested without
/// tmux.
pub trait ReviewerPanes: Send + Sync {
    /// The worktree's work agent and reviewer/test agent, from its meta.
    fn pair(&self, project: &str, branch: &str) -> Option<(AgentProfile, Option<AgentProfile>)>;
    /// Paste `text` into the worktree's live reviewer pane and submit it.
    fn send(&self, project: &str, branch: &str, text: &str) -> Result<(), String>;
}

/// [`ReviewerPanes`] over the registered projects' tmux sessions.
pub struct TmuxReviewerPanes {
    manager: Arc<ProjectManager>,
    terminal: Arc<TerminalManager>,
}

impl TmuxReviewerPanes {
    pub fn new(manager: Arc<ProjectManager>, terminal: Arc<TerminalManager>) -> Self {
        Self { manager, terminal }
    }

    fn app(&self, project: &str) -> Option<Arc<crate::services::project_manager::ProjectApp>> {
        self.manager
            .list()
            .into_iter()
            .find(|app| app.path == project)
    }
}

impl ReviewerPanes for TmuxReviewerPanes {
    fn pair(&self, project: &str, branch: &str) -> Option<(AgentProfile, Option<AgentProfile>)> {
        let app = self.app(project)?;
        if app.lifecycle().is_main_branch(branch) {
            return None;
        }
        app.lifecycle().worktree_agents(branch)
    }

    fn send(&self, project: &str, branch: &str, text: &str) -> Result<(), String> {
        let app = self
            .app(project)
            .ok_or_else(|| format!("no registered project at {project}"))?;
        let pane = app
            .lifecycle()
            .reviewer_pane_id(branch)
            .ok_or_else(|| format!("{branch} has no live reviewer pane"))?;
        let delay = app
            .lifecycle()
            .worktree_agents(branch)
            .and_then(|(_, r)| r)
            .map(|r| submit_delay_for_agent(&app, &r.agent))
            .unwrap_or(0);
        self.terminal.send_prompt_to_pane(&pane, text, delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::projects_registry::ProjectsRegistry;

    fn sink() -> TmuxPaneSink {
        let base = std::env::temp_dir().join(format!("sebenza-pane-sink-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&base);
        TmuxPaneSink::new(
            Arc::new(ProjectManager::new(
                ProjectsRegistry::with_file(base.join("projects.json")),
                "http://127.0.0.1:5111".into(),
            )),
            Arc::new(TerminalManager::new(0)),
        )
    }

    // TS-27 / T-11: a worktree that is not a registered project's has no
    // pane to paste into, so nothing is sent.
    #[test]
    fn an_unregistered_project_is_refused() {
        let err = sink()
            .send(
                &WorktreeKey {
                    project: "/nowhere/acme-demo".into(),
                    branch: "feat-x".into(),
                },
                "text",
            )
            .expect_err("no pane");
        assert!(err.contains("no registered project"), "{err}");
    }
}
