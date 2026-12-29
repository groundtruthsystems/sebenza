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

/// What became of the token's lock after a write whose answer was lost.
enum After {
    ObjectGone,
    SameLock,
    /// Cleared, or replaced by another lock.
    OtherLock,
    /// The lock data is damaged or newer than this binary.
    Unclear,
}

impl RemoteDiagramService {
    /// Take the lock of diagram `id`, which must be unlocked.
    pub fn lock(&self, id: &str) -> Result<AcquiredLock, RemoteError> {
        valid_id(id)?;
        let secret = secret_hex(32).map_err(|_| RemoteError::Internal)?;
        let token = LockToken::new(&self.space, secret);
        let lock = Lock {
            lock_id: random_ulid(),
            token_sha256: token.hash(),
            holder: self.actor.clone(),
            started_at: now(),
        };
        self.change(
            |bucket| {
                let info = bucket.stat(&self.space.object_name(id))?;
                match lock_of(&info)? {
                    LockState::Unlocked => Ok(info),
                    LockState::Locked(held) => Err(RemoteError::Locked(held.holder())),
                    LockState::Malformed => Err(RemoteError::LockMalformed),
                }
            },
            |store, info| {
                let metadata = format::with_lock(&info.metadata, &lock);
                store.set_metadata(&info.name, info.version, &metadata)
            },
            |info| {
                let now = self.after_lost_answer(&info.name)?;
                match now.map(|info| (held_by(&info, &token), info.version)) {
                    Some((Ok(()), version)) => Ok(version),
                    _ => Err(RemoteError::OutcomeUnknown),
                }
            },
        )?;
        Ok(AcquiredLock {
            lock_id: lock.lock_id,
            token,
        })
    }

    /// Give up the lock that `token` holds.
    pub fn release(&self, id: &str, token: Option<&str>) -> Result<(), RemoteError> {
        valid_id(id)?;
        let token = self.token(token)?;
        self.change(
            |bucket| {
                let info = bucket.stat(&self.space.object_name(id))?;
                held_by(&info, &token)?;
                Ok(info)
            },
            |store, info| {
                let metadata = format::without_lock(&info.metadata);
                store
                    .set_metadata(&info.name, info.version, &metadata)
                    .map(|_| ())
            },
            |info| match self.lock_after_lost_answer(info, &token)? {
                After::ObjectGone | After::OtherLock => Ok(()),
                After::SameLock | After::Unclear => Err(RemoteError::OutcomeUnknown),
            },
        )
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
        valid_id(id)?;
        let token = self.token(token)?;
        let save_id = random_ulid();
        let mut checked = None;
        let check = |bucket: &OpenBucket<'_>| {
            let Loaded { info, diagram } = self.editable(bucket, id, &token, expected_revision)?;
            same_type(&diagram.fields, &fields)?;
            // After the lock and the revision, so a save that lost either
            // says so whatever its body. Once is enough.
            let (fields, _) = match &checked {
                Some(checked) => checked,
                None => checked.insert(screened(fields.clone(), confirmed)?),
            };
            let diagram = SharedDiagram {
                fields: fields.clone(),
                updated_at: now(),
                ..diagram
            };
            let content = encoded(&diagram)?;
            let metadata = format::with_save(&info.metadata, &save_id);
            Ok((info, diagram, content, metadata))
        };
        let remote = self.change(
            check,
            |store, (info, diagram, content, metadata)| {
                let version =
                    store.replace(&info.name, info.version, content.as_bytes(), metadata)?;
                Ok(RemoteDiagram {
                    diagram: diagram.clone(),
                    lock: LockStatus::of(metadata, version),
                })
            },
            |(info, diagram, _, _)| self.stored_by(&info.name, &save_id, diagram),
        )?;
        let confirmed = checked.map(|(_, findings)| findings).unwrap_or_default();
        Ok(RemoteSaved { remote, confirmed })
    }

    /// Delete diagram `id`.
    pub fn delete(
        &self,
        id: &str,
        token: Option<&str>,
        expected_revision: &str,
    ) -> Result<Deleted, RemoteError> {
        valid_id(id)?;
        let token = self.token(token)?;
        self.change(
            |bucket| self.editable(bucket, id, &token, expected_revision),
            |store, Loaded { info, .. }| {
                store.delete(&info.name, info.version)?;
                Ok(Deleted::Confirmed)
            },
            |Loaded { info, .. }| match self.lock_after_lost_answer(info, &token)? {
                After::ObjectGone => Ok(Deleted::Gone),
                // It is still there and this token can no longer delete it.
                After::OtherLock => Err(RemoteError::LockLost),
                After::SameLock | After::Unclear => Err(RemoteError::OutcomeUnknown),
            },
        )
    }

    /// Check, then write at the version checked. When the bucket refuses the
    /// version, checking again finds the cause. If there is none, only
    /// something unrelated changed, and the write is tried once more. When
    /// the answer is lost, `lost` looks for proof; nothing is sent again.
    fn change<C, T>(
        &self,
        mut check: impl FnMut(&OpenBucket<'_>) -> Result<C, RemoteError>,
        write: impl Fn(&dyn RemoteObjectStore, &C) -> Result<T, StoreError>,
        lost: impl Fn(&C) -> Result<T, RemoteError>,
    ) -> Result<T, RemoteError> {
        for _ in 0..2 {
            let bucket = self.bucket.open()?;
            let current = check(&bucket)?;
            match bucket.write(|store| write(store, &current)) {
                Ok(done) => return Ok(done),
                Err(WriteFailure::Clash) => {}
                Err(WriteFailure::Refused(e)) => return Err(e),
                Err(WriteFailure::Lost) => return lost(&current),
            }
        }
        check(&self.bucket.open()?)?;
        Err(RemoteError::Unavailable)
    }

    /// The object after a write whose answer was lost, or none if it is gone.
    /// When it cannot be read, nothing is known.
    fn after_lost_answer(&self, name: &str) -> Result<Option<ObjectInfo>, RemoteError> {
        match self.bucket.open().and_then(|bucket| bucket.stat(name)) {
            Ok(info) => Ok(Some(info)),
            Err(RemoteError::NotFound) => Ok(None),
            Err(_) => Err(RemoteError::OutcomeUnknown),
        }
    }

    /// `diagram` as stored, if the object still carries this request's
    /// `save_id`. Anything else proves neither success nor failure.
    pub(super) fn stored_by(
        &self,
        name: &str,
        save_id: &str,
        diagram: &SharedDiagram,
    ) -> Result<RemoteDiagram, RemoteError> {
        match self.after_lost_answer(name)? {
            Some(info) if format::save_id(&info.metadata) == Some(save_id) => Ok(RemoteDiagram {
                diagram: diagram.clone(),
                lock: LockStatus::of(&info.metadata, info.version),
            }),
            _ => Err(RemoteError::OutcomeUnknown),
        }
    }

    fn lock_after_lost_answer(
        &self,
        info: &ObjectInfo,
        token: &LockToken,
    ) -> Result<After, RemoteError> {
        let Some(now) = self.after_lost_answer(&info.name)? else {
            return Ok(After::ObjectGone);
        };
        Ok(match held_by(&now, token) {
            Ok(()) => After::SameLock,
            Err(RemoteError::LockLost) => After::OtherLock,
            Err(_) => After::Unclear,
        })
    }

    /// The token as sent. One made for another bucket or prefix holds
    /// nothing here, so it is refused before the bucket is asked.
    fn token(&self, sent: Option<&str>) -> Result<LockToken, RemoteError> {
        let sent = sent.ok_or(RemoteError::LockRequired)?;
        match sent.parse::<LockToken>() {
            Ok(token) if token.is_for(&self.space) => Ok(token),
            _ => Err(RemoteError::LockLost),
        }
    }

    /// Diagram `id`, locked by `token` and still at `expected_revision`.
    fn editable(
        &self,
        bucket: &OpenBucket<'_>,
        id: &str,
        token: &LockToken,
        expected_revision: &str,
    ) -> Result<Loaded, RemoteError> {
        let current = self.load(bucket, id)?;
        held_by(&current.info, token)?;
        match current.diagram.revision() == expected_revision {
            true => Ok(current),
            false => Err(RemoteError::StaleRevision(Box::new(current.diagram))),
        }
    }
}

/// A diagram's body and its editor depend on its type.
fn same_type(stored: &DiagramFields, sent: &DiagramFields) -> Result<(), CheckError> {
    match stored.diagram_type == sent.diagram_type {
        true => Ok(()),
        false => Err(CheckError::Invalid(FieldError {
            field: "type",
            message: "cannot change once the diagram is saved",
        })),
    }
}

pub(super) fn lock_of(info: &ObjectInfo) -> Result<LockState, RemoteError> {
    format::lock_state(&info.metadata)
        .map_err(|_| RemoteError::Unusable("was written by a newer version of Sebenza".into()))
}

fn held_by(info: &ObjectInfo, token: &LockToken) -> Result<(), RemoteError> {
    match lock_of(info)? {
        LockState::Locked(lock) if lock.token_sha256 == token.hash() => Ok(()),
        LockState::Malformed => Err(RemoteError::LockMalformed),
        _ => Err(RemoteError::LockLost),
    }
}
