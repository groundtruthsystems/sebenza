//! Why a remote call was refused.

use crate::adapters::diagram_space_store::MAX_DIAGRAMS;
use crate::domain::remote_diagram::Holder;
use crate::domain::shared_diagram::SharedDiagram;
use crate::services::diagram_checks::CheckError;

/// Why a remote call was refused. No message quotes a diagram, a token or
/// anything the storage provider said.
#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    #[error("not a diagram id")]
    InvalidId,
    /// The object is absent, and nothing else: clients save as new on this.
    #[error("no such remote diagram")]
    NotFound,
    /// The object exists but can be neither shown nor changed.
    #[error("the remote diagram cannot be used: it {0}")]
    Unusable(String),
    #[error(transparent)]
    Check(#[from] CheckError),
    /// The diagram, given here as it is now, changed since it was read.
    #[error("the diagram changed since you read it")]
    StaleRevision(Box<SharedDiagram>),
    #[error("the remote space holds its most diagrams, {MAX_DIAGRAMS}")]
    Full,
    #[error("the diagram is locked by {}, since {}", .0.label, .0.started_at)]
    Locked(Holder),
    #[error("lock the diagram before changing it")]
    LockRequired,
    #[error("you no longer hold this diagram's lock")]
    LockLost,
    #[error("the lock changed since you saw it; look at it again before removing it")]
    LockChanged,
    #[error("the diagram's lock data is damaged; force unlock it first")]
    LockMalformed,
    #[error("the remote bucket or prefix changed; check where the diagram will go and try again")]
    SpaceChanged,
    #[error(
        "the bucket does not block public access; its administrator must set public access \
         prevention to enforced"
    )]
    NotPrivate,
    #[error(
        "the bucket's public access prevention cannot be read; check the bucket's name, and ask \
         its administrator for the storage.buckets.get permission"
    )]
    PrivacyUnverified,
    #[error("your Google Cloud account may not do this in the bucket")]
    AccessDenied,
    #[error(
        "this machine cannot sign in to Google Cloud; check its connection, or run: \
         gcloud auth application-default login"
    )]
    SignedOut,
    #[error("the remote space cannot be reached now; try again")]
    Unavailable,
    #[error("the force-unlock journal cannot be written, so the lock was left alone")]
    AuditUnavailable,
    /// A write was sent and nothing proves whether it took effect.
    #[error("it is not known whether the change was saved; reload the diagram to see")]
    OutcomeUnknown,
    #[error("this machine could not prepare the change")]
    Internal,
}
