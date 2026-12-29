//! The Diagrams page's chat helper (track `diagram_helper_20261225`): turns,
//! grants, proposals and Apply. The helper only proposes; everything it
//! returns is untrusted until the checks here have passed and the operator
//! has approved it.

mod apply;
pub mod audit;
pub mod provider;
pub mod reply;
mod run;
pub mod store;
pub mod turn;
pub mod view;

use crate::operator_routes::FactorySettings;
use crate::services::role_runner::RoleRunner;
pub use apply::{ApplyError, ApplyRequest};
use audit::{ChatAudit, ChatAuditSink};
use chrono::{DateTime, Utc};
use common::adapters::json_dir_store::HeldLock;
use common::domain::shared_diagram::SharedDiagram;
use common::domain::solution::{CredentialClass, sha256_hex};
use common::services::content_scan::note_scan_findings;
use common::services::diagram_library::DiagramLibraryService;
use common::services::diagram_space::{DiagramSpaceError, DiagramSpaceService};
use common::util::id::{is_ulid, random_ulid};
use provider::{HelperHost, HelperReady, HelperRefusal};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use store::{
    Author, ChatStore, ChatStoreError, Conversation, Grant, GrantEnd, ItemKind, Message, OpenChat,
    TurnMarker, Withheld, stamp,
};

/// Longest message the operator can send, in bytes.
pub const MAX_TEXT_BYTES: usize = 16 * 1024;
/// Most targets or components on one message.
const MAX_PICKS: usize = 20;

/// Why a call was refused. No message quotes the conversation or a diagram.
#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("the message is over the {MAX_TEXT_BYTES}-byte limit")]
    TooLarge,
    #[error(transparent)]
    AgentRefused(#[from] HelperRefusal),
    #[error("the helper is still answering the last message")]
    TurnRunning,
    /// Nothing was stored or sent; these need the operator's permission.
    #[error("some text looks sensitive and needs your permission to be sent")]
    NeedsGrant(Vec<Withheld>),
    #[error("the item or the provider changed; look at it again before allowing it")]
    StaleGrant,
    #[error("there is no such {0}")]
    NotFound(&'static str),
    #[error(transparent)]
    Store(#[from] ChatStoreError),
    /// The settings, the library or a diagram could not be read.
    #[error("{0} could not be read")]
    Unavailable(&'static str),
}

impl From<std::io::Error> for ChatError {
    fn from(e: std::io::Error) -> Self {
        ChatError::Store(e.into())
    }
}

impl ChatError {
    /// The stable machine code.
    pub fn code(&self) -> &'static str {
        match self {
            ChatError::Invalid(_) => "invalid",
            ChatError::TooLarge => "too_large",
            ChatError::AgentRefused(_) => "agent_refused",
            ChatError::TurnRunning => "turn_running",
            ChatError::NeedsGrant(_) => "needs_grant",
            ChatError::StaleGrant => "stale_grant",
            ChatError::NotFound(_) => "not_found",
            ChatError::Store(ChatStoreError::Newer) => "newer_conversation",
            ChatError::Store(ChatStoreError::Damaged(_)) => "damaged_conversation",
            ChatError::Store(ChatStoreError::Io(_)) => "storage_failed",
            ChatError::Unavailable(_) => "unavailable",
        }
    }
}

/// What the operator sends.
#[derive(Debug, Clone, Default)]
pub struct Say {
    pub text: String,
    pub selected_id: Option<String>,
    pub target_ids: Vec<String>,
    pub component_ids: Vec<String>,
    /// The one picked diagram whose changes need no tick. Never removals.
    pub allow_changes: Option<String>,
}

impl Say {
    fn check(&self) -> Result<(), ChatError> {
        if self.text.len() > MAX_TEXT_BYTES {
            return Err(ChatError::TooLarge);
        }
        if self.text.trim().is_empty() {
            return Err(ChatError::Invalid("a message needs text"));
        }
        if self.target_ids.len().max(self.component_ids.len()) > MAX_PICKS {
            return Err(ChatError::Invalid(
                "too many diagrams or components are picked",
            ));
        }
        let ids = self.target_ids.iter().chain(&self.component_ids);
        let mut ids = ids.chain(&self.selected_id).chain(&self.allow_changes);
        if !ids.all(|id| is_ulid(id)) {
            return Err(ChatError::Invalid("a picked id is not valid"));
        }
        let is_picked =
            |id: &String| self.selected_id.as_ref() == Some(id) || self.target_ids.contains(id);
        match self.allow_changes.as_ref().is_none_or(is_picked) {
            true => Ok(()),
            false => Err(ChatError::Invalid(
                "changes can only be allowed for a picked diagram",
            )),
        }
    }
}

/// The permission the operator gives for one item.
#[derive(Debug, Clone)]
pub struct GrantRequest {
    pub kind: ItemKind,
    pub id: Option<String>,
    pub revision: String,
    pub provider: String,
}

type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// Where the service keeps and finds everything.
pub struct ChatParts {
    /// The conversation's folder.
    pub dir: PathBuf,
    /// Where turn folders are made.
    pub temp_root: PathBuf,
    pub diagrams: Arc<DiagramSpaceService>,
    pub library: Arc<DiagramLibraryService>,
    pub roles: Arc<RoleRunner>,
    pub factory: Arc<FactorySettings>,
    pub host: HelperHost,
    pub audit: Arc<dyn ChatAuditSink>,
}

/// Owns the conversation and everything that happens to it.
pub struct DiagramChatService {
    store: ChatStore,
    temp_root: PathBuf,
    diagrams: Arc<DiagramSpaceService>,
    library: Arc<DiagramLibraryService>,
    roles: Arc<RoleRunner>,
    factory: Arc<FactorySettings>,
    host: HelperHost,
    audit: Arc<dyn ChatAuditSink>,
    clock: Clock,
    /// The turn has no slot to run in yet.
    waiting: Arc<AtomicBool>,
    /// Where Apply stops, as if the daemon had been killed there.
    #[cfg(test)]
    stop_at: std::sync::Mutex<Option<apply::Point>>,
}

/// A turn that was accepted: its message is stored and it holds the lock.
struct Accepted {
    /// Held until the turn ends.
    _turn: HeldLock,
    message: Message,
    directory: PathBuf,
    ready: HelperReady,
    model: Option<String>,
    timeout: Duration,
    caller: CredentialClass,
}

impl DiagramChatService {
    pub fn new(parts: ChatParts) -> Self {
        // The real path, since the CLI resolves links before it compares.
        let temp_root = parts.temp_root.canonicalize().unwrap_or(parts.temp_root);
        DiagramChatService {
            store: ChatStore::new(parts.dir),
            temp_root,
            diagrams: parts.diagrams,
            library: parts.library,
            roles: parts.roles,
            factory: parts.factory,
            host: parts.host,
            audit: parts.audit,
            clock: Arc::new(Utc::now),
            waiting: Arc::new(AtomicBool::new(false)),
            #[cfg(test)]
            stop_at: std::sync::Mutex::new(None),
        }
    }

    /// Use this clock. For tests.
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    /// Whether the running turn still waits for a free slot.
    pub fn is_waiting(&self) -> bool {
        self.waiting.load(Ordering::SeqCst)
    }

    /// Settle what a stopped daemon left behind, and drop what expired. Runs
    /// at startup and then every hour.
    pub fn settle(&self) -> Result<(), ChatError> {
        let turn = self.store.try_turn()?;
        self.open(|chat| {
            if turn.is_some() {
                self.settle_turn(chat);
            }
            if let Ok(provider) = self.host.provider() {
                self.end_stale_grants(&mut chat.conversation, &provider);
            }
            Ok(chat.save(self.now())?)
        })
    }

    /// The conversation with every grant that no longer fits ended, for good:
    /// what was seen to change must not count again once it is back, not even
    /// when a turn runs. Also the provider now in use, if it is known.
    fn read_settled(
        &self,
    ) -> Result<(Conversation, Result<String, HelperRefusal>), ChatStoreError> {
        let mut seen = self.store.read()?;
        if seen.turn.is_some()
            && let Some(_turn) = self.store.try_turn()?
        {
            // Whoever ran the turn is gone. If that cannot be saved now, the
            // page still shows the rest.
            let settled = self.open(|chat| {
                self.settle_turn(chat);
                chat.save(self.now())?;
                Ok::<_, ChatStoreError>(chat.conversation.clone())
            });
            seen = settled.unwrap_or(seen);
        }
        // Read after the grants, so none is newer than the provider.
        let provider = self.host.provider();
        let Ok(in_use) = &provider else {
            return Ok((seen, provider));
        };
        let live = |c: &Conversation| c.grants.iter().filter(|g| g.is_live()).count();
        let before = live(&seen);
        if before == 0 {
            return Ok((seen, provider));
        }
        self.end_stale_grants(&mut seen, in_use);
        if live(&seen) == before {
            return Ok((seen, provider));
        }
        let settled = self.open(|chat| {
            // As it was seen: by now the item may be back as it was.
            for grant in chat.conversation.grants.iter_mut().filter(|g| g.is_live()) {
                if let Some(ended) = seen.grants.iter().find(|g| g.id == grant.id) {
                    *grant = ended.clone();
                }
            }
            chat.save(self.now())?;
            Ok::<_, ChatStoreError>(chat.conversation.clone())
        })?;
        Ok((settled, provider))
    }

    /// Run `change` on the conversation, once any Apply that a stopped daemon
    /// left half done is settled.
    fn open<T, E: From<ChatStoreError>>(
        &self,
        change: impl FnOnce(&mut OpenChat<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.store.locked(|chat| {
            if self.settle_applies(chat) {
                chat.save(self.now())?;
            }
            change(chat)
        })
    }

    /// End the turn on record. The caller holds the turn lock, so whoever ran
    /// it is gone.
    fn settle_turn(&self, chat: &mut OpenChat<'_>) {
        let Some(turn) = chat.conversation.turn.take() else {
            return;
        };
        turn::remove_directory(&self.temp_root, &turn.directory);
        let text = run::TurnFailure::Interrupted.to_string();
        let failed = self.new_message(Author::Error, text);
        chat.conversation.messages.push(failed);
    }

    fn new_message(&self, author: Author, text: String) -> Message {
        Message {
            id: random_ulid(),
            author,
            text,
            created_at: stamp(self.now()),
            provider: String::new(),
            grants_used: Vec::new(),
            selected_id: None,
            target_ids: Vec::new(),
            component_ids: Vec::new(),
            allow_changes: None,
        }
    }

    /// Accept a message and start its turn. Returns the message's id.
    pub async fn say(
        self: &Arc<Self>,
        say: Say,
        caller: CredentialClass,
    ) -> Result<String, ChatError> {
        say.check()?;
        let ready = self.host.ready().await?;
        let this = self.clone();
        // On its own, so a stored message is answered even if the caller goes.
        let started = tokio::spawn(async move {
            let service = this.clone();
            let accept = move || service.accept(say, ready, caller);
            let accepted = tokio::task::spawn_blocking(accept)
                .await
                .map_err(|_| ChatError::Unavailable("the conversation"))??;
            let id = accepted.message.id.clone();
            tokio::spawn(async move { this.run_turn(accepted).await });
            Ok(id)
        });
        let id = started.await;
        id.map_err(|_| ChatError::Unavailable("the conversation"))?
    }

    /// Check and store a message, unless a turn runs or something needs a
    /// grant first.
    fn accept(
        &self,
        say: Say,
        ready: HelperReady,
        caller: CredentialClass,
    ) -> Result<Accepted, ChatError> {
        let config = self.factory.load();
        let profile = config
            .map_err(|_| ChatError::Unavailable("~/.ai/sebenza.yaml"))?
            .diagram_helper();
        let home = self.host.home();
        let home = home.canonicalize().unwrap_or(home);
        if turn::is_denied(&home, &self.temp_root) {
            return Err(ChatError::Invalid(
                "the temporary folder is one the helper may not read; set TMPDIR to another \
                 folder and restart Sebenza",
            ));
        }
        let turn = self.store.try_turn()?.ok_or(ChatError::TurnRunning)?;
        let selected = match &say.selected_id {
            Some(id) => Some(self.usable(id)?),
            None => None,
        };
        self.open(|chat| {
            self.settle_turn(chat);
            self.settle_grants(&mut chat.conversation, &ready.provider);
            chat.save(self.now())?;
            let needed = needed_grants(
                &chat.conversation,
                &say.text,
                selected.as_ref(),
                &ready.provider,
            );
            if !needed.is_empty() {
                return Err(ChatError::NeedsGrant(needed));
            }
            let message = Message {
                selected_id: say.selected_id,
                target_ids: say.target_ids,
                component_ids: say.component_ids,
                allow_changes: say.allow_changes,
                ..self.new_message(Author::Operator, say.text)
            };
            let directory = turn::new_directory(&self.temp_root);
            chat.conversation.messages.push(message.clone());
            chat.conversation.turn = Some(TurnMarker {
                message_id: message.id.clone(),
                directory: directory.clone(),
                started_at: message.created_at.clone(),
            });
            chat.save(self.now())?;
            Ok(Accepted {
                _turn: turn,
                message,
                directory,
                ready,
                model: profile.model,
                timeout: Duration::from_secs(profile.timeout_secs),
                caller,
            })
        })
    }

    /// The selected diagram, which must be there and usable.
    fn usable(&self, id: &str) -> Result<SharedDiagram, ChatError> {
        self.diagrams.get(id).map_err(|e| match e {
            DiagramSpaceError::NotFound | DiagramSpaceError::InvalidId => {
                ChatError::NotFound("diagram")
            }
            _ => ChatError::Unavailable("the selected diagram"),
        })
    }

    /// End the grants that no longer fit, and tell whether `expected` is still
    /// the provider in use.
    fn settle_grants(&self, conversation: &mut Conversation, expected: &str) -> bool {
        let now = self.host.provider();
        let in_use = now.as_deref().unwrap_or(expected);
        self.end_stale_grants(conversation, in_use);
        now.as_deref() == Ok(expected)
    }

    /// End every grant whose item changed or whose provider is no longer the
    /// one in use. An ended grant never works again.
    fn end_stale_grants(&self, conversation: &mut Conversation, provider: &str) {
        let library = self
            .library
            .list()
            .map(|l| l.components)
            .unwrap_or_default();
        let components: HashMap<String, String> = library
            .iter()
            .map(|c| (c.id.clone(), c.revision()))
            .collect();
        let now = self.now();
        for grant in conversation.grants.iter_mut().filter(|g| g.is_live()) {
            let id = grant.item_id.as_deref().unwrap_or_default();
            let current = match grant.kind {
                ItemKind::Message => Some(grant.revision.clone()),
                ItemKind::Component => components.get(id).cloned(),
                ItemKind::Diagram => self.diagrams.get(id).ok().map(|d| d.revision()),
            };
            if grant.provider != provider {
                grant.end(GrantEnd::Provider, now);
            } else if current.as_ref() != Some(&grant.revision) {
                grant.end(GrantEnd::Changed, now);
            }
        }
    }

    /// Let one flagged item go to the provider now in use.
    pub fn grant(
        &self,
        request: GrantRequest,
        caller: CredentialClass,
    ) -> Result<Grant, ChatError> {
        let _turn = self.store.try_turn()?.ok_or(ChatError::TurnRunning)?;
        let provider = self.host.provider()?;
        // Before anything is refused: a grant that went stale since the last
        // message must not work again once its item or provider is back.
        self.open(|chat| {
            self.settle_turn(chat);
            self.end_stale_grants(&mut chat.conversation, &provider);
            chat.save(self.now())
        })?;
        if request.provider != provider {
            return Err(ChatError::StaleGrant);
        }
        let current = match (request.kind, &request.id) {
            (ItemKind::Message, None) => {
                let is_hash = |c: char| matches!(c, '0'..='9' | 'a'..='f');
                let revision = &request.revision;
                (revision.len() == 64 && revision.chars().all(is_hash)).then(|| revision.clone())
            }
            (ItemKind::Diagram, Some(id)) => self.diagrams.get(id).ok().map(|d| d.revision()),
            (ItemKind::Component, Some(id)) => self.library.get(id).ok().map(|c| c.revision()),
            _ => return Err(ChatError::Invalid("an item needs its kind and id")),
        };
        if current.as_ref() != Some(&request.revision) {
            return Err(ChatError::StaleGrant);
        }
        let grant = Grant {
            id: random_ulid(),
            kind: request.kind,
            item_id: request.id,
            revision: request.revision,
            provider,
            created_at: stamp(self.now()),
            ended_at: None,
            ended_why: None,
        };
        self.open(|chat| {
            self.end_stale_grants(&mut chat.conversation, &grant.provider);
            chat.save(self.now())?;
            let c = &mut chat.conversation;
            let item = grant.item_id.as_deref();
            if let Some(same) = c.grant_for(grant.kind, item, &grant.revision, &grant.provider) {
                return Ok(same.clone());
            }
            c.grants.push(grant.clone());
            chat.save(self.now())?;
            self.audit.record(&ChatAudit {
                item: grant.item_id.clone().unwrap_or_default(),
                provider: grant.provider.clone(),
                ..ChatAudit::new("diagram_chat.grant", caller, &grant.id)
            });
            Ok(grant)
        })
    }

    /// Take back a grant, ended ones included: what was sent under it, or
    /// under any earlier grant for the item, is not sent again.
    pub fn revoke(&self, id: &str, caller: CredentialClass) -> Result<(), ChatError> {
        let _turn = self.store.try_turn()?.ok_or(ChatError::TurnRunning)?;
        self.open(|chat| {
            self.settle_turn(chat);
            if !chat.conversation.revoke(id, self.now()) {
                return Err(ChatError::NotFound("permission"));
            }
            chat.save(self.now())?;
            self.audit
                .record(&ChatAudit::new("diagram_chat.revoke", caller, id));
            Ok(())
        })
    }

    /// Delete the messages, proposals and grants, even a damaged file.
    pub fn clear(&self, caller: CredentialClass) -> Result<(), ChatError> {
        let _turn = self.store.try_turn()?.ok_or(ChatError::TurnRunning)?;
        if let Ok(Some(turn)) = self.store.read().map(|c| c.turn) {
            turn::remove_directory(&self.temp_root, &turn.directory);
        }
        self.store.clear()?;
        self.audit
            .record(&ChatAudit::new("diagram_chat.clear", caller, ""));
        Ok(())
    }
}

/// What must be allowed before the message can be sent: its own text, and the
/// selected diagram. Anything else flagged is only left out.
fn needed_grants(
    conversation: &Conversation,
    text: &str,
    selected: Option<&SharedDiagram>,
    provider: &str,
) -> Vec<Withheld> {
    let mut needed = Vec::new();
    let mut need = |kind, id: Option<&str>, title: &str, revision: String| {
        if conversation
            .grant_for(kind, id, &revision, provider)
            .is_none()
        {
            needed.push(Withheld {
                kind,
                id: id.map(str::to_string),
                title: title.to_string(),
                revision,
                provider: provider.to_string(),
            });
        }
    };
    if !note_scan_findings(text).is_empty() {
        need(ItemKind::Message, None, "Your message", sha256_hex(text));
    }
    if let Some(diagram) = selected.filter(|d| turn::is_flagged(d)) {
        let (id, title) = (&diagram.id, &diagram.fields.title);
        need(ItemKind::Diagram, Some(id), title, diagram.revision());
    }
    needed
}

#[cfg(test)]
mod apply_tests;
#[cfg(test)]
pub(crate) mod chat_tests;
#[cfg(test)]
mod live_tests;
