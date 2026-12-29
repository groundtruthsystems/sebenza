//! Running an accepted turn: copy, launch, read the reply, check what it
//! proposes and store the outcome.

use super::audit::ChatAudit;
use super::reply::{self, Asked, Reply, Request};
use super::store::{Author, ChatStoreError, Message, Proposal, ProposalState, stamp};
use super::turn::{self, Copied, Copier, Picks, PrepareError};
use super::{Accepted, ChatError, DiagramChatService};
use crate::services::agent_stream::{DraftMessage, RunOutcome};
use crate::services::role_runner::{
    HELPER_AGENT, HelperLaunch, MayGo, Role, RoleJob, RoleJobError, RunObserver, RunStart,
};
use common::diagram_change::{Checked, check_change, check_new};
use common::domain::note_codec::MAX_TITLE_CHARS;
use common::domain::solution::{AgentProfile, sha256_hex};
use common::services::content_scan::note_scan_findings;
use common::util::id::random_ulid;
use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Why a turn gave no answer. The messages are fixed: details could hold
/// pieces of a reply or a diagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TurnFailure {
    #[error("The turn was interrupted before the helper answered. Send the message again.")]
    Interrupted,
    #[error("The helper did not answer in time. Try again, or ask for less at once.")]
    Timeout,
    #[error("The helper stopped with an error. Check that claude works where Sebenza runs.")]
    AgentFailed,
    #[error("The helper's answer was not in the expected form, so nothing from it was kept.")]
    InvalidOutput,
    #[error(
        "The selected diagram changed and now holds text that looks sensitive. Send the message \
         again to review it."
    )]
    SelectedWithheld,
    #[error("The provider changed, so the message was not sent to the new one. Send it again.")]
    ProviderChanged,
    #[error(
        "Something you had allowed to be sent changed, so the helper was stopped. Send the message \
         again."
    )]
    PermissionEnded,
    #[error("The diagrams could not be copied for the helper.")]
    CopyFailed,
    #[error("The conversation could not be saved.")]
    Storage,
}

impl TurnFailure {
    pub fn code(self) -> &'static str {
        match self {
            TurnFailure::Interrupted => "interrupted",
            TurnFailure::Timeout => "timeout",
            TurnFailure::AgentFailed => "agent_failed",
            TurnFailure::InvalidOutput => "invalid_output",
            TurnFailure::SelectedWithheld => "needs_grant",
            TurnFailure::ProviderChanged => "provider_changed",
            TurnFailure::PermissionEnded => "permission_ended",
            TurnFailure::CopyFailed => "copy_failed",
            TurnFailure::Storage => "storage_failed",
        }
    }
}

impl From<RoleJobError> for TurnFailure {
    fn from(e: RoleJobError) -> Self {
        match e {
            RoleJobError::Timeout(..) => TurnFailure::Timeout,
            RoleJobError::InvalidOutput(_) => TurnFailure::InvalidOutput,
            _ => TurnFailure::AgentFailed,
        }
    }
}

impl From<PrepareError> for TurnFailure {
    fn from(e: PrepareError) -> Self {
        match e {
            PrepareError::SelectedWithheld => TurnFailure::SelectedWithheld,
            PrepareError::Io(_) | PrepareError::Unreadable => TurnFailure::CopyFailed,
        }
    }
}

impl From<ChatStoreError> for TurnFailure {
    fn from(_: ChatStoreError) -> Self {
        TurnFailure::Storage
    }
}

/// What is ready to be sent.
pub(super) struct Prepared {
    copied: Copied,
    pub(super) prompt: String,
}

/// Clears the "waiting" flag once the job holds a slot.
struct Started(Arc<AtomicBool>);

impl RunObserver for Started {
    fn started(&self, _: &RunStart) {
        self.0.store(false, Ordering::SeqCst);
    }

    fn finished(&self, _: &str, _: &RunOutcome, _: &[DraftMessage]) {}
}

/// A proposal with the body to keep for it, if it passed its checks.
type Judged = (Proposal, Option<String>);

impl DiagramChatService {
    /// Run the turn to its end. Whatever happens, the folder is deleted, the
    /// outcome is stored and another message can be sent.
    pub(super) async fn run_turn(self: Arc<Self>, accepted: Accepted) {
        let started = Instant::now();
        let accepted = Arc::new(accepted);
        let outcome = self.answer(&accepted).await;
        self.waiting.store(false, Ordering::SeqCst);
        let code = outcome.as_ref().map_or_else(|e| e.code(), |_| "ok");
        let (this, turn) = (self.clone(), accepted.clone());
        let stored = tokio::task::spawn_blocking(move || this.finish(&turn, outcome)).await;
        let is_stored = matches!(stored, Ok(Ok(())));
        tracing::info!(
            message = %accepted.message.id,
            agent = HELPER_AGENT,
            version = %accepted.ready.version,
            seconds = started.elapsed().as_secs(),
            outcome = code,
            stored = is_stored,
            "diagram chat turn"
        );
        self.audit.record(&ChatAudit {
            item: accepted.message.selected_id.clone().unwrap_or_default(),
            provider: accepted.ready.provider.clone(),
            outcome: if is_stored {
                code
            } else {
                TurnFailure::Storage.code()
            },
            ..ChatAudit::new("diagram_chat.turn", accepted.caller, &accepted.message.id)
        });
    }

    async fn answer(
        self: &Arc<Self>,
        accepted: &Arc<Accepted>,
    ) -> Result<(Reply, Copied), TurnFailure> {
        let (this, turn) = (self.clone(), accepted.clone());
        let prepared = tokio::task::spawn_blocking(move || this.prepare(&turn))
            .await
            .map_err(|_| TurnFailure::CopyFailed)??;
        let known = self.roles.known_secrets();
        let job = RoleJob {
            item_id: "diagram-helper".into(),
            role: Role::DiagramHelper,
            profile: AgentProfile::new(HELPER_AGENT, accepted.model.as_deref()),
            prompt: prepared.prompt,
            acknowledged_unverified: false,
            cwd: Some(accepted.directory.clone()),
            code: Vec::new(),
            budget: None,
        };
        let stopped = Arc::new(Mutex::new(None));
        let (this, why) = (self.clone(), stopped.clone());
        let (provider, used) = (
            accepted.ready.provider.clone(),
            prepared.copied.grants_used.clone(),
        );
        let may_go: MayGo = Arc::new(move || {
            let checked = this.may_go(&provider, &used);
            *why.lock().unwrap_or_else(|e| e.into_inner()) = checked.err();
            checked.is_ok()
        });
        let launch = HelperLaunch {
            binary: accepted.ready.binary.clone(),
            env: accepted.ready.env.clone(),
            timeout: accepted.timeout,
            may_go: Some(may_go),
        };
        self.waiting.store(true, Ordering::SeqCst);
        let observer = Arc::new(Started(self.waiting.clone()));
        let read = |text: &str| reply::parse(text, &known);
        let reply = self.roles.run_helper(job, launch, Some(observer), read);
        let reply = reply.await;
        if let Some(why) = *stopped.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err(why);
        }
        Ok((reply?, prepared.copied))
    }

    /// Copy what may be sent, write the prompt, and record on the message
    /// where it goes and under which grants, before it goes. The conversation
    /// stays locked throughout, so no grant ends unnoticed in between.
    pub(super) fn prepare(&self, accepted: &Accepted) -> Result<Prepared, TurnFailure> {
        let provider = &accepted.ready.provider;
        let message = &accepted.message;
        self.open(|chat| {
            let picks = Picks::of(message);
            let copier = Copier::new(&chat.conversation, provider, picks, &accepted.directory);
            let copied = copier.copy(&self.diagrams, &self.library);
            // An item may have changed since the message was accepted. That is
            // kept even when it stops the turn.
            let is_same = self.settle_grants(&mut chat.conversation, provider);
            chat.save(self.now())?;
            let mut copied = copied?;
            if !is_same {
                return Err(TurnFailure::ProviderChanged);
            }

            let c = &mut chat.conversation;
            let revision = sha256_hex(&message.text);
            match c.grant_for(super::ItemKind::Message, None, &revision, provider) {
                Some(own) => {
                    copied.grants_used.insert(own.id.clone());
                }
                // Only another provider ends the grant for a message.
                None if !note_scan_findings(&message.text).is_empty() => {
                    return Err(TurnFailure::ProviderChanged);
                }
                None => {}
            }
            let mut earlier = c.clone();
            earlier.messages.retain(|m| m.id != message.id);
            let history = turn::history(&earlier, provider);
            copied.grants_used.extend(history.grants);

            c.withheld = copied.withheld.clone();
            // An earlier message that is only sent now belongs to this turn too.
            let is_sent =
                |m: &&mut Message| m.id == message.id || history.first_sent.contains(&m.id);
            for m in c.messages.iter_mut().filter(is_sent) {
                m.provider = provider.clone();
                m.grants_used = copied.grants_used.iter().cloned().collect();
            }
            chat.save(self.now())?;
            Ok(Prepared {
                prompt: turn::prompt(message, &history.lines, &copied.split),
                copied,
            })
        })
    }

    /// Whether what was prepared may still go: it may have waited for a slot,
    /// or be about to go again after an unusable answer.
    fn may_go(&self, provider: &str, used: &BTreeSet<String>) -> Result<(), TurnFailure> {
        self.open(|chat| {
            let is_same = self.settle_grants(&mut chat.conversation, provider);
            chat.save(self.now())?;
            let grants = &chat.conversation.grants;
            let is_live = |id: &String| grants.iter().any(|g| g.id == *id && g.is_live());
            match (is_same, used.iter().all(is_live)) {
                (false, _) => Err(TurnFailure::ProviderChanged),
                (true, false) => Err(TurnFailure::PermissionEnded),
                (true, true) => Ok(()),
            }
        })
    }

    /// Store the answer or the failure, and end the turn.
    fn finish(
        &self,
        accepted: &Accepted,
        outcome: Result<(Reply, Copied), TurnFailure>,
    ) -> Result<(), ChatError> {
        turn::remove_directory(&self.temp_root, &accepted.directory);
        let (message, judged) = match outcome {
            Ok((reply, copied)) => {
                let message = Message {
                    provider: accepted.ready.provider.clone(),
                    grants_used: copied.grants_used.iter().cloned().collect(),
                    ..self.new_message(Author::Helper, reply.message)
                };
                let judged = self.judge(&message.id, reply.requests, &copied, &accepted.message);
                (message, judged)
            }
            Err(e) => (self.new_message(Author::Error, e.to_string()), Vec::new()),
        };
        self.open(|chat| {
            for (proposal, body) in judged {
                if let Some(body) = body {
                    chat.put_body(&proposal.id, &body)?;
                }
                if proposal.state == ProposalState::Stale {
                    chat.conversation.end_read(&proposal, self.now());
                }
                chat.conversation.proposals.push(proposal);
            }
            chat.conversation.messages.push(message);
            chat.conversation.turn = None;
            Ok(chat.save(self.now())?)
        })
    }

    /// Check every proposal on its own, so a bad one leaves the others usable.
    fn judge(
        &self,
        message_id: &str,
        requests: Vec<Request>,
        copied: &Copied,
        asked_by: &Message,
    ) -> Vec<Judged> {
        let known = self.roles.known_secrets();
        let mut changed = HashSet::new();
        requests
            .into_iter()
            .map(|request| {
                let blank = Proposal {
                    id: random_ulid(),
                    message_id: message_id.to_string(),
                    diagram_id: None,
                    is_new: false,
                    title: String::new(),
                    diagram_type: String::new(),
                    read_revision: None,
                    body_hash: String::new(),
                    state: ProposalState::Refused,
                    reason: None,
                    created_at: stamp(self.now()),
                    is_unrequested: false,
                    needs_layout: false,
                    sensitive: Vec::new(),
                    components: Vec::new(),
                    apply: None,
                };
                if request.holds_token(&known) {
                    let reason = Some("It held one of Sebenza's own tokens.".into());
                    return (Proposal { reason, ..blank }, None);
                }
                match &request.asked {
                    Asked::New(_) => self.judge_new(blank, &request, copied),
                    Asked::Change { diagram_id, .. } => {
                        let is_first = changed.insert(diagram_id.clone());
                        self.judge_change(blank, &request, copied, asked_by, is_first)
                    }
                }
            })
            .collect()
    }

    fn judge_new(&self, blank: Proposal, request: &Request, copied: &Copied) -> Judged {
        let Asked::New(new) = &request.asked else {
            return (blank, None);
        };
        let diagram_type = match new.diagram_type.as_str() {
            "bpmn" => "diagram",
            other => other,
        };
        let title = new.title.trim();
        let proposal = Proposal {
            is_new: true,
            title: title.chars().take(MAX_TITLE_CHARS).collect(),
            diagram_type: diagram_type.chars().take(10).collect(),
            ..blank
        };
        let uses = &request.components;
        let checked = check_new(diagram_type, title, &new.body, uses, &copied.library);
        let mut judged = settled(proposal, checked, &self.roles.known_secrets());
        if judged.1.is_some() {
            judged.0.diagram_id = Some(random_ulid());
            for finding in note_scan_findings(title) {
                add_kind(&mut judged.0.sensitive, finding.kind);
            }
        }
        judged
    }

    fn judge_change(
        &self,
        blank: Proposal,
        request: &Request,
        copied: &Copied,
        asked_by: &Message,
        is_first: bool,
    ) -> Judged {
        let refused = |proposal: Proposal, state, reason: &str| {
            let reason = Some(reason.to_string());
            (
                Proposal {
                    state,
                    reason,
                    ..proposal
                },
                None,
            )
        };
        let Asked::Change { diagram_id, edits } = &request.asked else {
            return (blank, None);
        };
        let Some(read) = copied.diagrams.get(diagram_id) else {
            let reason = "It names a diagram that was not sent to the helper.";
            return refused(blank, ProposalState::Refused, reason);
        };
        let blank = Proposal {
            diagram_id: Some(diagram_id.clone()),
            read_revision: Some(read.clone()),
            is_unrequested: !Picks::of(asked_by).is_target(diagram_id),
            ..blank
        };
        let changed = "The diagram changed while the helper was answering.";
        let Ok(current) = self.diagrams.get(diagram_id) else {
            return refused(blank, ProposalState::Stale, changed);
        };
        let f = &current.fields;
        let proposal = Proposal {
            title: f.title.clone(),
            diagram_type: f.diagram_type.clone(),
            ..blank
        };
        if current.revision() != *read {
            return refused(proposal, ProposalState::Stale, changed);
        }
        if !is_first {
            let reason = "It is a second change to the same diagram.";
            return refused(proposal, ProposalState::Refused, reason);
        }
        let (split, uses) = (&copied.split, &request.components);
        let checked = check_change(
            &f.diagram_type,
            &f.body,
            edits,
            split,
            uses,
            &copied.library,
        );
        settled(proposal, checked, &self.roles.known_secrets())
    }
}

/// `proposal` as pending with its body, or refused with the reason, which can
/// quote the body and so is made as safe as the helper's message.
fn settled(proposal: Proposal, checked: Result<Checked, String>, known: &[String]) -> Judged {
    match checked {
        Err(reason) => {
            let reason = match reply::is_safe(&reason, known) {
                true => format!("It cannot be used: {reason}."),
                false => "It cannot be used, for a reason that quotes sensitive text.".into(),
            };
            let reason = Some(reason);
            (Proposal { reason, ..proposal }, None)
        }
        Ok(checked) => {
            let mut sensitive = Vec::new();
            for finding in &checked.findings {
                add_kind(&mut sensitive, finding.kind);
            }
            let proposal = Proposal {
                state: ProposalState::Pending,
                body_hash: sha256_hex(&checked.body),
                needs_layout: checked.needs_layout,
                components: checked.components,
                sensitive,
                ..proposal
            };
            (proposal, Some(checked.body))
        }
    }
}

pub(super) fn add_kind(kinds: &mut Vec<String>, kind: &str) {
    if !kinds.iter().any(|k| k == kind) {
        kinds.push(kind.to_string());
    }
}
