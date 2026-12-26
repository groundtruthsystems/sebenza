//! One line per chat action. It holds ids, kinds and codes, never text.

use common::domain::solution::CredentialClass;

/// What was done, or refused, and by whom.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatAudit {
    /// A fixed literal, such as `diagram_chat.apply`.
    pub action: &'static str,
    /// The credential class that asked.
    pub caller: String,
    /// The message, proposal or grant.
    pub id: String,
    /// The diagram or component it is about.
    pub item: String,
    pub provider: String,
    /// `ok`, or the code of the refusal or failure.
    pub outcome: &'static str,
    /// The saved diagram's revision.
    pub revision: String,
    /// How many parts needed the operator's approval.
    pub approvals: usize,
    pub confirmed_unrequested: bool,
    /// Kinds of sensitive-looking text the operator confirmed.
    pub confirmed: String,
}

impl ChatAudit {
    pub fn new(action: &'static str, caller: CredentialClass, id: &str) -> Self {
        ChatAudit {
            action,
            caller: caller.as_str().into(),
            id: id.into(),
            outcome: "ok",
            ..ChatAudit::default()
        }
    }
}

/// Where the lines go.
pub trait ChatAuditSink: Send + Sync {
    fn record(&self, line: &ChatAudit);
}

/// The daemon's log, in the same `audit=` form as the inbox's lines.
pub struct TracingChatAudit;

impl ChatAuditSink for TracingChatAudit {
    fn record(&self, l: &ChatAudit) {
        tracing::info!(
            audit = l.action,
            caller = %l.caller,
            id = %l.id,
            item = %l.item,
            provider = %l.provider,
            outcome = l.outcome,
            revision = %l.revision,
            approvals = l.approvals,
            confirmed_unrequested = l.confirmed_unrequested,
            confirmed = %l.confirmed,
            "diagram chat audit"
        );
    }
}
