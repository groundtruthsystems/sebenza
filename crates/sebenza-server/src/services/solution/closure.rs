//! Closing a solution as complete, and reopening it (UC-04, UC-06), plus the
//! solution lists the nav rail reads (UC-01, UC-05). Closure is two events in
//! the item's log; the store refuses every other write while it is closed.

use super::{MAX_TURN_BYTES, SolutionError, SolutionService};
use common::adapters::inbox_store::EventAuthor;
use common::domain::inbox_events::InboxEventKind;
use common::domain::model::{DraftStatus, InboxDraft, InboxDraftView};
use common::domain::solution::{
    CredentialClass, DraftKind, HandoverStatus, SolutionState, fold_solution,
};
use common::services::content_scan::scan_hits;
use common::services::inbox_service::awaits_operator;
use serde::Serialize;

/// Which solutions a list asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolutionListState {
    Active,
    Closed,
}

/// One accepted solution as the rail and the archive list it: no paths, note
/// bodies or closure note (S-07).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SolutionSummary {
    pub id: String,
    pub title: String,
    pub phase: common::domain::solution::SolutionPhase,
    /// Registered project names (the path's last segment if unregistered).
    pub projects: Vec<String>,
    pub open_requests: usize,
    pub updated_at: String,
    pub closed_at: Option<String>,
}

/// One (project, branch) the solution produces: a created conversion or a
/// handover not rejected. `created` conversions win over handovers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub project: String,
    pub branch: String,
    pub worktree_path: Option<String>,
    /// The latest conversion for this key: `created` or `failed`.
    pub conversion: Option<String>,
    pub conversion_error: Option<String>,
    pub handover: Option<HandoverStatus>,
}

impl SolutionService {
    /// The item, its folded state, and its members: what the workspace
    /// projection reads.
    pub fn workspace_inputs(
        &self,
        id: &str,
    ) -> Result<(InboxDraft, SolutionState, Vec<Member>), SolutionError> {
        let d = self.require_solution(id)?;
        let state = self.state_now(id)?;
        let members = members_of(&d, &state);
        Ok((d, state, members))
    }

    /// Accepted solutions, active or closed, newest first.
    pub fn solutions(&self, which: SolutionListState) -> Vec<SolutionSummary> {
        let store = self.inbox.store();
        let Ok(views) = store.list() else {
            return vec![];
        };
        let mut out: Vec<SolutionSummary> = views
            .into_iter()
            .filter_map(|v| match v {
                InboxDraftView::Parsed(d) => Some(d),
                InboxDraftView::Raw { .. } => None,
            })
            .filter(|d| {
                d.frontmatter.kind() == DraftKind::Solution
                    && d.frontmatter.status != DraftStatus::Dropped
            })
            .filter_map(|d| {
                let events = store.read_events(&d.id).ok()?;
                let state = fold_solution(&d.id, &events);
                let wanted = match which {
                    SolutionListState::Active => state.active(),
                    SolutionListState::Closed => state.accepted() && state.closure.is_some(),
                };
                wanted.then(|| self.summary_of(&d, &state))
            })
            .collect();
        out.sort_by(|a, b| {
            let key = |s: &SolutionSummary| s.closed_at.clone().unwrap_or(s.updated_at.clone());
            key(b).cmp(&key(a))
        });
        out
    }

    fn summary_of(&self, d: &InboxDraft, state: &SolutionState) -> SolutionSummary {
        let mut projects: Vec<String> = members_of(d, state)
            .iter()
            .map(|m| self.project_name(&m.project))
            .collect();
        projects.dedup();
        let open_requests = if state.closure.is_some() {
            0
        } else {
            self.inbox
                .list_requests(&d.id)
                .map(|r| r.iter().filter(|r| awaits_operator(r.status)).count())
                .unwrap_or(0)
        };
        SolutionSummary {
            id: d.id.clone(),
            title: d.frontmatter.title.clone(),
            phase: state.phase,
            projects,
            open_requests,
            updated_at: d.frontmatter.updated_at.clone(),
            closed_at: state.closure.as_ref().map(|c| c.at.clone()),
        }
    }

    /// The registered name of a project path, or its last segment.
    pub fn project_name(&self, path: &str) -> String {
        self.inbox
            .registered_projects()
            .into_iter()
            .find(|p| p.path == path)
            .map(|p| p.name)
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_string())
    }

    /// Close an accepted solution as complete (UC-04). Refused while any
    /// solution job runs; a repeat succeeds without a second event. The note
    /// is scanned first and needs `confirm_warnings` when it hits.
    pub fn close(
        &self,
        id: &str,
        note: Option<String>,
        confirm_warnings: bool,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        let d = self.require_solution(id)?;
        // A dropped item is out of the lists; closing must not bring it back.
        if d.frontmatter.status == DraftStatus::Dropped {
            return Err(SolutionError::NotAccepted(id.to_string()));
        }
        let note = note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        if note.as_ref().is_some_and(|n| n.len() > MAX_TURN_BYTES) {
            return Err(SolutionError::TooLarge);
        }
        let hits = note.as_deref().map(scan_hits).unwrap_or_default();
        if !hits.is_empty() && !confirm_warnings {
            return Err(SolutionError::ScanWarning(hits.join(", ")));
        }
        let _hold = self.jobs.reserve(id).ok_or(SolutionError::Busy)?;
        let store = self.inbox.store();
        let (state, recorded) = store.with_item_lock(id, || -> Result<_, SolutionError> {
            let state = fold_solution(id, &store.read_events(id)?);
            if !state.accepted() {
                return Err(SolutionError::NotAccepted(id.to_string()));
            }
            if state.closure.is_some() {
                return Ok((state, false));
            }
            store.append_event(
                id,
                EventAuthor {
                    caller: Some(credential.as_str().to_string()),
                    ..EventAuthor::operator()
                },
                None,
                InboxEventKind::SolutionClosed {
                    credential,
                    note,
                    warnings: hits,
                },
            )?;
            Ok((fold_solution(id, &store.read_events(id)?), true))
        })?;
        if recorded {
            self.inbox
                .audit_operator("solution.closed", Some(id), Some(credential), None, None);
        }
        Ok(serde_json::json!({ "recorded": recorded, "closure": state.closure }))
    }

    /// Reopen a closed solution (UC-06): it returns to the rail with phase
    /// and history intact. Reopening an open one changes nothing.
    pub fn reopen(
        &self,
        id: &str,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        self.require_solution(id)?;
        let store = self.inbox.store();
        let recorded = store.with_item_lock(id, || -> Result<_, SolutionError> {
            let state = fold_solution(id, &store.read_events(id)?);
            if state.closure.is_none() {
                return Ok(false);
            }
            store.append_event(
                id,
                EventAuthor {
                    caller: Some(credential.as_str().to_string()),
                    ..EventAuthor::operator()
                },
                None,
                InboxEventKind::SolutionReopened { credential },
            )?;
            Ok(true)
        })?;
        if recorded {
            self.inbox
                .audit_operator("solution.reopened", Some(id), Some(credential), None, None);
        }
        Ok(serde_json::json!({ "recorded": recorded, "phase": self.fold(id)?.phase }))
    }
}

/// Membership: `created` conversions plus non-rejected handovers, one per
/// (project, branch), the latest conversion for a key winning.
pub fn members_of(d: &InboxDraft, state: &SolutionState) -> Vec<Member> {
    let mut out: Vec<Member> = Vec::new();
    let text =
        |c: &serde_yaml::Value, k: &str| c.get(k).and_then(|v| v.as_str()).map(str::to_string);
    for c in &d.frontmatter.conversions {
        let (Some(project), Some(branch)) = (text(c, "projectPath"), text(c, "branch")) else {
            continue;
        };
        let outcome = text(c, "outcome");
        let member = Member {
            project: project.clone(),
            branch: branch.clone(),
            worktree_path: text(c, "worktreePath"),
            conversion: outcome.clone(),
            conversion_error: text(c, "error"),
            handover: None,
        };
        match out
            .iter_mut()
            .find(|m| m.project == project && m.branch == branch)
        {
            // A created worktree is never displaced by a later failed retry.
            Some(m) if m.conversion.as_deref() == Some("created") => {}
            Some(m) => *m = member,
            None => out.push(member),
        }
    }
    for h in &state.handovers {
        if h.status == HandoverStatus::Rejected || h.branch.is_empty() {
            continue;
        }
        match out
            .iter_mut()
            .find(|m| m.project == h.project && m.branch == h.branch)
        {
            Some(m) => m.handover = Some(h.status),
            None => out.push(Member {
                project: h.project.clone(),
                branch: h.branch.clone(),
                worktree_path: None,
                conversion: None,
                conversion_error: None,
                handover: Some(h.status),
            }),
        }
    }
    out
}
