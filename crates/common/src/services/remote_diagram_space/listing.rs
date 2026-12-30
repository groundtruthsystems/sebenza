//! Listing the remote space. Lock state always comes from the bucket's own
//! listing; only summaries of content are kept, by object and generation.

use super::error::RemoteError;
use super::gate::OpenBucket;
use super::{Loaded, LockStatus, RemoteDiagramService, content_of, usable};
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
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, info: &ObjectInfo) -> Option<Seen> {
        self.seen().get(&key(info)).cloned()
    }

    fn put(&self, info: &ObjectInfo, seen: Seen) {
        self.seen().insert(key(info), seen);
    }

    /// Forget everything that is not in `listed`, which bounds the cache.
    fn keep_only(&self, listed: &[ObjectInfo]) {
        let listed: HashSet<_> = listed.iter().map(key).collect();
        self.seen().retain(|known, _| listed.contains(known));
    }
}

fn key(info: &ObjectInfo) -> (String, i64) {
    (info.name.clone(), info.version.generation)
}

impl RemoteDiagramService {
    #[cfg(test)]
    pub(crate) fn set_list_limit(&mut self, limit: Duration) {
        self.list_limit = limit;
    }

    /// Every remote diagram without its body, and every object that cannot
    /// be used.
    pub fn list(&self) -> Result<RemoteListing, RemoteError> {
        let deadline = Instant::now() + self.list_limit;
        let bucket = self.bucket.open()?;
        let found = bucket.list(&self.space.folder(), MAX_LISTED)?;
        self.summaries.keep_only(&found.objects);
        self.read_unseen(&bucket, &found.objects, deadline)?;

        let mut listing = RemoteListing {
            entries: Vec::new(),
            unreadable: Vec::new(),
            truncated: found.truncated,
        };
        for info in &found.objects {
            let Some(id) = self.space.id_of(&info.name) else {
                listing.unreadable.push(Unreadable {
                    id: String::new(),
                    reason: "has a name that is not a diagram id".into(),
                });
                continue;
            };
            match self.describe(&bucket, info, &id) {
                Ok(entry) => listing.entries.push(entry),
                Err(RemoteError::Unusable(reason)) => {
                    listing.unreadable.push(Unreadable { id, reason });
                }
                // Deleted since it was listed.
                Err(RemoteError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(listing)
    }

    /// The summary of a listed object. One that was replaced since it was
    /// listed is described as it is now.
    fn describe(
        &self,
        bucket: &OpenBucket<'_>,
        info: &ObjectInfo,
        id: &str,
    ) -> Result<RemoteSummary, RemoteError> {
        let lock = usable(info).map_err(RemoteError::Unusable)?;
        if let Some(seen) = self.summaries.get(info) {
            let summary = seen.map_err(RemoteError::Unusable)?;
            return Ok(RemoteSummary { summary, lock });
        }
        let Loaded { info, diagram } = self.load(bucket, id)?;
        Ok(RemoteSummary {
            summary: diagram.into(),
            lock: LockStatus::of(&info.metadata, info.version),
        })
    }

    /// Read the content of every usable object whose generation is new,
    /// several at once, stopping at the first failure or at `deadline`.
    fn read_unseen(
        &self,
        bucket: &OpenBucket<'_>,
        objects: &[ObjectInfo],
        deadline: Instant,
    ) -> Result<(), RemoteError> {
        let unseen: Vec<(&ObjectInfo, String)> = objects
            .iter()
            .filter(|info| usable(info).is_ok() && self.summaries.get(info).is_none())
            .filter_map(|info| Some((info, self.space.id_of(&info.name)?)))
            .collect();
        let next = AtomicUsize::new(0);
        let failure = Mutex::new(None);
        let work = || {
            while let Some((info, id)) = unseen.get(next.fetch_add(1, Ordering::SeqCst)) {
                let read = match Instant::now() < deadline {
                    true => self.see(bucket, info, id),
                    false => Err(RemoteError::Unavailable),
                };
                if let Err(e) = read {
                    next.store(unseen.len(), Ordering::SeqCst);
                    *failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(e);
                }
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..READS_AT_ONCE.min(unseen.len()) {
                scope.spawn(work);
            }
        });
        let failure = failure.into_inner().unwrap_or_else(PoisonError::into_inner);
        failure.map_or(Ok(()), Err)
    }

    fn see(&self, bucket: &OpenBucket<'_>, info: &ObjectInfo, id: &str) -> Result<(), RemoteError> {
        let seen = match content_of(bucket, info, id) {
            Ok(None) => return Ok(()),
            Ok(Some(diagram)) => Ok(diagram.into()),
            Err(RemoteError::Unusable(reason)) => Err(reason),
            Err(e) => return Err(e),
        };
        self.summaries.put(info, seen);
        Ok(())
    }
}
