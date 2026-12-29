//! Locking, saving, releasing and deleting: each checks the object, then
//! writes against exactly the version it checked.

use super::error::RemoteError;
use super::gate::{OpenBucket, WriteFailure};
use super::{
    Loaded, LockStatus, RemoteDiagram, RemoteDiagramService, RemoteSaved, encoded, now, valid_id,
};
use crate::adapters::remote_object_store::{ObjectInfo, RemoteObjectStore, StoreError};
use crate::domain::diagram_component::FieldError;
use crate::domain::remote_diagram::{self as format, Lock, LockState, LockToken};
use crate::domain::shared_diagram::{DiagramFields, SharedDiagram};
use crate::services::diagram_checks::{CheckError, screened};
use crate::util::id::{random_ulid, secret_hex};

/// A lock just taken. The token is shown to its holder once.
#[derive(Debug)]
pub struct AcquiredLock {
    pub lock_id: String,
    pub token: LockToken,
}

/// How a delete ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deleted {
    /// The bucket confirmed it.
    Confirmed,
    /// The answer was lost and the diagram no longer exists. Someone else
    /// may have deleted it.
    Gone,
}

impl RemoteDiagramService {
    /// Take the lock of diagram `id`, which must be unlocked.
    pub fn lock(&self, id: &str) -> Result<AcquiredLock, RemoteError> {
        todo!()
    }

    /// Give up the lock that `token` holds.
    pub fn release(&self, id: &str, token: Option<&str>) -> Result<(), RemoteError> {
        todo!()
    }

    /// Replace every field of diagram `id` but its type. The lock is kept.
    pub fn save(
        &self,
        id: &str,
        token: Option<&str>,
        expected_revision: &str,
        fields: DiagramFields,
        confirmed: bool,
    ) -> Result<RemoteSaved, RemoteError> {
        todo!()
    }

    /// Delete diagram `id`.
    pub fn delete(
        &self,
        id: &str,
        token: Option<&str>,
        expected_revision: &str,
    ) -> Result<Deleted, RemoteError> {
        todo!()
    }

    /// Check, then write at the version checked. When the bucket refuses the
    /// version, checking again finds the cause. If there is none, only
    /// something unrelated changed, and the write is tried once more.
    fn change<C, T>(
        &self,
        mut check: impl FnMut(&OpenBucket<'_>) -> Result<C, RemoteError>,
        write: impl Fn(&dyn RemoteObjectStore, &C) -> Result<T, StoreError>,
    ) -> Result<T, RemoteError> {
        todo!()
    }

    /// The token as sent. One made for another bucket or prefix holds
    /// nothing here, so it is refused before the bucket is asked.
    fn token(&self, sent: Option<&str>) -> Result<LockToken, RemoteError> {
        todo!()
    }

    /// Diagram `id`, locked by `token` and still at `expected_revision`.
    fn editable(
        &self,
        bucket: &OpenBucket<'_>,
        id: &str,
        token: &LockToken,
        expected_revision: &str,
    ) -> Result<Loaded, RemoteError> {
        todo!()
    }
}

/// A diagram's body and its editor depend on its type.
fn same_type(stored: &DiagramFields, sent: &DiagramFields) -> Result<(), CheckError> {
    todo!()
}

fn lock_of(info: &ObjectInfo) -> Result<LockState, RemoteError> {
    todo!()
}

fn held_by(info: &ObjectInfo, token: &LockToken) -> Result<(), RemoteError> {
    todo!()
}
