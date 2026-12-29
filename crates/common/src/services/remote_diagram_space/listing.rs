//! Listing the remote space. Lock state always comes from the bucket's own
//! listing; only summaries of content are kept, by object and generation.

use super::error::RemoteError;
use super::gate::OpenBucket;
use super::{LockStatus, RemoteDiagramService, content_of, usable};
use crate::adapters::diagram_space_store::DiagramSummary;
use crate::adapters::json_dir_store::Unreadable;
use crate::adapters::remote_object_store::ObjectInfo;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Most objects one listing looks at.
pub const MAX_LISTED: usize = 2000;
const READS_AT_ONCE: usize = 8;
/// How long one listing may take. What it read is kept, so the next one
/// starts further along.
pub(super) const TIME_LIMIT: Duration = Duration::from_secs(60);

/// A remote diagram without its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSummary {
    pub summary: DiagramSummary,
    pub lock: LockStatus,
}

/// Everything in the remote space, each part sorted by id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteListing {
    pub entries: Vec<RemoteSummary>,
    /// Objects that cannot be used. A misnamed one has an empty id.
    pub unreadable: Vec<Unreadable>,
    /// There are more than [`MAX_LISTED`] objects.
    pub truncated: bool,
}

/// What one generation's content turned out to be: its summary, or why it
/// cannot be used.
type Seen = Result<DiagramSummary, String>;

/// Summaries by object name and generation. It never holds a lock state or a
/// failed read.
#[derive(Default)]
pub(super) struct SummaryCache(Mutex<HashMap<(String, i64), Seen>>);

impl SummaryCache {
    fn seen(&self) -> MutexGuard<'_, HashMap<(String, i64), Seen>> {
        todo!()
    }

    fn get(&self, info: &ObjectInfo) -> Option<Seen> {
        todo!()
    }

    fn put(&self, info: &ObjectInfo, seen: Seen) {
        todo!()
    }

    /// Forget everything that is not in `listed`, which bounds the cache.
    fn keep_only(&self, listed: &[ObjectInfo]) {
        todo!()
    }
}

fn key(info: &ObjectInfo) -> (String, i64) {
    todo!()
}

impl RemoteDiagramService {
    #[cfg(test)]
    pub(crate) fn set_list_limit(&mut self, limit: Duration) {
        todo!()
    }

    /// Every remote diagram without its body, and every object that cannot
    /// be used.
    pub fn list(&self) -> Result<RemoteListing, RemoteError> {
        todo!()
    }

    fn add(
        &self,
        bucket: &OpenBucket<'_>,
        info: &ObjectInfo,
        listing: &mut RemoteListing,
    ) -> Result<(), RemoteError> {
        todo!()
    }

    /// Read the content of every usable object whose generation is new,
    /// several at once, stopping at the first failure or at `deadline`.
    fn read_unseen(
        &self,
        bucket: &OpenBucket<'_>,
        objects: &[ObjectInfo],
        deadline: Instant,
    ) -> Result<(), RemoteError> {
        todo!()
    }

    fn see(&self, bucket: &OpenBucket<'_>, info: &ObjectInfo, id: &str) -> Result<(), RemoteError> {
        todo!()
    }
}
