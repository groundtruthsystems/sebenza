//! The conversation as the page and the CLI show it. Nothing here scans.

use super::DiagramChatService;
use super::apply::{CHANGED, agreed};
use super::store::{
    ChatStoreError, Conversation, Grant, Message, Proposal, ProposalState, TurnMarker, Withheld,
};
use common::diagram_change::{Part, component_parts, list_parts, needs_approval};
use common::domain::note_codec::{is_diagram, normalize_newlines};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatView {
    pub messages: Vec<Message>,
    pub proposals: Vec<ProposalView>,
    pub turn: Option<TurnView>,
    /// Where the next message would go; `None` when the helper cannot run.
    pub provider: Option<String>,
    /// Why the helper cannot run.
    pub provider_problem: Option<String>,
    pub withheld: Vec<Withheld>,
    pub grants: Vec<Grant>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnView {
    pub message_id: String,
    pub started_at: String,
    /// It has no slot to run in yet.
    pub is_waiting: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalView {
    pub id: String,
    pub message_id: String,
    pub diagram_id: Option<String>,
    pub is_new: bool,
    pub title: String,
    #[serde(rename = "type")]
    pub diagram_type: String,
    pub state: ProposalState,
    pub reason: Option<String>,
    pub created_at: String,
    /// The body and its parts, only while it is pending.
    pub body: Option<String>,
    pub body_hash: String,
    pub parts: Vec<PartView>,
    pub is_unrequested: bool,
    pub needs_layout: bool,
    /// Kinds of sensitive-looking text in the body.
    pub sensitive: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartView {
    #[serde(flatten)]
    pub part: Part,
    /// The operator must tick it before Apply.
    pub needs_approval: bool,
}

impl DiagramChatService {
    /// Everything there is to show.
    pub fn view(&self) -> Result<ChatView, ChatStoreError> {
        let conversation = self.read_settled()?;
        let provider = self.host.provider();
        let proposals = conversation.proposals.iter();
        let turn = |t: &TurnMarker| TurnView {
            message_id: t.message_id.clone(),
            started_at: t.started_at.clone(),
            is_waiting: self.is_waiting(),
        };
        Ok(ChatView {
            proposals: proposals.map(|p| self.show(&conversation, p)).collect(),
            turn: conversation.turn.as_ref().map(turn),
            provider_problem: provider.as_ref().err().map(|e| e.to_string()),
            provider: provider.ok(),
            messages: conversation.messages,
            withheld: conversation.withheld,
            grants: conversation.grants,
        })
    }

    pub(super) fn show(&self, conversation: &Conversation, p: &Proposal) -> ProposalView {
        let mut view = ProposalView {
            id: p.id.clone(),
            message_id: p.message_id.clone(),
            diagram_id: p.diagram_id.clone(),
            is_new: p.is_new,
            title: p.title.clone(),
            diagram_type: p.diagram_type.clone(),
            state: p.state,
            reason: p.reason.clone(),
            created_at: p.created_at.clone(),
            body: None,
            body_hash: p.body_hash.clone(),
            parts: Vec::new(),
            is_unrequested: p.is_unrequested,
            needs_layout: p.needs_layout,
            sensitive: p.sensitive.clone(),
        };
        if p.state != ProposalState::Pending {
            return view;
        }
        let Some((body, parts)) = self.parts_of(p) else {
            // Shown so, and recorded when it is next applied.
            view.state = ProposalState::Stale;
            view.reason = Some(CHANGED.into());
            return view;
        };
        let agreed = agreed(conversation, p);
        view.body = Some(body);
        view.parts = parts
            .into_iter()
            .map(|part| PartView {
                needs_approval: needs_approval(&part, &p.components, &agreed),
                part,
            })
            .collect();
        view
    }

    /// The body of `p` and what it would change, unless its diagram moved on.
    fn parts_of(&self, p: &Proposal) -> Option<(String, Vec<Part>)> {
        let body = self.store.body(&p.id).ok()?;
        let parts = match &p.read_revision {
            None => component_parts(&body, &p.components),
            Some(read) => {
                let id = p.diagram_id.as_deref()?;
                let current = self.diagrams.get(id).ok()?;
                if current.revision() != *read {
                    return None;
                }
                let before = normalize_newlines(&current.fields.body);
                list_parts(&before, &body, is_diagram(&p.diagram_type))
            }
        };
        Some((body, parts))
    }
}
