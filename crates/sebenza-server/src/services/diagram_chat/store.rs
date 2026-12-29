//! The conversation on disk: one owner-only file with the messages, proposals
//! and grants, and one file per proposal body.
//!
//! Everything is read, changed and written while the folder's lock is held.
//! A running turn holds a second lock, so a turn marker or an `applying`
//! proposal found while its lock is free was abandoned, and is settled.

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use common::adapters::json_dir_store::{DirKind, HeldLock, JsonDirStore, LockedDir, ReadError};
use common::diagram_change::PlacedComponent;
use common::domain::shared_diagram::MAX_FILE_BYTES;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io;
use std::path::PathBuf;

/// The file format written, and the newest one read.
const SCHEMA_VERSION: u64 = 1;
/// The one conversation there is.
const CONVERSATION_ID: &str = "00000000000000000000000000";
const TURN_LOCK: &str = "turn.lock";
/// Most messages kept.
pub const MAX_MESSAGES: usize = 200;
/// Largest conversation file.
const MAX_CONVERSATION_BYTES: usize = 16 * 1024 * 1024;
/// How long an undecided proposal is kept.
const PROPOSAL_DAYS: i64 = 7;

const CONVERSATION: DirKind = DirKind {
    folder: "diagram chat",
    record: "conversation",
    max_bytes: MAX_CONVERSATION_BYTES,
};
const BODIES: DirKind = DirKind {
    folder: "diagram chat bodies",
    record: "proposal",
    max_bytes: MAX_FILE_BYTES,
};

/// Why the conversation could not be read or changed.
#[derive(Debug, thiserror::Error)]
pub enum ChatStoreError {
    /// Clear removes it.
    #[error("the conversation file cannot be used: it {0}")]
    Damaged(String),
    /// Never overwritten, not even by Clear.
    #[error("the conversation was written by a newer version of Sebenza")]
    Newer,
    #[error("the conversation cannot be read or written: {0}")]
    Io(#[from] io::Error),
}

const NEWER: &str = "was written by a newer version of Sebenza";

impl From<ReadError> for ChatStoreError {
    fn from(e: ReadError) -> Self {
        match e {
            ReadError::Unusable(reason) if reason == NEWER => ChatStoreError::Newer,
            ReadError::Unusable(reason) => ChatStoreError::Damaged(reason),
            ReadError::Missing => ChatStoreError::Damaged("is missing".into()),
            ReadError::Io(e) => ChatStoreError::Io(e),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Author {
    Operator,
    Helper,
    /// A turn that failed, with a fixed message.
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Message {
    pub id: String,
    pub author: Author,
    pub text: String,
    pub created_at: String,
    /// Where it was sent, or where it came from. Empty on an operator message
    /// that was never sent, and on an error.
    #[serde(default)]
    pub provider: String,
    /// Grants it was sent under, those of the history sent with it included.
    #[serde(default)]
    pub grants_used: Vec<String>,
    #[serde(default)]
    pub selected_id: Option<String>,
    #[serde(default)]
    pub target_ids: Vec<String>,
    #[serde(default)]
    pub component_ids: Vec<String>,
    /// The one diagram whose changes, but not removals, were approved ahead.
    #[serde(default)]
    pub allow_changes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProposalState {
    Pending,
    Applying,
    Applied,
    Ignored,
    Stale,
    /// It failed its checks.
    Refused,
}

/// A proposal without its body, which has a file of its own while it is
/// pending or applying.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Proposal {
    pub id: String,
    /// The helper's message it came with.
    pub message_id: String,
    /// The diagram it changes, or the id its new diagram will get. `None` on
    /// a refused proposal that names no diagram we know.
    pub diagram_id: Option<String>,
    pub is_new: bool,
    pub title: String,
    pub diagram_type: String,
    /// The revision the helper read; `None` for a new diagram.
    pub read_revision: Option<String>,
    /// SHA-256 of the body as proposed.
    pub body_hash: String,
    pub state: ProposalState,
    /// Why it is refused or stale.
    #[serde(default)]
    pub reason: Option<String>,
    pub created_at: String,
    /// The operator did not pick its diagram as a target.
    #[serde(default)]
    pub is_unrequested: bool,
    /// A new BPMN diagram the page still has to lay out.
    #[serde(default)]
    pub needs_layout: bool,
    /// Kinds of sensitive-looking text in the body.
    #[serde(default)]
    pub sensitive: Vec<String>,
    #[serde(default)]
    pub components: Vec<PlacedComponent>,
    /// Written as Apply starts, so an interrupted one can be settled.
    #[serde(default)]
    pub apply: Option<ApplyRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyRecord {
    /// SHA-256 of the body as saved, any layout included.
    pub saved_hash: String,
    /// The diagram's revision once saved.
    #[serde(default)]
    pub saved_revision: Option<String>,
    /// How many parts the operator had to approve.
    pub approvals: usize,
    pub confirmed_unrequested: bool,
    /// Kinds of sensitive-looking text the operator confirmed.
    pub confirmed: Vec<String>,
    /// The credential class that applied it.
    pub caller: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Diagram,
    Component,
    Message,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GrantEnd {
    Revoked,
    /// The item changed or is gone.
    Changed,
    Provider,
}

/// The operator's permission to send one flagged item to one provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Grant {
    pub id: String,
    pub kind: ItemKind,
    /// `None` for a message, which its revision identifies.
    pub item_id: Option<String>,
    pub revision: String,
    pub provider: String,
    pub created_at: String,
    #[serde(default)]
    pub ended_at: Option<String>,
    #[serde(default)]
    pub ended_why: Option<GrantEnd>,
}

impl Grant {
    pub fn is_live(&self) -> bool {
        self.ended_at.is_none()
    }

    pub fn end(&mut self, why: GrantEnd, now: DateTime<Utc>) {
        self.ended_at.get_or_insert_with(|| stamp(now));
        self.ended_why = Some(why);
    }

    /// Whether both are for the same item, at any revision.
    fn is_same_item(&self, other: &Grant) -> bool {
        let by_text = self.kind != ItemKind::Message || self.revision == other.revision;
        self.kind == other.kind && self.item_id == other.item_id && by_text
    }
}

/// An item that may only be sent once the operator allows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Withheld {
    pub kind: ItemKind,
    /// `None` for the message being sent.
    pub id: Option<String>,
    pub title: String,
    pub revision: String,
    pub provider: String,
}

/// The turn that is running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TurnMarker {
    pub message_id: String,
    /// The folder with its copies.
    pub directory: PathBuf,
    pub started_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Conversation {
    pub(super) schema_version: u64,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub proposals: Vec<Proposal>,
    #[serde(default)]
    pub grants: Vec<Grant>,
    /// What the last turn did not send.
    #[serde(default)]
    pub withheld: Vec<Withheld>,
    #[serde(default)]
    pub turn: Option<TurnMarker>,
}

impl Conversation {
    /// The live grant that lets `kind` item at `revision` go to `provider`.
    pub fn grant_for(
        &self,
        kind: ItemKind,
        item_id: Option<&str>,
        revision: &str,
        provider: &str,
    ) -> Option<&Grant> {
        self.grants.iter().find(|g| {
            g.is_live()
                && g.kind == kind
                && g.item_id.as_deref() == item_id
                && g.revision == revision
                && g.provider == provider
        })
    }

    /// End grant `id` and every earlier grant for the same item, so nothing
    /// sent under any of them is sent again. False when there is none.
    pub fn revoke(&mut self, id: &str, now: DateTime<Utc>) -> bool {
        let Some(at) = self.grants.iter().position(|g| g.id == id) else {
            return false;
        };
        let revoked = self.grants[at].clone();
        let same = self.grants.iter_mut().filter(|g| g.is_same_item(&revoked));
        same.for_each(|g| g.end(GrantEnd::Revoked, now));
        true
    }

    /// End the grant for the text `stale` was made from: it was seen to have
    /// changed since. A grant for a later text stays.
    pub fn end_read(&mut self, stale: &Proposal, now: DateTime<Utc>) {
        let is_read = |g: &&mut Grant| {
            g.is_live()
                && g.kind == ItemKind::Diagram
                && g.item_id == stale.diagram_id
                && Some(&g.revision) == stale.read_revision.as_ref()
        };
        let read = self.grants.iter_mut().filter(is_read);
        read.for_each(|g| g.end(GrantEnd::Changed, now));
    }

    pub fn proposal(&self, id: &str) -> Option<&Proposal> {
        self.proposals.iter().find(|p| p.id == id)
    }

    pub fn proposal_mut(&mut self, id: &str) -> Option<&mut Proposal> {
        self.proposals.iter_mut().find(|p| p.id == id)
    }

    /// Make undecided proposals older than the limit stale.
    fn expire(&mut self, now: DateTime<Utc>) {
        let oldest = now - Duration::days(PROPOSAL_DAYS);
        let is_old = |p: &&mut Proposal| {
            let created = DateTime::parse_from_rfc3339(&p.created_at);
            p.state == ProposalState::Pending && created.is_ok_and(|at| at < oldest)
        };
        for p in self.proposals.iter_mut().filter(is_old) {
            p.state = ProposalState::Stale;
            p.reason = Some(format!("It was not applied within {PROPOSAL_DAYS} days."));
        }
    }

    /// Drop the oldest message, its proposals, and ended grants nothing kept
    /// was sent under.
    fn drop_oldest(&mut self) {
        let dropped = self.messages.remove(0);
        self.proposals.retain(|p| p.message_id != dropped.id);
        let used: HashSet<&String> = self.messages.iter().flat_map(|m| &m.grants_used).collect();
        self.grants.retain(|g| g.is_live() || used.contains(&g.id));
    }
}

/// The body file of one proposal.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BodyFile {
    schema_version: u64,
    id: String,
    body: String,
}

pub fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Read a file of this schema, or say why it cannot be used.
fn decode<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| "is not valid JSON")?;
    match value["schemaVersion"].as_u64() {
        Some(SCHEMA_VERSION) => {}
        Some(v) if v > SCHEMA_VERSION => return Err(NEWER.into()),
        _ => return Err("has no supported schemaVersion".into()),
    }
    serde_json::from_value(value).map_err(|_| "has a missing, unknown or wrong field".into())
}

/// The folder with the conversation and the bodies.
pub struct ChatStore {
    files: JsonDirStore,
    bodies: JsonDirStore,
}

/// `~/.ai/sebenza/diagram-chat`.
pub fn default_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    PathBuf::from(home).join(".ai/sebenza/diagram-chat")
}

impl ChatStore {
    pub fn new(dir: PathBuf) -> Self {
        ChatStore {
            bodies: JsonDirStore::new(dir.join("bodies"), BODIES),
            files: JsonDirStore::new(dir, CONVERSATION),
        }
    }

    /// The conversation as it is; empty when there is none yet.
    pub fn read(&self) -> Result<Conversation, ChatStoreError> {
        match self.files.read(CONVERSATION_ID, |_, text| decode(text)) {
            Err(ReadError::Missing) => Ok(Conversation {
                schema_version: SCHEMA_VERSION,
                ..Conversation::default()
            }),
            other => Ok(other?),
        }
    }

    /// The body of proposal `id`.
    pub fn body(&self, id: &str) -> Result<String, ChatStoreError> {
        let read = |id: &str, text: &str| match decode::<BodyFile>(text)? {
            file if file.id == id => Ok(file.body),
            _ => Err("has another proposal's id".to_string()),
        };
        Ok(self.bodies.read(id, read)?)
    }

    /// Take the turn, or `None` while one runs.
    pub fn try_turn(&self) -> io::Result<Option<HeldLock>> {
        self.files.try_hold(TURN_LOCK)
    }

    /// Run `change` on the conversation while no one else can change it. Only
    /// what it saves is kept.
    pub fn locked<T, E: From<ChatStoreError>>(
        &self,
        change: impl FnOnce(&mut OpenChat<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let run = |files: &LockedDir<'_>| {
            let run = |bodies: &LockedDir<'_>| {
                let conversation = self.read()?;
                Ok::<_, ChatStoreError>(change(&mut OpenChat {
                    store: self,
                    files,
                    bodies,
                    conversation,
                }))
            };
            self.bodies.locked(run)
        };
        self.files.locked(run)?
    }

    /// Delete everything, a damaged conversation included.
    pub fn clear(&self) -> Result<(), ChatStoreError> {
        self.files.locked(|files| {
            match self.read() {
                Err(e @ (ChatStoreError::Newer | ChatStoreError::Io(_))) => return Err(e),
                Err(ChatStoreError::Damaged(_)) | Ok(_) => {}
            }
            if self.files.names()?.iter().any(|n| n == CONVERSATION_ID) {
                files.delete(CONVERSATION_ID)?;
            }
            self.bodies
                .locked(|bodies| self.sweep(bodies, &HashSet::new()))
        })
    }

    /// Delete every body but those in `keep`.
    fn sweep(&self, bodies: &LockedDir<'_>, keep: &HashSet<&str>) -> Result<(), ChatStoreError> {
        for name in self.bodies.names()? {
            // A file that is not named after a proposal is not ours.
            if !keep.contains(name.as_str()) && common::util::id::is_ulid(&name) {
                bodies.delete(&name)?;
            }
        }
        Ok(())
    }
}

/// The conversation while its lock is held.
pub struct OpenChat<'a> {
    store: &'a ChatStore,
    files: &'a LockedDir<'a>,
    bodies: &'a LockedDir<'a>,
    pub conversation: Conversation,
}

impl OpenChat<'_> {
    /// Keep the conversation as it is now, within its limits, then delete the
    /// bodies nothing needs any more.
    pub fn save(&mut self, now: DateTime<Utc>) -> Result<(), ChatStoreError> {
        self.conversation.expire(now);
        while self.conversation.messages.len() > MAX_MESSAGES {
            self.conversation.drop_oldest();
        }
        let mut text = self.encoded()?;
        while text.len() > MAX_CONVERSATION_BYTES && !self.conversation.messages.is_empty() {
            self.conversation.drop_oldest();
            text = self.encoded()?;
        }
        self.files.put(CONVERSATION_ID, &text)?;
        let undecided =
            |p: &&Proposal| matches!(p.state, ProposalState::Pending | ProposalState::Applying);
        let proposals = self.conversation.proposals.iter();
        let keep = proposals.filter(undecided).map(|p| p.id.as_str()).collect();
        self.store.sweep(self.bodies, &keep)
    }

    fn encoded(&self) -> Result<String, ChatStoreError> {
        let text = serde_json::to_string(&self.conversation).map_err(io::Error::from)?;
        Ok(text + "\n")
    }

    /// Write a body. Its proposal must be saved next, or it is swept.
    pub fn put_body(&self, id: &str, body: &str) -> Result<(), ChatStoreError> {
        let file = BodyFile {
            schema_version: SCHEMA_VERSION,
            id: id.to_string(),
            body: body.to_string(),
        };
        let text = serde_json::to_string(&file).map_err(io::Error::from)?;
        Ok(self.bodies.put(id, &text)?)
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
