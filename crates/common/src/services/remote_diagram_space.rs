//! The remote diagram space (track `remote_diagram_storage_20261228`): shared
//! diagrams in a private bucket that several machines use.
//!
//! An existing diagram is changed only by whoever holds its lock. Every
//! write names the exact version it was based on, so the bucket itself
//! refuses a writer whose lock or content went out of date in between. A
//! write is sent once; when its answer is lost, the object is read again
//! instead.

mod error;
mod gate;
mod listing;
mod locks;
mod unlock;

pub use error::RemoteError;
pub use listing::{MAX_LISTED, RemoteListing, RemoteSummary};
pub use locks::{AcquiredLock, Deleted};
pub use unlock::{Confirmation, ForceUnlocked};

use crate::adapters::diagram_space_store::MAX_DIAGRAMS;
use crate::adapters::remote_object_store::{ObjectInfo, RemoteObjectStore};
use crate::adapters::unlock_journal::UnlockJournal;
use crate::bpmn::{BpmnValidator, Rejection, ScanMode};
use crate::domain::config::RemoteDiagramsConfig;
use crate::domain::note_codec::is_diagram;
use crate::domain::remote_diagram::{self as format, Holder, LockState, Metadata, Space, Version};
use crate::domain::shared_diagram::{DiagramFields, MAX_FILE_BYTES, SharedDiagram, decode, encode};
use crate::services::diagram_checks::{FieldFindings, screened};
use crate::util::host::machine_name;
use crate::util::id::{is_ulid, random_ulid};
use gate::{OpenBucket, PrivateBucket, WriteFailure};
use listing::SummaryCache;
use std::sync::Arc;
use std::time::Duration;

/// A diagram's lock as anyone may see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockView {
    Unlocked,
    Locked(Holder),
    /// Damaged lock data: nobody can say who holds it or since when.
    Malformed,
}

/// A lock and the object version it was seen at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockStatus {
    pub state: LockView,
    pub version: Version,
}

impl LockStatus {
    fn of(metadata: &Metadata, version: Version) -> Self {
        let state = match format::lock_state(metadata) {
            Ok(LockState::Unlocked) => LockView::Unlocked,
            Ok(LockState::Locked(lock)) => LockView::Locked(lock.holder()),
            Ok(LockState::Malformed) | Err(_) => LockView::Malformed,
        };
        Self { state, version }
    }
}

/// A remote diagram with its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDiagram {
    pub diagram: SharedDiagram,
    pub lock: LockStatus,
}

/// A stored remote diagram, and the sensitive text the operator kept in it.
#[derive(Debug)]
pub struct RemoteSaved {
    pub remote: RemoteDiagram,
    pub confirmed: FieldFindings,
}

/// An object as read, with its content.
struct Loaded {
    info: ObjectInfo,
    diagram: SharedDiagram,
}

/// Reads and changes the remote diagrams of one bucket and prefix.
pub struct RemoteDiagramService {
    bucket: PrivateBucket,
    space: Space,
    /// How this machine's locks and force unlocks name who acted.
    actor: String,
    /// Written before and after every force unlock.
    journal: UnlockJournal,
    summaries: SummaryCache,
    list_limit: Duration,
}

impl RemoteDiagramService {
    /// A service over `store`, the bucket that `config` names.
    pub fn new(
        store: Arc<dyn RemoteObjectStore>,
        config: RemoteDiagramsConfig,
        journal: UnlockJournal,
    ) -> Self {
        Self {
            bucket: PrivateBucket::new(store),
            actor: format::holder_label(&config.display_name, &machine_name()),
            space: config.space,
            journal,
            summaries: SummaryCache::default(),
            list_limit: listing::TIME_LIMIT,
        }
    }

    /// The bucket and prefix in use.
    pub fn space(&self) -> &Space {
        &self.space
    }

    /// Whether the bucket can be used right now.
    pub fn check(&self) -> Result<(), RemoteError> {
        self.bucket.open().map(|_| ())
    }

    /// One diagram with its body and its lock. No lock is needed to read.
    pub fn get(&self, id: &str) -> Result<RemoteDiagram, RemoteError> {
        valid_id(id)?;
        let Loaded { info, diagram } = self.load(&self.bucket.open()?, id)?;
        let lock = LockStatus::of(&info.metadata, info.version);
        Ok(RemoteDiagram { diagram, lock })
    }

    /// Save a new, unlocked diagram, or a copy of a local one, in the space
    /// the user was shown. `confirmed` keeps text the scan would refuse.
    pub fn create(
        &self,
        shown_space: &str,
        fields: DiagramFields,
        confirmed: bool,
    ) -> Result<RemoteSaved, RemoteError> {
        if shown_space != self.space.tag() {
            return Err(RemoteError::SpaceChanged);
        }
        let (fields, confirmed) = screened(fields, confirmed)?;
        let now = now();
        let diagram = SharedDiagram {
            id: random_ulid(),
            fields,
            created_at: now.clone(),
            updated_at: now,
        };
        let remote = self.store_new(diagram)?;
        Ok(RemoteSaved { remote, confirmed })
    }

    fn store_new(&self, diagram: SharedDiagram) -> Result<RemoteDiagram, RemoteError> {
        let content = encoded(&diagram)?;
        let name = self.space.object_name(&diagram.id);
        let save_id = random_ulid();
        let metadata = format::for_new(&save_id);
        let bucket = self.bucket.open()?;
        let stored = bucket.list(&self.space.folder(), MAX_DIAGRAMS)?;
        if stored.objects.len() >= MAX_DIAGRAMS {
            return Err(RemoteError::Full);
        }
        match bucket.write(|store| store.create(&name, content.as_bytes(), &metadata)) {
            Ok(version) => Ok(RemoteDiagram {
                diagram,
                lock: LockStatus::of(&metadata, version),
            }),
            Err(WriteFailure::Refused(e)) => Err(e),
            // Only a random id that was already taken gets here.
            Err(WriteFailure::Clash) => Err(RemoteError::Unavailable),
            Err(WriteFailure::Lost) => self.stored_by(&name, &save_id, &diagram),
        }
    }

    /// Diagram `id` as it is now. A save that lands between reading the
    /// object's details and its content is followed once.
    fn load(&self, bucket: &OpenBucket<'_>, id: &str) -> Result<Loaded, RemoteError> {
        for _ in 0..2 {
            let info = bucket.stat(&self.space.object_name(id))?;
            usable(&info).map_err(RemoteError::Unusable)?;
            if let Some(diagram) = content_of(bucket, &info, id)? {
                openable(&diagram).map_err(RemoteError::Unusable)?;
                return Ok(Loaded { info, diagram });
            }
        }
        Err(RemoteError::Unavailable)
    }
}

fn valid_id(id: &str) -> Result<(), RemoteError> {
    match is_ulid(id) {
        true => Ok(()),
        false => Err(RemoteError::InvalidId),
    }
}

/// The object's lock, unless its details alone show it cannot be used.
fn usable(info: &ObjectInfo) -> Result<LockStatus, String> {
    if format::lock_state(&info.metadata).is_err() {
        return Err("was written by a newer version of Sebenza".into());
    }
    if info.size > MAX_FILE_BYTES as u64 {
        return Err("is too large".into());
    }
    if !info.content_encoding.is_empty() {
        return Err("is stored compressed".into());
    }
    Ok(LockStatus::of(&info.metadata, info.version))
}

/// The diagram in the generation `info` names, or none if it was replaced.
fn content_of(
    bucket: &OpenBucket<'_>,
    info: &ObjectInfo,
    id: &str,
) -> Result<Option<SharedDiagram>, RemoteError> {
    let Some(bytes) = bucket.read(info, MAX_FILE_BYTES)? else {
        return Ok(None);
    };
    String::from_utf8(bytes)
        .map_err(|_| "is not UTF-8 text".to_string())
        .and_then(|text| decode(id, &text))
        .map(Some)
        .map_err(RemoteError::Unusable)
}

/// Refuse BPMN that is unsafe to parse. Anyone with access to the bucket
/// could have written it, so it is checked again whenever it is opened.
fn openable(diagram: &SharedDiagram) -> Result<(), String> {
    if !is_diagram(&diagram.fields.diagram_type) {
        return Ok(());
    }
    let checked =
        BpmnValidator::shared().and_then(|v| v.validate(&diagram.fields.body, ScanMode::Report));
    match checked {
        Err(
            e @ (Rejection::TooLarge(_)
            | Rejection::DtdForbidden(_)
            | Rejection::NotXml(_)
            | Rejection::Internal(_)),
        ) => Err(format!("has a body that is refused ({})", e.code())),
        // Merely invalid BPMN is safe to show, as for a local file.
        _ => Ok(()),
    }
}

fn encoded(diagram: &SharedDiagram) -> Result<String, RemoteError> {
    encode(diagram).map_err(|_| RemoteError::Internal)
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
