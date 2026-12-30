//! The only way to the bucket: nothing is read or written until the bucket
//! was just seen to refuse all public access.

use super::error::RemoteError;
use crate::adapters::remote_object_store::{
    ObjectInfo, ObjectList, Privacy, RemoteObjectStore, StoreError,
};
use std::sync::Arc;

/// The bucket, closed until [`PrivateBucket::open`] has checked it.
pub(super) struct PrivateBucket {
    store: Arc<dyn RemoteObjectStore>,
}

/// The bucket for one operation. Reads may follow each other; every write
/// checks privacy again.
pub(super) struct OpenBucket<'a> {
    store: &'a dyn RemoteObjectStore,
}

/// Why a write did not succeed.
#[derive(Debug)]
pub(super) enum WriteFailure {
    /// It certainly did not take effect.
    Refused(RemoteError),
    /// The object was not at the version named, or is gone.
    Clash,
    /// It was sent and may or may not have taken effect.
    Lost,
}

impl PrivateBucket {
    pub(super) fn new(store: Arc<dyn RemoteObjectStore>) -> Self {
        Self { store }
    }

    /// Start an operation. The result is never kept for another one.
    pub(super) fn open(&self) -> Result<OpenBucket<'_>, RemoteError> {
        let store = self.store.as_ref();
        confirm_private(store)?;
        Ok(OpenBucket { store })
    }
}

impl OpenBucket<'_> {
    pub(super) fn list(&self, prefix: &str, max: usize) -> Result<ObjectList, RemoteError> {
        self.store.list(prefix, max).map_err(read_error)
    }

    /// Only this call may report that an object is absent.
    pub(super) fn stat(&self, name: &str) -> Result<ObjectInfo, RemoteError> {
        self.store.stat(name).map_err(|e| match e {
            StoreError::NotFound => RemoteError::NotFound,
            other => read_error(other),
        })
    }

    /// The content of one generation, or none if it was just replaced.
    pub(super) fn read(
        &self,
        info: &ObjectInfo,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, RemoteError> {
        match self
            .store
            .read(&info.name, info.version.generation, max_bytes)
        {
            Ok(bytes) => Ok(Some(bytes)),
            Err(StoreError::NotFound) => Ok(None),
            Err(StoreError::TooLarge) => Err(RemoteError::Unusable("is too large".into())),
            Err(other) => Err(read_error(other)),
        }
    }

    /// Send one write, once.
    pub(super) fn write<T>(
        &self,
        send: impl FnOnce(&dyn RemoteObjectStore) -> Result<T, StoreError>,
    ) -> Result<T, WriteFailure> {
        confirm_private(self.store).map_err(WriteFailure::Refused)?;
        send(self.store).map_err(|e| match e {
            StoreError::PreconditionFailed | StoreError::NotFound => WriteFailure::Clash,
            StoreError::ResponseLost => WriteFailure::Lost,
            other => WriteFailure::Refused(read_error(other)),
        })
    }
}

fn confirm_private(store: &dyn RemoteObjectStore) -> Result<(), RemoteError> {
    match store.privacy() {
        Ok(Privacy::Enforced) => Ok(()),
        Ok(Privacy::NotEnforced) => Err(RemoteError::NotPrivate),
        Err(StoreError::Denied | StoreError::NotFound) => Err(RemoteError::PrivacyUnverified),
        Err(other) => Err(read_error(other)),
    }
}

fn read_error(e: StoreError) -> RemoteError {
    match e {
        StoreError::Denied => RemoteError::AccessDenied,
        StoreError::SignedOut => RemoteError::SignedOut,
        _ => RemoteError::Unavailable,
    }
}
