//! An in-memory bucket that enforces what the lock design relies on: every
//! write checks generation and metageneration in one step. Clones share one
//! bucket, so two services over it stand for two machines.
//!
//! Tests script it: [`FakeObjectStore::fail`] loses or refuses a call, and
//! [`FakeObjectStore::before`] runs a closure just before a call takes
//! effect, which is how a test lets a second user act in the middle of the
//! first one's operation.

use crate::adapters::remote_object_store::{
    ObjectInfo, ObjectList, Privacy, RemoteObjectStore, StoreError,
};
use crate::domain::remote_diagram::{Metadata, Version};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// A call to the bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Privacy,
    List,
    Stat,
    Read,
    Create,
    Replace,
    SetMetadata,
    Delete,
}

impl Op {
    pub fn is_write(self) -> bool {
        todo!()
    }
}

/// What goes wrong with a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Nothing happens and the caller gets this error.
    Error(StoreError),
    /// The write takes effect, but the caller never hears so.
    LostAfterApplying,
    /// The caller hears nothing, and the write takes effect only when
    /// [`FakeObjectStore::deliver_late_writes`] is called, if its version
    /// still matches then.
    AppliedLate,
}

#[derive(Clone)]
struct Stored {
    info: ObjectInfo,
    bytes: Vec<u8>,
}

type Hook = Box<dyn FnOnce() + Send>;
type LateWrite = Box<dyn FnOnce(&mut Bucket) + Send>;

struct Bucket {
    objects: BTreeMap<String, Stored>,
    privacy: Result<Privacy, StoreError>,
    next_generation: i64,
    calls: Vec<Op>,
    /// Each with how many matching calls to let through first.
    hooks: Vec<(Op, usize, Hook)>,
    faults: Vec<(Op, usize, Fault)>,
    late: Vec<LateWrite>,
    keeps_omitted_metadata: bool,
    read_delay: Duration,
}

/// The in-memory bucket.
#[derive(Clone)]
pub struct FakeObjectStore {
    bucket: Arc<Mutex<Bucket>>,
    reading: Arc<AtomicUsize>,
    most_reading: Arc<AtomicUsize>,
}

impl Default for FakeObjectStore {
    fn default() -> Self {
        todo!()
    }
}

impl FakeObjectStore {
    /// An empty bucket that enforces public access prevention.
    pub fn new() -> Self {
        todo!()
    }

    fn bucket(&self) -> MutexGuard<'_, Bucket> {
        todo!()
    }

    /// Set what every later privacy check finds.
    pub fn set_privacy(&self, privacy: Result<Privacy, StoreError>) {
        todo!()
    }

    /// Let `skip` calls of `op` through, then break the next one.
    pub fn fail(&self, op: Op, skip: usize, fault: Fault) {
        todo!()
    }

    /// Let `skip` calls of `op` through, then run `act` just before the next
    /// one takes effect. `act` may use the bucket.
    pub fn before(&self, op: Op, skip: usize, act: impl FnOnce() + Send + 'static) {
        todo!()
    }

    /// Deliver every write that was held back.
    pub fn deliver_late_writes(&self) {
        todo!()
    }

    /// Break metadata updates the way a merging server would: keys left out
    /// of the new map stay, and the caller sees that the map differs.
    pub fn keep_omitted_metadata(&self) {
        todo!()
    }

    /// Make each content read take this long.
    pub fn delay_reads(&self, delay: Duration) {
        todo!()
    }

    /// Every call so far, in order.
    pub fn calls(&self) -> Vec<Op> {
        todo!()
    }

    /// How many calls of `op` there were.
    pub fn count(&self, op: Op) -> usize {
        todo!()
    }

    /// How many calls that change an object there were.
    pub fn writes(&self) -> usize {
        todo!()
    }

    /// The most content reads that ran at the same time.
    pub fn most_reads_at_once(&self) -> usize {
        todo!()
    }

    /// Write an object directly, as someone outside Sebenza would.
    pub fn put_directly(&self, name: &str, bytes: &[u8], metadata: Metadata) -> Version {
        todo!()
    }

    /// Change an object's details directly. A metadata change counts as one.
    pub fn edit_directly(&self, name: &str, change: impl FnOnce(&mut ObjectInfo)) {
        todo!()
    }

    /// Delete an object directly.
    pub fn remove_directly(&self, name: &str) {
        todo!()
    }

    /// An object as stored now.
    pub fn object(&self, name: &str) -> Option<(ObjectInfo, Vec<u8>)> {
        todo!()
    }

    /// The names of all objects.
    pub fn names(&self) -> Vec<String> {
        todo!()
    }

    /// Count the call, run its hook and return its fault.
    fn enter(&self, op: Op) -> Option<Fault> {
        todo!()
    }

    fn read_call<T>(
        &self,
        op: Op,
        call: impl FnOnce(&mut Bucket) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        todo!()
    }

    fn write_call<T: Send + 'static>(
        &self,
        op: Op,
        call: impl FnOnce(&mut Bucket) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        todo!()
    }
}

/// Take the first entry scripted for `op` that has no calls left to skip,
/// counting this call for the others.
fn due<T>(scripted: &mut Vec<(Op, usize, T)>, op: Op) -> Option<T> {
    todo!()
}

impl Bucket {
    fn store(&mut self, name: &str, bytes: &[u8], metadata: Metadata) -> Version {
        todo!()
    }

    fn at(&mut self, name: &str, version: Version) -> Result<&mut Stored, StoreError> {
        todo!()
    }
}

impl RemoteObjectStore for FakeObjectStore {
    fn privacy(&self) -> Result<Privacy, StoreError> {
        todo!()
    }

    fn list(&self, prefix: &str, max: usize) -> Result<ObjectList, StoreError> {
        todo!()
    }

    fn stat(&self, name: &str) -> Result<ObjectInfo, StoreError> {
        todo!()
    }

    fn read(&self, name: &str, generation: i64, max_bytes: usize) -> Result<Vec<u8>, StoreError> {
        todo!()
    }

    fn create(&self, name: &str, bytes: &[u8], metadata: &Metadata) -> Result<Version, StoreError> {
        todo!()
    }

    fn replace(
        &self,
        name: &str,
        version: Version,
        bytes: &[u8],
        metadata: &Metadata,
    ) -> Result<Version, StoreError> {
        todo!()
    }

    fn set_metadata(
        &self,
        name: &str,
        version: Version,
        metadata: &Metadata,
    ) -> Result<Version, StoreError> {
        todo!()
    }

    fn delete(&self, name: &str, version: Version) -> Result<(), StoreError> {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "diagrams/a.json";

    fn meta(value: &str) -> Metadata {
        Metadata::from([("k".to_string(), value.to_string())])
    }

    fn with_object() -> (FakeObjectStore, Version) {
        let store = FakeObjectStore::new();
        let version = store.create(NAME, b"one", &meta("1")).unwrap();
        (store, version)
    }

    #[test]
    fn every_write_is_refused_at_a_stale_version() {
        let (store, first) = with_object();
        let second = store.set_metadata(NAME, first, &meta("2")).unwrap();
        assert_eq!(second.generation, first.generation);
        assert_eq!(second.metageneration, first.metageneration + 1);
        let stale = Err(StoreError::PreconditionFailed);
        assert_eq!(store.create(NAME, b"x", &meta("x")), stale);
        assert_eq!(store.replace(NAME, first, b"x", &meta("x")), stale);
        assert_eq!(store.set_metadata(NAME, first, &meta("x")), stale);
        assert_eq!(
            store.delete(NAME, first),
            Err(StoreError::PreconditionFailed)
        );
        let (info, bytes) = store.object(NAME).unwrap();
        assert_eq!((info.metadata, bytes), (meta("2"), b"one".to_vec()));
    }

    #[test]
    fn new_content_gets_a_new_generation_even_after_a_delete() {
        let (store, first) = with_object();
        let touched = store.set_metadata(NAME, first, &meta("2")).unwrap();
        let replaced = store.replace(NAME, touched, b"two", &meta("3")).unwrap();
        assert!(replaced.generation > first.generation);
        assert_eq!(replaced.metageneration, 1);
        assert_eq!(
            store.read(NAME, first.generation, 100),
            Err(StoreError::NotFound)
        );
        store.delete(NAME, replaced).unwrap();
        let again = store.create(NAME, b"three", &meta("4")).unwrap();
        assert!(again.generation > replaced.generation);
    }

    #[test]
    fn a_missing_object_is_reported_as_the_bucket_does() {
        let (store, version) = with_object();
        store.remove_directly(NAME);
        assert_eq!(store.stat(NAME), Err(StoreError::NotFound));
        assert_eq!(
            store.replace(NAME, version, b"x", &meta("x")),
            Err(StoreError::PreconditionFailed)
        );
        assert_eq!(
            store.set_metadata(NAME, version, &meta("x")),
            Err(StoreError::NotFound)
        );
        assert_eq!(store.delete(NAME, version), Err(StoreError::NotFound));
    }

    #[test]
    fn each_fault_does_what_its_name_says() {
        let (store, version) = with_object();
        store.fail(Op::SetMetadata, 0, Fault::Error(StoreError::ResponseLost));
        store.fail(Op::SetMetadata, 1, Fault::LostAfterApplying);
        store.fail(Op::SetMetadata, 2, Fault::AppliedLate);
        let lost = Err(StoreError::ResponseLost);
        let stored = || store.object(NAME).unwrap().0;
        assert_eq!(store.set_metadata(NAME, version, &meta("a")), lost);
        assert_eq!(stored().metadata, meta("1"), "never applied");
        assert_eq!(store.set_metadata(NAME, version, &meta("b")), lost);
        assert_eq!(stored().metadata, meta("b"), "applied, response lost");
        let version = stored().version;
        assert_eq!(store.set_metadata(NAME, version, &meta("c")), lost);
        assert_eq!(stored().metadata, meta("b"), "not yet applied");
        store.deliver_late_writes();
        assert_eq!(stored().metadata, meta("c"), "applied late");
        assert_eq!(store.writes(), 4);
    }

    #[test]
    fn a_late_write_still_checks_its_version() {
        let (store, version) = with_object();
        store.fail(Op::SetMetadata, 0, Fault::AppliedLate);
        let _ = store.set_metadata(NAME, version, &meta("late"));
        store.set_metadata(NAME, version, &meta("won")).unwrap();
        store.deliver_late_writes();
        assert_eq!(store.object(NAME).unwrap().0.metadata, meta("won"));
    }

    #[test]
    fn a_hook_acts_between_a_read_and_the_write_after_it() {
        let (store, version) = with_object();
        let other = store.clone();
        store.before(Op::Replace, 0, move || {
            other.set_metadata(NAME, version, &meta("other")).unwrap();
        });
        assert_eq!(
            store.replace(NAME, version, b"x", &meta("x")),
            Err(StoreError::PreconditionFailed)
        );
        assert_eq!(store.calls().last(), Some(&Op::SetMetadata));
    }

    #[test]
    fn a_merging_server_is_noticed_by_the_caller() {
        let (store, version) = with_object();
        store.keep_omitted_metadata();
        assert_eq!(
            store.set_metadata(NAME, version, &Metadata::new()),
            Err(StoreError::ResponseLost)
        );
        assert_eq!(store.object(NAME).unwrap().0.metadata, meta("1"));
    }

    #[test]
    fn listing_stops_at_the_limit_and_reading_at_the_byte_limit() {
        let (store, version) = with_object();
        store.create("diagrams/b.json", b"x", &meta("1")).unwrap();
        store.create("other/c.json", b"x", &meta("1")).unwrap();
        let listed = store.list("diagrams/", 1).unwrap();
        assert_eq!((listed.objects.len(), listed.truncated), (1, true));
        let listed = store.list("diagrams/", 2).unwrap();
        assert_eq!((listed.objects.len(), listed.truncated), (2, false));
        assert_eq!(
            store.read(NAME, version.generation, 2),
            Err(StoreError::TooLarge)
        );
        store.set_privacy(Ok(Privacy::NotEnforced));
        assert_eq!(store.privacy(), Ok(Privacy::NotEnforced));
    }
}
