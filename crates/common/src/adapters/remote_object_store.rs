//! The port to the bucket that holds the remote diagrams (track
//! `remote_diagram_storage_20261228`). It is synchronous, so the rules above
//! it need no async runtime; the Google Cloud Storage adapter lives in the
//! server and `fake_object_store` stands in for it in tests.
//!
//! Every write takes the [`Version`] it was based on and is sent once.

use crate::domain::remote_diagram::{Metadata, Version};

/// Whether the bucket refuses all public access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Privacy {
    /// The bucket's own public access prevention is `enforced`.
    Enforced,
    /// Any other value, including one inherited from the organisation.
    NotEnforced,
}

/// An object without its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectInfo {
    pub name: String,
    pub version: Version,
    /// Stored size in bytes, as the bucket reports it.
    pub size: u64,
    /// Empty unless the object is stored compressed or otherwise encoded.
    pub content_encoding: String,
    pub metadata: Metadata,
}

/// The objects under a prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectList {
    pub objects: Vec<ObjectInfo>,
    /// There were more than the caller asked for.
    pub truncated: bool,
}

/// Why a call to the bucket failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("no such object")]
    NotFound,
    /// The object is not at the version the write named, or is gone.
    #[error("the object changed")]
    PreconditionFailed,
    /// The content is longer than the caller allowed.
    #[error("the object is too large")]
    TooLarge,
    #[error("access denied")]
    Denied,
    /// This machine has no working sign-in, so nothing was done.
    #[error("not signed in")]
    SignedOut,
    /// The bucket could not be reached. For a write, it was certainly not sent.
    #[error("the bucket cannot be reached")]
    Unavailable,
    /// A write was sent and may or may not have taken effect.
    #[error("the outcome of the write is unknown")]
    ResponseLost,
}

/// One bucket. No method retries.
pub trait RemoteObjectStore: Send + Sync {
    /// Read the bucket's public access prevention now.
    fn privacy(&self) -> Result<Privacy, StoreError>;

    /// The objects whose names start with `prefix`, at most `max` of them.
    fn list(&self, prefix: &str, max: usize) -> Result<ObjectList, StoreError>;

    fn stat(&self, name: &str) -> Result<ObjectInfo, StoreError>;

    /// The content of one generation, refused once it passes `max_bytes`.
    fn read(&self, name: &str, generation: i64, max_bytes: usize) -> Result<Vec<u8>, StoreError>;

    /// Write an object that must not exist yet.
    fn create(&self, name: &str, bytes: &[u8], metadata: &Metadata) -> Result<Version, StoreError>;

    /// Replace the content and all metadata of the object at `version`.
    fn replace(
        &self,
        name: &str,
        version: Version,
        bytes: &[u8],
        metadata: &Metadata,
    ) -> Result<Version, StoreError>;

    /// Replace all metadata of the object at `version`.
    fn set_metadata(
        &self,
        name: &str,
        version: Version,
        metadata: &Metadata,
    ) -> Result<Version, StoreError>;

    /// Delete the object at `version`.
    fn delete(&self, name: &str, version: Version) -> Result<(), StoreError>;
}
