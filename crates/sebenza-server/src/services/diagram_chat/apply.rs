//! Saving a proposal, once, after every check has passed again and the
//! operator has approved every part that needs it.

use super::DiagramChatService;
use super::audit::ChatAudit;
use super::store::{
    ApplyRecord, Author, ChatStoreError, Conversation, OpenChat, Proposal, ProposalState,
};
use super::view::ProposalView;
use common::adapters::diagram_library_store::LibraryListing;
use common::bpmn::Positions;
use common::diagram_change::{Agreed, Checked, check_body, check_laid_out, needs_approval};
use common::domain::note_codec::normalize_newlines;
use common::domain::shared_diagram::{DiagramFields, SharedDiagram};
use common::domain::solution::{CredentialClass, sha256_hex};
use common::services::diagram_checks::FieldFindings;
use common::services::diagram_space::{DiagramSpaceError, Saved};
use std::collections::HashSet;

/// What the operator approved, for exactly the body with this hash.
#[derive(Debug, Clone, Default)]
pub struct ApplyRequest {
    pub body_hash: String,
    /// Ids of the ticked parts.
    pub approved: HashSet<String>,
    pub confirm_sensitive: bool,
    pub confirm_unrequested: bool,
    /// The page's layout, only for a BPMN diagram without one.
    pub positions: Option<Positions>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub diagram_id: String,
    pub revision: String,
}

/// Why a proposal was not saved.
#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    #[error("there is no such proposal")]
    NotFound,
    #[error("the proposal was already decided or has expired")]
    NotPending,
    #[error("the proposal is not the one you were shown")]
    HashMismatch,
    #[error("the diagram needs a layout from the page")]
    NeedsLayout,
    #[error("the diagram changed since the helper read it")]
    StaleRevision,
    #[error("the proposal cannot be saved: {0}")]
    Invalid(String),
    /// The ids of the parts still to tick.
    #[error("some parts still need your approval")]
    ApprovalRequired(Vec<String>),
    #[error("you did not pick this diagram; confirm that it may be changed")]
    UnrequestedTarget,
    #[error("the diagram looks like it contains sensitive content")]
    Sensitive(FieldFindings),
    #[error("a shared component it uses was changed or deleted")]
    ComponentChanged,
    #[error("the space holds its most diagrams")]
    SpaceFull,
    #[error("the diagrams or components could not be read or written")]
    Unavailable,
    #[error(transparent)]
    Store(#[from] ChatStoreError),
}

impl ApplyError {
    /// The stable machine code.
    pub fn code(&self) -> &'static str {
        match self {
            ApplyError::NotFound => "not_found",
            ApplyError::NotPending => "not_pending",
            ApplyError::HashMismatch => "hash_mismatch",
            ApplyError::NeedsLayout => "needs_layout",
            ApplyError::StaleRevision => "stale_revision",
            ApplyError::Invalid(_) => "invalid",
            ApplyError::ApprovalRequired(_) => "approval_required",
            ApplyError::UnrequestedTarget => "unrequested_target",
            ApplyError::Sensitive(_) => "sensitive_content",
            ApplyError::ComponentChanged => "component_changed",
            ApplyError::SpaceFull => "space_full",
            ApplyError::Unavailable => "unavailable",
            ApplyError::Store(ChatStoreError::Newer) => "newer_conversation",
            ApplyError::Store(ChatStoreError::Damaged(_)) => "damaged_conversation",
            ApplyError::Store(ChatStoreError::Io(_)) => "storage_failed",
        }
    }
}

impl From<DiagramSpaceError> for ApplyError {
    fn from(e: DiagramSpaceError) -> Self {
        let reason = e.to_string();
        match e {
            DiagramSpaceError::NotFound | DiagramSpaceError::StaleRevision(_) => {
                ApplyError::StaleRevision
            }
            DiagramSpaceError::Sensitive(findings) => ApplyError::Sensitive(findings),
            DiagramSpaceError::Full => ApplyError::SpaceFull,
            DiagramSpaceError::TooLarge
            | DiagramSpaceError::Invalid(_)
            | DiagramSpaceError::Rejected(_) => ApplyError::Invalid(reason),
            DiagramSpaceError::InvalidId
            | DiagramSpaceError::Unreadable(_)
            | DiagramSpaceError::Io(_) => ApplyError::Unavailable,
        }
    }
}

/// The moments at which a stop must not lose or repeat a save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    /// `applying` is on record, nothing is saved.
    Applying,
    /// The diagram is saved, nothing says so.
    Saved,
    /// `applied` is on record.
    Applied,
}

/// What the operator agreed to with the message that led to `proposal`.
pub(super) fn agreed(conversation: &Conversation, proposal: &Proposal) -> Agreed {
    let messages = &conversation.messages;
    let answer = messages.iter().position(|m| m.id == proposal.message_id);
    let before = &messages[..answer.unwrap_or(0)];
    // Dropped with its age, it agrees to nothing.
    let asked = before.last().filter(|m| m.author == Author::Operator);
    asked.map_or_else(Agreed::default, |m| Agreed {
        components: m.component_ids.iter().cloned().collect(),
        changes: m.allow_changes.is_some() && m.allow_changes == proposal.diagram_id,
    })
}

fn is_placed_as_saved(library: &LibraryListing, checked: &Checked) -> bool {
    checked.components.iter().all(|placed| {
        let entry = library
            .components
            .iter()
            .find(|c| c.id == placed.component_id);
        entry.is_some_and(|c| c.values_revision() == placed.values_revision)
    })
}

impl DiagramChatService {
    /// Save proposal `id`. A repeat returns what the first call saved.
    pub fn apply(
        &self,
        id: &str,
        request: &ApplyRequest,
        caller: CredentialClass,
    ) -> Result<Applied, ApplyError> {
        self.open(|chat| self.apply_open(chat, id, request, caller))
    }

    fn apply_open(
        &self,
        chat: &mut OpenChat<'_>,
        id: &str,
        request: &ApplyRequest,
        caller: CredentialClass,
    ) -> Result<Applied, ApplyError> {
        // Also expires old proposals.
        chat.save(self.now())?;
        let proposal = chat.conversation.proposal(id).ok_or(ApplyError::NotFound)?;
        let proposal = proposal.clone();
        if request.body_hash != proposal.body_hash {
            return Err(ApplyError::HashMismatch);
        }
        let diagram_id = proposal.diagram_id.clone().ok_or(ApplyError::NotPending)?;
        if let (ProposalState::Applied, Some(done)) = (proposal.state, &proposal.apply) {
            return Ok(Applied {
                diagram_id,
                revision: done.saved_revision.clone().unwrap_or_default(),
            });
        }
        if proposal.state != ProposalState::Pending {
            return Err(ApplyError::NotPending);
        }
        let current = match self.current(&proposal) {
            Ok(current) => current,
            Err(ApplyError::StaleRevision) => {
                self.make_stale(chat, id)?;
                return Err(ApplyError::StaleRevision);
            }
            Err(e) => return Err(e),
        };
        let checked = self.recheck(&proposal, current.as_ref(), request)?;
        let agreed = agreed(&chat.conversation, &proposal);
        let needed: Vec<String> = checked
            .parts
            .iter()
            .filter(|p| needs_approval(p, &checked.components, &agreed))
            .map(|p| p.id.clone())
            .collect();
        let missing = needed.iter().filter(|p| !request.approved.contains(*p));
        let missing: Vec<String> = missing.cloned().collect();
        if !missing.is_empty() {
            return Err(ApplyError::ApprovalRequired(missing));
        }
        if proposal.is_unrequested && !request.confirm_unrequested {
            return Err(ApplyError::UnrequestedTarget);
        }
        let record = ApplyRecord {
            saved_hash: sha256_hex(&checked.body),
            saved_revision: None,
            approvals: needed.len(),
            confirmed_unrequested: proposal.is_unrequested,
            confirmed: Vec::new(),
            caller: caller.as_str().into(),
        };
        let held = self.library.held(|library| {
            if !is_placed_as_saved(library, &checked) {
                return Err(ApplyError::ComponentChanged);
            }
            self.save_once(chat, &proposal, current.as_ref(), &checked, record, request)
        });
        held.map_err(|_| ApplyError::Unavailable)?
    }

    /// The diagram a change is for, still as the helper read it; `None` for a
    /// new one, whose id must still be free.
    fn current(&self, proposal: &Proposal) -> Result<Option<SharedDiagram>, ApplyError> {
        let id = proposal.diagram_id.as_deref().unwrap_or_default();
        match (self.diagrams.get(id), &proposal.read_revision) {
            (Err(DiagramSpaceError::NotFound), None) => Ok(None),
            (Ok(d), Some(read)) if d.revision() == *read => Ok(Some(d)),
            (Ok(_), _) => Err(ApplyError::StaleRevision),
            (Err(e), _) => Err(e.into()),
        }
    }

    /// The body to save, checked again as a whole, with its parts.
    fn recheck(
        &self,
        proposal: &Proposal,
        current: Option<&SharedDiagram>,
        request: &ApplyRequest,
    ) -> Result<Checked, ApplyError> {
        let body = self.store.body(&proposal.id)?;
        if sha256_hex(&body) != proposal.body_hash {
            return Err(ApplyError::HashMismatch);
        }
        let checked = match (&request.positions, proposal.needs_layout) {
            (Some(positions), true) => check_laid_out(&body, positions),
            (None, true) => return Err(ApplyError::NeedsLayout),
            (Some(_), false) => Err("it already has a layout".into()),
            (None, false) => {
                let before = current.map(|d| normalize_newlines(&d.fields.body));
                let components = proposal.components.clone();
                check_body(&proposal.diagram_type, before.as_deref(), &body, components)
            }
        };
        checked.map_err(ApplyError::Invalid)
    }

    /// Record that the save starts, save, and record that it is done. The
    /// caller holds the conversation and the library.
    fn save_once(
        &self,
        chat: &mut OpenChat<'_>,
        proposal: &Proposal,
        current: Option<&SharedDiagram>,
        checked: &Checked,
        record: ApplyRecord,
        request: &ApplyRequest,
    ) -> Result<Applied, ApplyError> {
        let id = &proposal.id;
        let fields = fields_to_save(proposal, current, checked);
        // Recorded before the save, so settling after a stop can audit it.
        let mut confirmed = Vec::new();
        for (_, finding) in self.diagrams.sensitive_in(&fields) {
            super::run::add_kind(&mut confirmed, finding.kind);
        }
        let record = ApplyRecord {
            confirmed,
            ..record
        };
        self.set_state(chat, id, ProposalState::Applying, Some(record.clone()))?;
        self.stop_point(Point::Applying)?;
        let saved = match self.save_diagram(proposal, current, fields, request) {
            Ok(saved) => saved,
            Err(ApplyError::StaleRevision) => {
                self.make_stale(chat, id)?;
                return Err(ApplyError::StaleRevision);
            }
            Err(e) => {
                self.set_state(chat, id, ProposalState::Pending, None)?;
                return Err(e);
            }
        };
        self.stop_point(Point::Saved)?;
        let applied = self.applied(chat, id, record, &saved.diagram)?;
        self.stop_point(Point::Applied)?;
        Ok(applied)
    }

    fn save_diagram(
        &self,
        proposal: &Proposal,
        current: Option<&SharedDiagram>,
        fields: DiagramFields,
        request: &ApplyRequest,
    ) -> Result<Saved, ApplyError> {
        let confirmed = request.confirm_sensitive;
        let saved = match current {
            Some(d) => self
                .diagrams
                .update(&d.id, &d.revision(), fields, confirmed),
            None => {
                let id = proposal.diagram_id.as_deref().unwrap_or_default();
                self.diagrams.create_with_id(id, fields, confirmed)
            }
        };
        Ok(saved?)
    }

    /// Record a save that happened: the audit line first, so a stop in
    /// between repeats the line rather than losing it.
    fn applied(
        &self,
        chat: &mut OpenChat<'_>,
        id: &str,
        record: ApplyRecord,
        diagram: &SharedDiagram,
    ) -> Result<Applied, ChatStoreError> {
        let revision = diagram.revision();
        self.audit.record(&ChatAudit {
            action: "diagram_chat.apply",
            caller: record.caller.clone(),
            id: id.to_string(),
            item: diagram.id.clone(),
            outcome: "ok",
            revision: revision.clone(),
            approvals: record.approvals,
            confirmed_unrequested: record.confirmed_unrequested,
            confirmed: record.confirmed.join(", "),
            ..ChatAudit::default()
        });
        let record = ApplyRecord {
            saved_revision: Some(revision.clone()),
            ..record
        };
        self.set_state(chat, id, ProposalState::Applied, Some(record))?;
        Ok(Applied {
            diagram_id: diagram.id.clone(),
            revision,
        })
    }

    fn make_stale(&self, chat: &mut OpenChat<'_>, id: &str) -> Result<(), ChatStoreError> {
        if let Some(p) = chat.conversation.proposal_mut(id) {
            p.reason = Some(CHANGED.into());
            let p = p.clone();
            chat.conversation.end_read(&p, self.now());
        }
        self.set_state(chat, id, ProposalState::Stale, None)
    }

    fn set_state(
        &self,
        chat: &mut OpenChat<'_>,
        id: &str,
        state: ProposalState,
        apply: Option<ApplyRecord>,
    ) -> Result<(), ChatStoreError> {
        if let Some(p) = chat.conversation.proposal_mut(id) {
            p.state = state;
            p.apply = apply;
        }
        chat.save(self.now())
    }

    /// Settle every Apply that a stopped daemon left half done. The caller
    /// holds the conversation, so none is still running. True if any was.
    pub(super) fn settle_applies(&self, chat: &mut OpenChat<'_>) -> bool {
        let applying = |p: &&Proposal| p.state == ProposalState::Applying;
        let left: Vec<Proposal> = chat
            .conversation
            .proposals
            .iter()
            .filter(applying)
            .cloned()
            .collect();
        for proposal in &left {
            if let Err(e) = self.settle_apply(chat, proposal) {
                tracing::warn!(id = %proposal.id, "diagram chat: an apply is not settled: {e}");
            }
        }
        !left.is_empty()
    }

    fn settle_apply(
        &self,
        chat: &mut OpenChat<'_>,
        proposal: &Proposal,
    ) -> Result<(), ChatStoreError> {
        let id = proposal.diagram_id.as_deref().unwrap_or_default();
        let record = proposal.apply.clone();
        match (self.diagrams.get(id), record) {
            (Ok(d), Some(record)) if sha256_hex(&d.fields.body) == record.saved_hash => {
                self.applied(chat, &proposal.id, record, &d).map(|_| ())
            }
            // Try again later: nothing is known yet.
            (Err(DiagramSpaceError::Io(_)), _) => Ok(()),
            _ => match self.current(proposal) {
                Ok(_) => self.set_state(chat, &proposal.id, ProposalState::Pending, None),
                Err(_) => self.make_stale(chat, &proposal.id),
            },
        }
    }

    /// Decide against proposal `id`, and return it.
    pub fn ignore(&self, id: &str, caller: CredentialClass) -> Result<ProposalView, ApplyError> {
        self.open(|chat| {
            chat.save(self.now())?;
            let proposal = chat.conversation.proposal(id).ok_or(ApplyError::NotFound)?;
            if proposal.state != ProposalState::Pending {
                return Err(ApplyError::NotPending);
            }
            let item = proposal.diagram_id.clone().unwrap_or_default();
            self.set_state(chat, id, ProposalState::Ignored, None)?;
            self.audit.record(&ChatAudit {
                item,
                ..ChatAudit::new("diagram_chat.ignore", caller, id)
            });
            let ignored = chat.conversation.proposal(id).ok_or(ApplyError::NotFound)?;
            Ok(self.show(&chat.conversation, ignored))
        })
    }

    /// Stop here if a test asked to, leaving the files as they are.
    fn stop_point(&self, point: Point) -> Result<(), ChatStoreError> {
        #[cfg(test)]
        if *self.stop_at.lock().unwrap() == Some(point) {
            return Err(std::io::Error::other("stopped").into());
        }
        let _ = point;
        Ok(())
    }
}

/// Why a proposal whose diagram moved on is stale.
pub(super) const CHANGED: &str = "The diagram changed after the helper read it.";

/// What applying `proposal` saves.
fn fields_to_save(
    proposal: &Proposal,
    current: Option<&SharedDiagram>,
    checked: &Checked,
) -> DiagramFields {
    let body = checked.body.clone();
    match current {
        // Only the body changes; the title and tags stay the operator's.
        Some(d) => DiagramFields {
            body,
            ..d.fields.clone()
        },
        None => DiagramFields {
            diagram_type: proposal.diagram_type.clone(),
            title: proposal.title.clone(),
            body,
            ..DiagramFields::default()
        },
    }
}
