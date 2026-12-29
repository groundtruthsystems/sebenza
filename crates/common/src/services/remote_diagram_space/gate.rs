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
        todo!()
    }

    /// Start an operation. The result is never kept for another one.
    pub(super) fn open(&self) -> Result<OpenBucket<'_>, RemoteError> {
        todo!()
    }
}

impl OpenBucket<'_> {
    pub(super) fn list(&self, prefix: &str, max: usize) -> Result<ObjectList, RemoteError> {
        todo!()
    }

    /// Only this call may report that an object is absent.
    pub(super) fn stat(&self, name: &str) -> Result<ObjectInfo, RemoteError> {
        todo!()
    }

    /// The content of one generation, or none if it was just replaced.
    pub(super) fn read(
        &self,
        info: &ObjectInfo,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, RemoteError> {
        todo!()
    }

    /// Send one write, once.
    pub(super) fn write<T>(
        &self,
        send: impl FnOnce(&dyn RemoteObjectStore) -> Result<T, StoreError>,
    ) -> Result<T, WriteFailure> {
        todo!()
    }
}

fn confirm_private(store: &dyn RemoteObjectStore) -> Result<(), RemoteError> {
    todo!()
}

fn read_error(e: StoreError) -> RemoteError {
    todo!()
}
