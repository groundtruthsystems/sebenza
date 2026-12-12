//! Binds every solution role reply to the job that asked for it (T-NEW-5,
//! handover §2.6, security-architecture.md "Authorisation audit").
//!
//! Each role job gets a [`Dispatch`]: a one-use id plus the item, role, mode,
//! phase and solution-document hashes it was started against. Before a reply
//! has any effect, [`authorise`] checks it against that dispatch and the
//! item's state *now*: a replayed reply, a reply whose phase or documents
//! moved on, or a document the role may not write in this phase changes
//! nothing.

use crate::services::role_runner::Role;
use crate::services::role_runner::output::{RoleOutput, document_name_allowed};
use common::domain::solution::SolutionPhase;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;

/// What a job was asked to produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchMode {
    /// A coordinator chat turn or report.
    Chat,
    /// Requirements, the solution design or a revision of it.
    Design,
    /// One project's handover, `handover/<slug>.md`.
    Handover(String),
    /// A solution review round.
    Review,
}

/// One dispatched role job, as it was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dispatch {
    pub id: String,
    pub item_id: String,
    pub role: Role,
    pub mode: DispatchMode,
    pub phase: SolutionPhase,
    /// SHA-256 of each solution document (handovers excluded) at dispatch.
    pub doc_hashes: BTreeMap<String, String>,
}

/// Why a reply was refused. Nothing it asked for happens.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReplyRefusal {
    #[error("the reply belongs to no dispatched job")]
    Unknown,
    #[error("the reply was already used")]
    Replayed,
    #[error("the reply is for another item")]
    WrongItem,
    #[error("the reply is from the {got} role, but the job was for the {want} role")]
    WrongRole {
        got: &'static str,
        want: &'static str,
    },
    #[error("the solution moved from {from:?} to {to:?} while the job ran")]
    PhaseChanged {
        from: SolutionPhase,
        to: SolutionPhase,
    },
    #[error("the solution documents changed while the job ran")]
    RevisionChanged,
    #[error("{0} may not be written at this stage")]
    DocumentNotAllowed(String),
}

/// Open dispatches and the ids already used, for the daemon's lifetime.
#[derive(Default)]
pub struct DispatchBook {
    open: Mutex<HashMap<String, Dispatch>>,
    used: Mutex<HashSet<String>>,
}

impl DispatchBook {
    /// Record a new dispatch and return its id.
    pub fn mint(
        &self,
        item_id: &str,
        role: Role,
        mode: DispatchMode,
        phase: SolutionPhase,
        doc_hashes: BTreeMap<String, String>,
    ) -> String {
        let id = common::util::id::random_ulid();
        let dispatch = Dispatch {
            id: id.clone(),
            item_id: item_id.to_string(),
            role,
            mode,
            phase,
            doc_hashes,
        };
        self.open
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), dispatch);
        id
    }

    /// Take the dispatch `id` for its one use.
    pub fn take(&self, id: &str) -> Result<Dispatch, ReplyRefusal> {
        let taken = self
            .open
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        match taken {
            Some(d) => {
                used.insert(id.to_string());
                Ok(d)
            }
            None if used.contains(id) => Err(ReplyRefusal::Replayed),
            None => Err(ReplyRefusal::Unknown),
        }
    }
}

/// Whether `out`, a reply from `role` on `item_id`, may take effect, given
/// the item's phase and document hashes now.
pub fn authorise(
    dispatch: &Dispatch,
    item_id: &str,
    role: Role,
    phase_now: SolutionPhase,
    docs_now: &BTreeMap<String, String>,
    out: &RoleOutput,
) -> Result<(), ReplyRefusal> {
    if dispatch.item_id != item_id {
        return Err(ReplyRefusal::WrongItem);
    }
    if dispatch.role != role {
        return Err(ReplyRefusal::WrongRole {
            got: role.as_str(),
            want: dispatch.role.as_str(),
        });
    }
    // A chat reply is not tied to the pipeline's progress: its proposals are
    // checked against their own base hash when applied.
    if dispatch.mode != DispatchMode::Chat {
        if phase_now != dispatch.phase {
            return Err(ReplyRefusal::PhaseChanged {
                from: dispatch.phase,
                to: phase_now,
            });
        }
        if docs_now != &dispatch.doc_hashes {
            return Err(ReplyRefusal::RevisionChanged);
        }
    }
    for doc in out.documents.iter().flatten() {
        if !stage_allows(dispatch, &doc.name) {
            return Err(ReplyRefusal::DocumentNotAllowed(doc.name.clone()));
        }
    }
    Ok(())
}

/// Whether the dispatched job may write `name`: the role's allow-list,
/// narrowed to what its mode and phase are for.
fn stage_allows(d: &Dispatch, name: &str) -> bool {
    use SolutionPhase::{Approved, Designing, Handover, Revising};
    if !document_name_allowed(d.role, name) {
        return false;
    }
    match (&d.mode, d.role) {
        (DispatchMode::Design, Role::SystemAnalyst) => d.phase == Designing,
        (DispatchMode::Design, Role::SolutionsArchitect) => {
            matches!(d.phase, Designing | Revising) && !name.starts_with("handover/")
        }
        (DispatchMode::Handover(slug), Role::SolutionsArchitect) => {
            matches!(d.phase, Approved | Handover) && name == format!("handover/{slug}.md")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::role_runner::output::DocumentOut;
    use common::domain::solution::ReviewVerdict;

    fn docs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(n, h)| (n.to_string(), h.to_string()))
            .collect()
    }

    fn writes(names: &[&str]) -> RoleOutput {
        RoleOutput {
            documents: Some(
                names
                    .iter()
                    .map(|n| DocumentOut {
                        name: n.to_string(),
                        content: "x".into(),
                    })
                    .collect(),
            ),
            ..Default::default()
        }
    }

    fn dispatch(role: Role, mode: DispatchMode, phase: SolutionPhase) -> Dispatch {
        Dispatch {
            id: "d1".into(),
            item_id: "item".into(),
            role,
            mode,
            phase,
            doc_hashes: docs(&[("requirements.md", "r1")]),
        }
    }

    fn check(d: &Dispatch, phase: SolutionPhase, out: &RoleOutput) -> Result<(), ReplyRefusal> {
        authorise(d, "item", d.role, phase, &d.doc_hashes, out)
    }

    // TS-32: a dispatch id is good for exactly one reply.
    #[test]
    fn a_dispatch_is_used_once() {
        let book = DispatchBook::default();
        let id = book.mint(
            "item",
            Role::SystemAnalyst,
            DispatchMode::Design,
            SolutionPhase::Designing,
            BTreeMap::new(),
        );
        let d = book.take(&id).unwrap();
        assert_eq!((d.item_id.as_str(), d.role), ("item", Role::SystemAnalyst));
        assert_eq!(book.take(&id), Err(ReplyRefusal::Replayed));
        assert_eq!(book.take("never-minted"), Err(ReplyRefusal::Unknown));
    }

    #[test]
    fn dispatch_ids_are_unique() {
        let book = DispatchBook::default();
        let a = book.mint(
            "item",
            Role::Coordinator,
            DispatchMode::Chat,
            SolutionPhase::Requirements,
            BTreeMap::new(),
        );
        let b = book.mint(
            "item",
            Role::Coordinator,
            DispatchMode::Chat,
            SolutionPhase::Requirements,
            BTreeMap::new(),
        );
        assert_ne!(a, b);
    }

    // TS-28: each role may write its documents in its own phase.
    #[test]
    fn each_role_writes_its_documents_in_its_phase() {
        let analyst = dispatch(
            Role::SystemAnalyst,
            DispatchMode::Design,
            SolutionPhase::Designing,
        );
        assert_eq!(
            check(
                &analyst,
                SolutionPhase::Designing,
                &writes(&["requirements.md"])
            ),
            Ok(())
        );
        for phase in [SolutionPhase::Designing, SolutionPhase::Revising] {
            let architect = dispatch(Role::SolutionsArchitect, DispatchMode::Design, phase);
            assert_eq!(
                check(
                    &architect,
                    phase,
                    &writes(&["solution-design.md", "data-architecture.md"])
                ),
                Ok(())
            );
        }
        for phase in [SolutionPhase::Approved, SolutionPhase::Handover] {
            let handover = dispatch(
                Role::SolutionsArchitect,
                DispatchMode::Handover("acme-billing".into()),
                phase,
            );
            assert_eq!(
                check(&handover, phase, &writes(&["handover/acme-billing.md"])),
                Ok(())
            );
        }
        let reviewer = dispatch(
            Role::SolutionReviewer,
            DispatchMode::Review,
            SolutionPhase::Reviewing,
        );
        let verdict = RoleOutput {
            verdict: Some(ReviewVerdict::Agreed),
            ..Default::default()
        };
        assert_eq!(check(&reviewer, SolutionPhase::Reviewing, &verdict), Ok(()));
    }

    // TS-31: wrong item, wrong role, a document outside the stage.
    #[test]
    fn a_reply_for_another_item_or_role_is_refused() {
        let d = dispatch(
            Role::SystemAnalyst,
            DispatchMode::Design,
            SolutionPhase::Designing,
        );
        let out = writes(&["requirements.md"]);
        assert_eq!(
            authorise(
                &d,
                "other",
                Role::SystemAnalyst,
                SolutionPhase::Designing,
                &d.doc_hashes,
                &out
            ),
            Err(ReplyRefusal::WrongItem)
        );
        assert_eq!(
            authorise(
                &d,
                "item",
                Role::SolutionsArchitect,
                SolutionPhase::Designing,
                &d.doc_hashes,
                &out
            ),
            Err(ReplyRefusal::WrongRole {
                got: "solutions-architect",
                want: "system-analyst"
            })
        );
    }

    #[test]
    fn a_document_outside_the_stage_is_refused() {
        let design = dispatch(
            Role::SolutionsArchitect,
            DispatchMode::Design,
            SolutionPhase::Designing,
        );
        assert_eq!(
            check(
                &design,
                SolutionPhase::Designing,
                &writes(&["solution-design.md", "handover/acme-billing.md"])
            ),
            Err(ReplyRefusal::DocumentNotAllowed(
                "handover/acme-billing.md".into()
            ))
        );
        let handover = dispatch(
            Role::SolutionsArchitect,
            DispatchMode::Handover("acme-billing".into()),
            SolutionPhase::Approved,
        );
        assert_eq!(
            check(
                &handover,
                SolutionPhase::Approved,
                &writes(&["handover/other.md"])
            ),
            Err(ReplyRefusal::DocumentNotAllowed("handover/other.md".into()))
        );
        assert_eq!(
            check(
                &handover,
                SolutionPhase::Approved,
                &writes(&["solution-design.md"])
            ),
            Err(ReplyRefusal::DocumentNotAllowed(
                "solution-design.md".into()
            ))
        );
        let analyst = dispatch(
            Role::SystemAnalyst,
            DispatchMode::Design,
            SolutionPhase::Revising,
        );
        assert_eq!(
            check(
                &analyst,
                SolutionPhase::Revising,
                &writes(&["requirements.md"])
            ),
            Err(ReplyRefusal::DocumentNotAllowed("requirements.md".into()))
        );
    }

    // TS-32 and TS-34: the phase or the documents moved on while the job ran.
    #[test]
    fn a_reply_after_a_phase_change_is_refused() {
        let d = dispatch(
            Role::SolutionsArchitect,
            DispatchMode::Design,
            SolutionPhase::Revising,
        );
        assert_eq!(
            check(
                &d,
                SolutionPhase::Escalated,
                &writes(&["solution-design.md"])
            ),
            Err(ReplyRefusal::PhaseChanged {
                from: SolutionPhase::Revising,
                to: SolutionPhase::Escalated
            })
        );
    }

    #[test]
    fn a_reply_after_a_revision_change_is_refused() {
        let d = dispatch(
            Role::SolutionReviewer,
            DispatchMode::Review,
            SolutionPhase::Reviewing,
        );
        let edited = docs(&[("requirements.md", "r2")]);
        let verdict = RoleOutput {
            verdict: Some(ReviewVerdict::Agreed),
            ..Default::default()
        };
        assert_eq!(
            authorise(
                &d,
                "item",
                d.role,
                SolutionPhase::Reviewing,
                &edited,
                &verdict
            ),
            Err(ReplyRefusal::RevisionChanged)
        );
        let added = docs(&[("requirements.md", "r1"), ("solution-design.md", "s1")]);
        assert_eq!(
            authorise(
                &d,
                "item",
                d.role,
                SolutionPhase::Reviewing,
                &added,
                &verdict
            ),
            Err(ReplyRefusal::RevisionChanged)
        );
    }

    // A chat reply is bound to its dispatch, not to the phase: the operator
    // may chat while the pipeline moves on, and proposals carry their own
    // base hash (TS-33).
    #[test]
    fn a_chat_reply_survives_a_phase_change() {
        let d = dispatch(
            Role::Coordinator,
            DispatchMode::Chat,
            SolutionPhase::Requirements,
        );
        let reply = RoleOutput {
            reply: Some("ok".into()),
            ..Default::default()
        };
        let moved = docs(&[("requirements.md", "r9")]);
        assert_eq!(
            authorise(
                &d,
                "item",
                Role::Coordinator,
                SolutionPhase::Designing,
                &moved,
                &reply
            ),
            Ok(())
        );
        assert_eq!(
            check(&d, SolutionPhase::Designing, &writes(&["requirements.md"])),
            Err(ReplyRefusal::DocumentNotAllowed("requirements.md".into()))
        );
    }
}
