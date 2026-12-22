//! The solution workspace projection (UC-02, UC-03) and the closure check
//! (UC-04): the solution's members joined to each project's live worktree
//! state. Reads the in-memory project runtime only, so no git or tmux call
//! runs on the request path; a project not yet reconciled is `unavailable`.

use crate::services::project_manager::{ProjectApp, ProjectManager};
use crate::services::solution::closure::Member;
use crate::services::solution::{SolutionError, SolutionService};
use common::domain::model::ManagedWorktreeRuntimeState;
use common::domain::solution::{HandoverStatus, SolutionState};
use common::services::inbox_convert::ORIGIN_REL_PATH;
use common::services::inbox_service::awaits_operator;
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

/// What the workspace shows for one member (application-architecture.md).
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EntryState {
    Live,
    Creating,
    Failed,
    Missing,
    Unavailable,
    Pending,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceEntry {
    pub project: String,
    pub project_name: String,
    /// The project's URL prefix, when it is registered.
    pub prefix: Option<String>,
    pub branch: String,
    pub state: EntryState,
    pub worktree_path: Option<String>,
    pub handover: Option<HandoverStatus>,
    pub error: Option<String>,
    pub agent_status: Option<String>,
    pub dirty: bool,
    pub unpushed: bool,
    pub open_prs: usize,
}

/// One closure-check warning (FR-14).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClosureWarning {
    pub code: &'static str,
    pub project: Option<String>,
    pub branch: Option<String>,
    pub detail: String,
}

pub struct SolutionWorkspaces {
    solution: Arc<SolutionService>,
    projects: Arc<ProjectManager>,
}

/// Projects whose reconcile this projection started and that has not
/// returned. Their runtime lock may be held by a hung git call, so they read
/// as `unavailable` rather than block the request (TS-34, TS-65).
fn in_flight() -> &'static Mutex<HashSet<String>> {
    static IN_FLIGHT: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    IN_FLIGHT.get_or_init(Default::default)
}

impl SolutionWorkspaces {
    pub fn new(solution: Arc<SolutionService>, projects: Arc<ProjectManager>) -> Self {
        Self { solution, projects }
    }

    /// `GET /api/inbox/{id}/solution/workspace`.
    pub fn workspace(&self, id: &str) -> Result<serde_json::Value, SolutionError> {
        let (d, state, members) = self.solution.workspace_inputs(id)?;
        self.warm_up(&members);
        let entries = self.entries(id, &members);
        let mut projects: Vec<String> = entries.iter().map(|e| e.project_name.clone()).collect();
        projects.dedup();
        Ok(serde_json::json!({
            "id": d.id,
            "title": d.frontmatter.title,
            "phase": state.phase,
            "accepted": state.accepted(),
            "projects": projects,
            "closure": state.closure,
            "entries": entries,
        }))
    }

    /// Reconcile, off the request path, every member project the daemon has
    /// not listed yet; the next poll then shows its worktrees.
    fn warm_up(&self, members: &[Member]) {
        for app in self.member_apps(members) {
            let empty = app
                .runtime
                .try_lock()
                .is_ok_and(|rt| rt.list_worktrees().is_empty());
            if empty {
                reconcile_in_background(app);
            }
        }
    }

    /// Reconcile every member project in parallel (throttled), waiting at
    /// most `bound`; a project still running then reads as `unavailable`.
    fn reconcile_within(&self, members: &[Member], bound: std::time::Duration) {
        let apps = self.member_apps(members);
        for app in &apps {
            reconcile_in_background(app.clone());
        }
        let deadline = std::time::Instant::now() + bound;
        while std::time::Instant::now() < deadline
            && apps.iter().any(|a| is_in_flight(&a.path))
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn member_apps(&self, members: &[Member]) -> Vec<Arc<ProjectApp>> {
        let mut out: Vec<Arc<ProjectApp>> = Vec::new();
        for m in members {
            if let Some(app) = self.projects.get_by_path(&m.project)
                && !out.iter().any(|a| a.path == app.path)
            {
                out.push(app);
            }
        }
        out
    }

    fn entries(&self, id: &str, members: &[Member]) -> Vec<WorkspaceEntry> {
        let converting = self
            .solution
            .jobs()
            .latest(id)
            .filter(|j| j.running() && j.action == "convert")
            .and_then(|j| j.target);
        members
            .iter()
            .map(|m| {
                let app = self.projects.get_by_path(&m.project);
                let creating = converting
                    .as_ref()
                    .is_some_and(|t| t.project == m.project && t.branch == m.branch);
                let loading = app.as_ref().is_some_and(|a| is_in_flight(&a.path));
                entry_for(
                    id,
                    m,
                    app.as_deref(),
                    loading,
                    creating,
                    &self.solution.project_name(&m.project),
                )
            })
            .collect()
    }

    /// `GET /api/inbox/{id}/solution/closure-check`: what the close dialog
    /// warns about. Never blocks a close (except `busy`, which close refuses).
    pub fn closure_check(&self, id: &str) -> Result<Vec<ClosureWarning>, SolutionError> {
        let (_, state, members) = self.solution.workspace_inputs(id)?;
        self.reconcile_within(&members, std::time::Duration::from_secs(5));
        let mut out = Vec::new();
        if self.solution.jobs().is_running(id) {
            out.push(warning(
                "busy",
                None,
                "A solution job is running; close waits for it.",
            ));
        }
        for e in self.entries(id, &members) {
            let at = Some((&e.project_name, &e.branch));
            match e.state {
                EntryState::Unavailable => out.push(warning(
                    "unknown",
                    at,
                    "The project is unregistered or not loaded yet, so its worktree could not be checked.",
                )),
                EntryState::Live => {
                    if e.agent_status.as_deref().is_some_and(agent_is_working) {
                        out.push(warning("agent_running", at, "The agent is still working."));
                    }
                    if e.dirty {
                        out.push(warning("dirty", at, "The worktree has uncommitted changes."));
                    }
                    if e.unpushed {
                        out.push(warning("unpushed", at, "The branch has commits not pushed."));
                    }
                    if e.open_prs > 0 {
                        out.push(warning("open_pr", at, "A pull request is still open (last known state)."));
                    }
                }
                _ => {}
            }
        }
        out.extend(pending_handovers(&state));
        let open = self
            .solution
            .inbox()
            .list_requests(id)
            .map(|r| r.iter().filter(|r| awaits_operator(r.status)).count())
            .unwrap_or(0);
        if open > 0 {
            out.push(warning(
                "open_request",
                None,
                &format!("{open} request(s) are waiting; agents can no longer raise requests once closed."),
            ));
        }
        Ok(out)
    }
}

/// Start one reconcile of `app` unless one this projection started is
/// still running.
fn reconcile_in_background(app: Arc<ProjectApp>) {
    if !in_flight().lock().unwrap().insert(app.path.clone()) {
        return;
    }
    std::thread::spawn(move || {
        app.reconciliation.reconcile(&app.path, &app.runtime, false);
        in_flight().lock().unwrap().remove(&app.path);
    });
}

fn is_in_flight(path: &str) -> bool {
    in_flight().lock().unwrap().contains(path)
}

fn warning(code: &'static str, at: Option<(&String, &String)>, detail: &str) -> ClosureWarning {
    ClosureWarning {
        code,
        project: at.map(|a| a.0.clone()),
        branch: at.map(|a| a.1.clone()),
        detail: detail.to_string(),
    }
}

fn pending_handovers(state: &SolutionState) -> Vec<ClosureWarning> {
    state
        .handovers
        .iter()
        .filter(|h| {
            matches!(
                h.status,
                HandoverStatus::Drafted | HandoverStatus::Deferred | HandoverStatus::Approved
            )
        })
        .map(|h| ClosureWarning {
            code: "pending_handover",
            project: Some(
                h.project
                    .rsplit('/')
                    .next()
                    .unwrap_or(&h.project)
                    .to_string(),
            ),
            branch: Some(h.branch.clone()),
            detail: "A handover has no worktree yet.".into(),
        })
        .collect()
}

fn agent_is_working(status: &str) -> bool {
    matches!(status, "running" | "starting" | "awaiting_permission")
}

/// One member's entry. Precedence: live > creating > failed > pending;
/// missing and unavailable apply only to created members, and a project
/// still `loading` is unavailable.
pub fn entry_for(
    item: &str,
    m: &Member,
    app: Option<&ProjectApp>,
    loading: bool,
    creating: bool,
    project_name: &str,
) -> WorkspaceEntry {
    let mut e = WorkspaceEntry {
        project: m.project.clone(),
        project_name: project_name.to_string(),
        prefix: app.map(|a| a.prefix.clone()),
        branch: m.branch.clone(),
        state: EntryState::Pending,
        worktree_path: m.worktree_path.clone(),
        handover: m.handover,
        error: None,
        agent_status: None,
        dirty: false,
        unpushed: false,
        open_prs: 0,
    };
    if m.conversion.as_deref() == Some("created") {
        let worktrees = app
            .filter(|_| !loading)
            .map(|a| a.runtime.lock().unwrap().list_worktrees());
        e.state = match worktrees {
            None => EntryState::Unavailable,
            // Not reconciled since the daemon started: loading, not missing.
            Some(w) if w.is_empty() => EntryState::Unavailable,
            Some(w) => match w.iter().find(|w| is_member_worktree(item, m, w)) {
                Some(w) => {
                    e.agent_status = Some(common::services::snapshot::lifecycle_status(
                        w.agent.lifecycle,
                    ));
                    e.dirty = w.git.dirty;
                    e.unpushed = w.git.ahead_count > 0;
                    e.open_prs = w.prs.iter().filter(|p| p.state == "open").count();
                    EntryState::Live
                }
                None if creating => EntryState::Creating,
                None => EntryState::Missing,
            },
        };
        return e;
    }
    e.state = if creating {
        EntryState::Creating
    } else if m.conversion.as_deref() == Some("failed") {
        e.error = m.conversion_error.clone();
        EntryState::Failed
    } else {
        EntryState::Pending
    };
    e
}

/// The registered worktree on the member's branch at the recorded path,
/// whose origin file is absent or names this item.
fn is_member_worktree(item: &str, m: &Member, w: &ManagedWorktreeRuntimeState) -> bool {
    if w.branch != m.branch {
        return false;
    }
    if let Some(recorded) = &m.worktree_path {
        let same = match (
            std::fs::canonicalize(recorded),
            std::fs::canonicalize(&w.path),
        ) {
            (Ok(a), Ok(b)) => a == b,
            _ => recorded == &w.path,
        };
        if !same {
            return false;
        }
    }
    origin_names(item, Path::new(&w.path))
}

fn origin_names(item: &str, worktree: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(worktree.join(ORIGIN_REL_PATH)) else {
        return true;
    };
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| {
            v.get("draftId")
                .and_then(|d| d.as_str())
                .map(str::to_string)
        })
        .is_none_or(|d| d == item)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(conversion: Option<&str>, handover: Option<HandoverStatus>) -> Member {
        Member {
            project: "/repo/alpha".into(),
            branch: "solution/alpha".into(),
            worktree_path: None,
            conversion: conversion.map(str::to_string),
            conversion_error: Some("git failed".into()),
            handover,
        }
    }

    // TS-27..TS-29 at unit level: precedence without a project runtime.
    #[test]
    fn entry_states_follow_precedence() {
        let e = entry_for(
            "I",
            &member(None, Some(HandoverStatus::Drafted)),
            None,
            false,
            false,
            "alpha",
        );
        assert_eq!(e.state, EntryState::Pending);
        let e = entry_for("I", &member(Some("failed"), None), None, false, true, "alpha");
        assert_eq!(e.state, EntryState::Creating, "a retry wins over failed");
        let e = entry_for("I", &member(Some("failed"), None), None, false, false, "alpha");
        assert_eq!(e.state, EntryState::Failed);
        assert_eq!(e.error.as_deref(), Some("git failed"));
        let e = entry_for("I", &member(Some("created"), None), None, false, false, "alpha");
        assert_eq!(e.state, EntryState::Unavailable, "unregistered project");
        assert!(e.prefix.is_none());
    }

    #[test]
    fn origin_file_must_name_the_item_when_present() {
        let dir = std::env::temp_dir().join(format!("sebenza-ws-origin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(origin_names("A", &dir), "absent origin vouches");
        std::fs::create_dir_all(dir.join(".ai/sebenza")).unwrap();
        std::fs::write(dir.join(ORIGIN_REL_PATH), r#"{"draftId":"B"}"#).unwrap();
        assert!(!origin_names("A", &dir));
        assert!(origin_names("B", &dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
