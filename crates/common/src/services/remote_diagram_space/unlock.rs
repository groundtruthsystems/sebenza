//! Removing a lock its holder left behind.
//!
//! An intent is journalled before the write and its outcome after. When the
//! outcome is missing, because the answer was lost or the daemon stopped, it
//! is worked out later by reading the object. A force unlock is never sent
//! again.

use super::error::RemoteError;
use super::gate::WriteFailure;
use super::locks::lock_of;
use super::{RemoteDiagramService, now, valid_id};
use crate::adapters::remote_object_store::ObjectInfo;
use crate::adapters::unlock_journal::{Intent, Outcome};
use crate::domain::remote_diagram::{self as format, Holder, LockState, Version};
use crate::util::id::random_ulid;

/// The lock the user was shown and agreed to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirmation {
    /// A valid lock, by its id.
    Lock(String),
    /// Damaged lock data, by the version it was seen at.
    Damaged(Version),
}

/// A lock that was removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForceUnlocked {
    pub operation_id: String,
    /// None when the lock data was damaged.
    pub previous: Option<Holder>,
}

impl RemoteDiagramService {
    /// Remove the lock the user confirmed, and no other.
    pub fn force_unlock(
        &self,
        id: &str,
        confirmed: &Confirmation,
    ) -> Result<ForceUnlocked, RemoteError> {
        valid_id(id)?;
        self.reconcile()?;
        let bucket = self.bucket.open()?;
        let info = bucket.stat(&self.space.object_name(id))?;
        let previous = confirmed_lock(&info, confirmed)?;
        let intent = self.intent(id, &info, previous.as_ref());
        self.journal
            .append_intent(&intent)
            .map_err(|e| journal_failed(&e))?;

        let metadata = format::with_force_unlock(&info.metadata, &intent.operation_id);
        let sent =
            bucket.write(|store| store.set_metadata(&info.name, intent.version(), &metadata));
        let (outcome, result) = match sent {
            Ok(_) => (Some(Outcome::Committed), Ok(())),
            Err(WriteFailure::Refused(e)) => (Some(Outcome::Refused), Err(e)),
            Err(WriteFailure::Clash) => (Some(Outcome::Refused), Err(self.clash(&info.name))),
            Err(WriteFailure::Lost) => {
                let outcome = self.outcome_now(&intent);
                (outcome, told(outcome))
            }
        };
        if let Some(outcome) = outcome {
            self.record(&intent, outcome);
        }
        result.map(|()| ForceUnlocked {
            operation_id: intent.operation_id,
            previous,
        })
    }

    /// Work out how unfinished force unlocks ended, by reading only. Those
    /// that cannot be told yet are left for the next time. With none, the
    /// bucket is not contacted.
    pub fn reconcile(&self) -> Result<(), RemoteError> {
        let pending = self
            .journal
            .pending(&self.space)
            .map_err(|e| journal_failed(&e))?;
        for intent in pending {
            if let Some(outcome) = self.outcome_now(&intent) {
                self.record(&intent, outcome);
            }
        }
        Ok(())
    }

    fn intent(&self, id: &str, info: &ObjectInfo, previous: Option<&Holder>) -> Intent {
        Intent {
            operation_id: random_ulid(),
            ts: now(),
            bucket: self.space.bucket.clone(),
            prefix: self.space.prefix.clone(),
            diagram_id: id.to_string(),
            confirmed_lock_id: previous.map(|holder| holder.lock_id.clone()),
            generation: info.version.generation,
            metageneration: info.version.metageneration,
            previous_holder: previous.map_or("unknown".into(), |holder| holder.label.clone()),
            actor: self.actor.clone(),
        }
    }

    /// Why the bucket refused the version: the diagram is gone, or something
    /// changed since the user confirmed.
    fn clash(&self, name: &str) -> RemoteError {
        match self.bucket.open().and_then(|bucket| bucket.stat(name)) {
            Err(RemoteError::NotFound) => RemoteError::NotFound,
            _ => RemoteError::LockChanged,
        }
    }

    /// How `intent` ended, or none while it may still take effect or the
    /// bucket cannot be read.
    fn outcome_now(&self, intent: &Intent) -> Option<Outcome> {
        let name = self.space.object_name(&intent.diagram_id);
        match self.bucket.open().and_then(|bucket| bucket.stat(&name)) {
            Ok(info) => outcome_of(intent, &info),
            Err(RemoteError::NotFound) => Some(Outcome::Unknown),
            Err(_) => None,
        }
    }

    /// A failure here loses nothing: the intent stays unfinished and is
    /// worked out again later.
    fn record(&self, intent: &Intent, outcome: Outcome) {
        if let Err(e) = self.journal.append_outcome(&intent.operation_id, outcome) {
            tracing::warn!(
                operation = %intent.operation_id,
                kind = ?e.kind(),
                "the outcome of a force unlock was not recorded"
            );
        }
    }
}

/// The holder of the confirmed lock (none if it is damaged), as long as that
/// lock is still the one there.
fn confirmed_lock(
    info: &ObjectInfo,
    confirmed: &Confirmation,
) -> Result<Option<Holder>, RemoteError> {
    match (lock_of(info)?, confirmed) {
        (LockState::Locked(lock), Confirmation::Lock(id)) if lock.lock_id == *id => {
            Ok(Some(lock.holder()))
        }
        (LockState::Malformed, Confirmation::Damaged(at)) if info.version == *at => Ok(None),
        _ => Err(RemoteError::LockChanged),
    }
}

/// The first rule that fits the object as it is now.
fn outcome_of(intent: &Intent, info: &ObjectInfo) -> Option<Outcome> {
    let Ok(state) = format::lock_state(&info.metadata) else {
        return Some(Outcome::Unknown);
    };
    let confirmed = intent.confirmed_lock_id.as_deref();
    let ids = format::unlock_ids(&info.metadata);
    if ids.contains(&intent.operation_id) {
        let lock_remains = match confirmed {
            Some(id) => format::stored_lock_id(&info.metadata) == Some(id),
            None => state == LockState::Malformed,
        };
        // The bucket kept what it was told to replace, so it did not do what
        // was asked.
        return Some(match lock_remains {
            true => Outcome::Unknown,
            false => Outcome::Committed,
        });
    }
    if info.version == intent.version() {
        return None;
    }
    let same_lock = matches!(&state, LockState::Locked(l) if Some(l.lock_id.as_str()) == confirmed);
    Some(match same_lock || ids.is_complete() {
        true => Outcome::Refused,
        false => Outcome::Unknown,
    })
}

/// What the user hears once a lost answer has been looked into.
fn told(outcome: Option<Outcome>) -> Result<(), RemoteError> {
    match outcome {
        Some(Outcome::Committed) => Ok(()),
        Some(Outcome::Refused) => Err(RemoteError::LockChanged),
        Some(Outcome::Unknown) | None => Err(RemoteError::OutcomeUnknown),
    }
}

fn journal_failed(e: &std::io::Error) -> RemoteError {
    tracing::error!(kind = ?e.kind(), "the force-unlock journal cannot be used");
    RemoteError::AuditUnavailable
}
