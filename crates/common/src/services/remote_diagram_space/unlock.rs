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
        todo!()
    }

    /// Work out how unfinished force unlocks ended, by reading only. Those
    /// that cannot be told yet are left for the next time. With none, the
    /// bucket is not contacted.
    pub fn reconcile(&self) -> Result<(), RemoteError> {
        todo!()
    }

    fn intent(&self, id: &str, info: &ObjectInfo, previous: Option<&Holder>) -> Intent {
        todo!()
    }

    /// Why the bucket refused the version: the diagram is gone, or something
    /// changed since the user confirmed.
    fn clash(&self, name: &str) -> RemoteError {
        todo!()
    }

    /// How `intent` ended, or none while it may still take effect or the
    /// bucket cannot be read.
    fn outcome_now(&self, intent: &Intent) -> Option<Outcome> {
        todo!()
    }

    /// A failure here loses nothing: the intent stays unfinished and is
    /// worked out again later.
    fn record(&self, intent: &Intent, outcome: Outcome) {
        todo!()
    }
}

/// The holder of the confirmed lock (none if it is damaged), as long as that
/// lock is still the one there.
fn confirmed_lock(
    info: &ObjectInfo,
    confirmed: &Confirmation,
) -> Result<Option<Holder>, RemoteError> {
    todo!()
}

/// The first rule that fits the object as it is now.
fn outcome_of(intent: &Intent, info: &ObjectInfo) -> Option<Outcome> {
    todo!()
}

/// What the user hears once a lost answer has been looked into.
fn told(outcome: Option<Outcome>) -> Result<(), RemoteError> {
    todo!()
}

fn journal_failed(e: &std::io::Error) -> RemoteError {
    todo!()
}
