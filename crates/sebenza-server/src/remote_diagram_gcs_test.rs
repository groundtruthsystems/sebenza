//! Two machines sharing remote diagrams (TS-64, AC-03, AC-07).
//!
//! The same check runs against the fake bucket every time, and against real
//! Cloud Storage only by hand. It writes to the bucket it is given, below a
//! folder of its own that it empties afterwards, and uses this machine's
//! Google sign-in:
//!
//! ```text
//! SEBENZA_TEST_GCS_BUCKET=a-private-test-bucket \
//!   cargo test -p sebenza-server two_machines_on_a_real_bucket -- --ignored
//! ```

use std::path::PathBuf;
use std::sync::{Arc, Barrier};
use std::thread;

use common::adapters::fake_object_store::FakeObjectStore;
use common::adapters::remote_object_store::RemoteObjectStore;
use common::adapters::unlock_journal::UnlockJournal;
use common::domain::config::RemoteDiagramsConfig;
use common::domain::remote_diagram::Space;
use common::domain::shared_diagram::DiagramFields;
use common::services::remote_diagram_space::{
    AcquiredLock, Confirmation, Deleted, LockView, RemoteDiagramService, RemoteError,
};
use common::util::id::random_ulid;

use crate::adapters::gcs_store::GcsStore;

const BUCKET: &str = "SEBENZA_TEST_GCS_BUCKET";

struct Machine {
    svc: RemoteDiagramService,
    home: PathBuf,
}

fn machine(store: Arc<dyn RemoteObjectStore>, space: &Space, name: &str) -> Machine {
    let home = std::env::temp_dir().join(format!("sebenza-two-machines-{}", random_ulid()));
    let config = RemoteDiagramsConfig {
        space: space.clone(),
        display_name: name.into(),
    };
    let journal = UnlockJournal::new(home.join("unlock-journal.jsonl"));
    Machine {
        svc: RemoteDiagramService::new(store, config, journal),
        home,
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// Removes every object the check left in its own folder.
struct Emptied(Arc<dyn RemoteObjectStore>, String);

impl Drop for Emptied {
    fn drop(&mut self) {
        for object in self
            .0
            .list(&self.1, 100)
            .into_iter()
            .flat_map(|l| l.objects)
        {
            let _ = self.0.delete(&object.name, object.version);
        }
    }
}

fn space_in(bucket: &str) -> Space {
    Space {
        bucket: bucket.into(),
        prefix: format!("sebenza-test-{}", random_ulid()),
    }
}

fn parcel(title: &str) -> DiagramFields {
    DiagramFields {
        diagram_type: "uml".into(),
        title: title.into(),
        description: "How a parcel moves".into(),
        tags: vec!["delivery".into()],
        body: "flowchart LR\n  a[Parcel] --> b[Van]\n".into(),
    }
}

/// Both machines ask for the lock at once; who got it first in the answer.
fn race(a: &Machine, b: &Machine, id: &str) -> (AcquiredLock, bool) {
    let start = Barrier::new(2);
    let ask = |m: &Machine| {
        start.wait();
        m.svc.lock(id)
    };
    let (first, second) = thread::scope(|s| {
        let (first, second) = (s.spawn(|| ask(a)), s.spawn(|| ask(b)));
        (first.join().unwrap(), second.join().unwrap())
    });
    match (first, second) {
        (Ok(lock), Err(RemoteError::Locked(_))) => (lock, true),
        (Err(RemoteError::Locked(_)), Ok(lock)) => (lock, false),
        other => panic!("exactly one machine must get the lock: {other:?}"),
    }
}

fn check(store_a: Arc<dyn RemoteObjectStore>, store_b: Arc<dyn RemoteObjectStore>, space: Space) {
    let _emptied = Emptied(store_a.clone(), space.folder());
    let a = machine(store_a, &space, "Machine A");
    let b = machine(store_b, &space, "Machine B");

    // AC-03: the second machine reads exactly what the first one stored.
    let made = a.svc.create(&space.tag(), parcel("Parcel"), false).unwrap();
    let id = made.remote.diagram.id.clone();
    assert_eq!(b.svc.list().unwrap().entries.len(), 1);
    assert_eq!(b.svc.get(&id).unwrap(), made.remote);

    // AC-07: a lock for one, and the other cannot save.
    let (lock, a_won) = race(&a, &b, &id);
    let (holder, other) = if a_won { (&a, &b) } else { (&b, &a) };
    let token = lock.token.reveal();
    let revision = made.remote.diagram.revision();
    let no_lock = other
        .svc
        .save(&id, None, &revision, parcel("Not mine"), false);
    assert!(
        matches!(no_lock, Err(RemoteError::LockRequired)),
        "{no_lock:?}"
    );
    let saved = holder
        .svc
        .save(&id, Some(&token), &revision, parcel("First"), false)
        .unwrap();
    let revision = saved.remote.diagram.revision();
    assert_eq!(other.svc.get(&id).unwrap().diagram.fields.title, "First");

    // AC-12: after a force unlock the old token saves nothing.
    other
        .svc
        .force_unlock(&id, &Confirmation::Lock(lock.lock_id.clone()))
        .unwrap();
    let late = holder
        .svc
        .save(&id, Some(&token), &revision, parcel("Late"), false);
    assert!(matches!(late, Err(RemoteError::LockLost)), "{late:?}");
    let now = holder.svc.get(&id).unwrap();
    assert_eq!(now.diagram.fields.title, "First");
    assert_eq!(now.lock.state, LockView::Unlocked);

    let next = other.svc.lock(&id).unwrap().token.reveal();
    let deleted = other.svc.delete(&id, Some(&next), &revision).unwrap();
    assert_eq!(deleted, Deleted::Confirmed);
    let gone = holder
        .svc
        .save(&id, Some(&token), &revision, parcel("Late"), false);
    assert!(matches!(gone, Err(RemoteError::NotFound)), "{gone:?}");
}

#[test]
fn two_machines_on_the_fake_bucket() {
    let store = FakeObjectStore::new();
    check(Arc::new(store.clone()), Arc::new(store), space_in("fake"));
}

#[test]
#[ignore = "writes to a real bucket; name one in SEBENZA_TEST_GCS_BUCKET"]
fn two_machines_on_a_real_bucket() {
    let bucket = std::env::var(BUCKET).unwrap_or_else(|_| panic!("NOT RUN: set {BUCKET}"));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    // A client each, as on two machines.
    let client = || Arc::new(GcsStore::new(runtime.handle().clone(), &bucket));
    check(client(), client(), space_in(&bucket));
}
