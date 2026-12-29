//! The remote diagram space over the in-memory bucket (track
//! `remote_diagram_storage_20261228`): privacy, reading, listing and
//! creating. Two services over one bucket stand for two machines.

#[path = "remote_diagram_space/locks_tests.rs"]
mod locks;
#[path = "remote_diagram_space/lost_tests.rs"]
mod lost;
#[path = "remote_diagram_space/unlock_tests.rs"]
mod unlock;

use crate::adapters::fake_object_store::{FakeObjectStore, Fault, Op};
use crate::adapters::remote_object_store::{Privacy, StoreError};
use crate::adapters::unlock_journal::UnlockJournal;
use crate::domain::config::RemoteDiagramsConfig;
use crate::domain::remote_diagram::{self as format, Metadata, Space, Version};
use crate::domain::shared_diagram::{DiagramFields, MAX_FILE_BYTES, SharedDiagram, encode};
use crate::services::diagram_checks::CheckError;
use crate::services::remote_diagram_space::*;
use crate::util::id::random_ulid;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const UML: &str = "flowchart LR\n  a[Parcel] --> b[Van]\n";
const BPMN: &str = include_str!("../../tests/fixtures/bpmn/minimal.bpmn");
const SECRET: &str = "sk-TEST-0000000000000000000000";

fn space() -> Space {
    Space {
        bucket: "synthetic-bucket".into(),
        prefix: "team".into(),
    }
}

/// A machine: its own service and journal over the shared bucket.
struct Machine {
    svc: RemoteDiagramService,
    journal: PathBuf,
}

fn machine(store: &FakeObjectStore, name: &str) -> Machine {
    let journal = std::env::temp_dir()
        .join(format!("sebenza-remote-space-{}", random_ulid()))
        .join("remote-diagrams/unlock-journal.jsonl");
    Machine {
        svc: service(store, name, &journal),
        journal,
    }
}

fn service(store: &FakeObjectStore, name: &str, journal: &std::path::Path) -> RemoteDiagramService {
    let config = RemoteDiagramsConfig {
        space: space(),
        display_name: name.into(),
    };
    let journal = UnlockJournal::new(journal.to_path_buf());
    RemoteDiagramService::new(Arc::new(store.clone()), config, journal)
}

impl Drop for Machine {
    fn drop(&mut self) {
        let base = self.journal.ancestors().nth(2);
        let _ = base.map(std::fs::remove_dir_all);
    }
}

impl Machine {
    fn create(&self, fields: DiagramFields) -> Result<RemoteDiagram, RemoteError> {
        let saved = self.svc.create(&space().tag(), fields, false);
        saved.map(|s| s.remote)
    }

    /// Every diagram's lock, by id.
    fn listed_lock(&self, id: &str) -> LockView {
        let listing = self.svc.list().unwrap();
        let entry = listing.entries.into_iter().find(|e| e.summary.id == id);
        entry.unwrap().lock.state
    }
}

/// Two machines, and a UML diagram the first one created.
fn two_machines() -> (FakeObjectStore, Machine, Machine, RemoteDiagram) {
    let store = FakeObjectStore::new();
    let (a, b) = (machine(&store, "Ada"), machine(&store, "Grace"));
    let created = a.create(uml("Parcel")).unwrap();
    (store, a, b, created)
}

fn uml(title: &str) -> DiagramFields {
    DiagramFields {
        diagram_type: "uml".into(),
        title: title.into(),
        description: "How a parcel moves".into(),
        tags: vec!["delivery".into()],
        body: UML.into(),
    }
}

fn bpmn(title: &str, body: &str) -> DiagramFields {
    DiagramFields {
        diagram_type: "diagram".into(),
        body: body.into(),
        ..uml(title)
    }
}

fn name_of(id: &str) -> String {
    space().object_name(id)
}

fn version(store: &FakeObjectStore, id: &str) -> Version {
    store.object(&name_of(id)).unwrap().0.version
}

/// Write a diagram as another tool with access to the bucket could.
fn put_diagram(store: &FakeObjectStore, fields: DiagramFields) -> String {
    let id = random_ulid();
    let text = encode(&SharedDiagram {
        id: id.clone(),
        fields,
        created_at: "2026-12-28T10:00:00Z".into(),
        updated_at: "2026-12-28T10:00:00Z".into(),
    });
    let metadata = format::for_new(&random_ulid());
    store.put_directly(&name_of(&id), text.unwrap().as_bytes(), metadata);
    id
}

/// Every operation on diagram `id`, by name.
fn every_operation(m: &Machine, id: &str, token: &str) -> Vec<(&'static str, Option<RemoteError>)> {
    let svc = &m.svc;
    let token = Some(token);
    vec![
        ("check", svc.check().err()),
        ("list", svc.list().err()),
        ("get", svc.get(id).err()),
        ("create", m.create(uml("New")).err()),
        ("lock", svc.lock(id).err()),
        ("save", svc.save(id, token, "r", uml("x"), false).err()),
        ("delete", svc.delete(id, token, "r").err()),
        ("release", svc.release(id, token).err()),
    ]
}

#[test]
fn ts05_nothing_is_read_or_written_unless_the_bucket_is_private() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    let token = a.svc.lock(id).unwrap().token.reveal();
    let refusals: [(Result<Privacy, StoreError>, &str); 5] = [
        (Ok(Privacy::NotEnforced), "set public access prevention"),
        (Err(StoreError::Denied), "storage.buckets.get"),
        (Err(StoreError::NotFound), "check the bucket's name"),
        (Err(StoreError::Unavailable), "try again"),
        (Err(StoreError::SignedOut), "gcloud auth"),
    ];
    for (privacy, fix) in refusals {
        store.set_privacy(privacy);
        let before = store.calls().len();
        for (operation, refusal) in every_operation(&a, id, &token) {
            let refusal = refusal.expect(operation);
            assert!(refusal.to_string().contains(fix), "{operation}: {refusal}");
        }
        let calls = &store.calls()[before..];
        assert!(calls.iter().all(|op| *op == Op::Privacy), "{calls:?}");
    }
}

#[test]
fn ts06_an_earlier_successful_check_is_never_reused() {
    let (store, a, _, d) = two_machines();
    a.svc.list().unwrap();
    a.svc.get(&d.diagram.id).unwrap();
    store.set_privacy(Ok(Privacy::NotEnforced));
    assert!(matches!(a.svc.list(), Err(RemoteError::NotPrivate)));
    let refused = a.svc.get(&d.diagram.id);
    assert!(matches!(refused, Err(RemoteError::NotPrivate)));
    assert!(matches!(a.create(uml("x")), Err(RemoteError::NotPrivate)));
}

#[test]
fn ts07_privacy_lost_before_a_create_is_sent_stops_it() {
    let (store, a, _, _) = two_machines();
    let (other, writes) = (store.clone(), store.writes());
    store.before(Op::Privacy, 1, move || {
        other.set_privacy(Ok(Privacy::NotEnforced));
    });
    assert!(matches!(a.create(uml("x")), Err(RemoteError::NotPrivate)));
    assert_eq!((store.writes(), store.names().len()), (writes, 1));
}

#[test]
fn ts08_another_machine_sees_exactly_what_was_saved() {
    let store = FakeObjectStore::new();
    let (a, b) = (machine(&store, "Ada"), machine(&store, "Grace"));
    for fields in [uml("Parcel"), bpmn("Return", BPMN)] {
        let created = a.create(fields.clone()).unwrap();
        let opened = b.svc.get(&created.diagram.id).unwrap();
        assert_eq!(opened, created);
        assert_eq!(opened.diagram.fields, fields.cleaned());
        let listing = b.svc.list().unwrap();
        let summaries: Vec<_> = listing.entries.into_iter().map(|e| e.summary).collect();
        assert!(summaries.contains(&created.diagram.into()));
    }
}

#[test]
fn ts10_unusable_objects_are_listed_with_a_reason_beside_the_others() {
    let (store, a, _, good) = two_machines();
    let newer = put_diagram(&store, uml("Newer"));
    store.edit_directly(&name_of(&newer), |o| {
        o.metadata.insert("sebenza-format".into(), "2".into());
    });
    let zipped = put_diagram(&store, uml("Zipped"));
    store.edit_directly(&name_of(&zipped), |o| o.content_encoding = "gzip".into());
    let put = |bytes: &[u8]| {
        let id = random_ulid();
        store.put_directly(&name_of(&id), bytes, Metadata::new());
        id
    };
    let large = put(&vec![b'x'; MAX_FILE_BYTES + 1]);
    let garbled = put(b"{}");
    let binary = put(&[0xff, 0xfe]);
    let misnamed = format!("{}{SECRET}.json", space().folder());
    store.put_directly(&misnamed, b"{}", Metadata::new());

    for _ in 0..2 {
        let listing = a.svc.list().unwrap();
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].summary.id, good.diagram.id);
        let reason = |id: &str| {
            let found = listing.unreadable.iter().find(|u| u.id == id);
            found
                .unwrap_or_else(|| panic!("{id} is not listed"))
                .reason
                .clone()
        };
        assert!(reason(&newer).contains("newer version"));
        assert!(reason(&zipped).contains("compressed"));
        assert!(reason(&large).contains("too large"));
        assert!(reason(&garbled).contains("schemaVersion"));
        assert!(reason(&binary).contains("UTF-8"));
        assert!(reason("").contains("name"));
        assert!(!format!("{listing:?}").contains(SECRET));
    }
    for id in [&newer, &zipped, &large, &garbled, &binary] {
        assert!(matches!(a.svc.get(id), Err(RemoteError::Unusable(_))));
    }
}

#[test]
fn an_object_that_grew_past_its_reported_size_is_refused() {
    let (store, a, _, _) = two_machines();
    let id = random_ulid();
    let bytes = vec![b'x'; MAX_FILE_BYTES + 1];
    store.put_directly(&name_of(&id), &bytes, Metadata::new());
    store.edit_directly(&name_of(&id), |o| o.size = 10);
    assert!(matches!(a.svc.get(&id), Err(RemoteError::Unusable(_))));
}

#[test]
fn ts11_bpmn_that_is_unsafe_to_parse_is_not_opened() {
    let store = FakeObjectStore::new();
    let a = machine(&store, "Ada");
    let doctype = BPMN.replacen("?>", "?>\n<!DOCTYPE x [<!ENTITY e \"boom\">]>", 1);
    assert_ne!(doctype, BPMN);
    for body in [doctype.as_str(), "not xml"] {
        let id = put_diagram(&store, bpmn("Unsafe", body));
        assert!(matches!(a.svc.get(&id), Err(RemoteError::Unusable(_))));
    }
    let odd = put_diagram(&store, bpmn("Odd", "<a/>"));
    assert_eq!(a.svc.get(&odd).unwrap().diagram.fields.body, "<a/>");
}

#[test]
fn ts12_a_listing_is_bounded_and_reads_only_what_is_new() {
    let store = FakeObjectStore::new();
    let a = machine(&store, "Ada");
    for _ in 0..MAX_LISTED + 1 {
        put_diagram(&store, uml("Parcel"));
    }
    store.delay_reads(Duration::from_millis(1));
    let listing = a.svc.list().unwrap();
    assert_eq!(
        (listing.entries.len(), listing.truncated),
        (MAX_LISTED, true)
    );
    assert_eq!(store.count(Op::Read), MAX_LISTED);
    let most = store.most_reads_at_once();
    assert!((2..=8).contains(&most), "{most} at once");
    assert_eq!(a.svc.list().unwrap(), listing);
    assert_eq!(store.count(Op::Read), MAX_LISTED, "nothing is read twice");
}

#[test]
fn a_listing_stops_when_its_time_is_up_and_keeps_what_it_read() {
    let store = FakeObjectStore::new();
    let mut a = machine(&store, "Ada");
    for _ in 0..40 {
        put_diagram(&store, uml("Parcel"));
    }
    store.delay_reads(Duration::from_millis(20));
    a.svc.set_list_limit(Duration::from_millis(50));
    assert!(matches!(a.svc.list(), Err(RemoteError::Unavailable)));
    let read = store.count(Op::Read);
    assert!((1..40).contains(&read), "{read}");
    a.svc.set_list_limit(Duration::from_secs(60));
    assert_eq!(a.svc.list().unwrap().entries.len(), 40);
    assert_eq!(store.count(Op::Read), 40);
}

#[test]
fn a_failed_read_fails_the_listing_and_is_not_remembered() {
    let (store, a, _, _) = two_machines();
    store.fail(Op::Read, 0, Fault::Error(StoreError::Denied));
    assert!(matches!(a.svc.list(), Err(RemoteError::AccessDenied)));
    assert_eq!(a.svc.list().unwrap().entries.len(), 1);
}

#[test]
fn a_listing_follows_an_object_that_changes_or_goes_while_it_runs() {
    let (store, a, _, first) = two_machines();
    let second = a.create(uml("Second")).unwrap().diagram.id;
    let (other, gone) = (store.clone(), name_of(&first.diagram.id));
    let moved = name_of(&second);
    store.before(Op::Read, 0, move || {
        other.remove_directly(&gone);
        let (info, bytes) = other.object(&moved).unwrap();
        other.put_directly(&moved, &bytes, info.metadata);
    });
    let listing = a.svc.list().unwrap();
    let ids: Vec<_> = listing.entries.iter().map(|e| &e.summary.id).collect();
    assert_eq!((ids, listing.unreadable.len()), (vec![&second], 0));
}

#[test]
fn ts16_a_new_diagram_is_stored_unlocked_under_an_unused_name() {
    let (store, _, _, d) = two_machines();
    let (info, bytes) = store.object(&name_of(&d.diagram.id)).unwrap();
    assert_eq!(bytes, encode(&d.diagram).unwrap().as_bytes());
    assert_eq!(d.lock.state, LockView::Unlocked);
    assert_eq!(d.lock.version, info.version);
    let save_id = format::save_id(&info.metadata).unwrap();
    assert_eq!(info.metadata, format::for_new(save_id));
    assert_eq!(store.count(Op::Create), 1);
}

#[test]
fn a_create_is_checked_like_a_local_save() {
    let (store, a, _, _) = two_machines();
    let refused = |fields| match a.create(fields) {
        Err(RemoteError::Check(e)) => e,
        other => panic!("{other:?}"),
    };
    let secret = || DiagramFields {
        description: format!("key {SECRET}"),
        ..uml("x")
    };
    assert!(matches!(refused(uml(" ")), CheckError::Invalid(_)));
    assert!(matches!(refused(secret()), CheckError::Sensitive(_)));
    assert!(matches!(
        refused(bpmn("x", "<a/>")),
        CheckError::Rejected(_)
    ));
    assert_eq!(store.names().len(), 1);
    let kept = a.svc.create(&space().tag(), secret(), true).unwrap();
    assert_eq!(kept.confirmed.len(), 1);
}

#[test]
fn ts83_a_create_for_another_space_never_reaches_the_bucket() {
    let (store, a, _, _) = two_machines();
    let calls = store.calls().len();
    let elsewhere = Space {
        prefix: String::new(),
        ..space()
    };
    let refused = a.svc.create(&elsewhere.tag(), uml("x"), false);
    assert!(matches!(refused, Err(RemoteError::SpaceChanged)));
    assert_eq!(store.calls().len(), calls);
}

#[test]
fn a_full_space_takes_no_more() {
    let store = FakeObjectStore::new();
    let a = machine(&store, "Ada");
    for _ in 0..500 {
        put_diagram(&store, uml("Parcel"));
    }
    assert!(matches!(a.create(uml("x")), Err(RemoteError::Full)));
    assert_eq!(store.names().len(), 500);
}

#[test]
fn a_missing_diagram_and_a_bad_id_are_told_apart() {
    let (store, a, _, _) = two_machines();
    let missing = a.svc.get(&random_ulid());
    assert!(matches!(missing, Err(RemoteError::NotFound)));
    let calls = store.calls().len();
    assert!(matches!(a.svc.get("../x"), Err(RemoteError::InvalidId)));
    assert_eq!(store.calls().len(), calls);
}

#[test]
fn ts78_a_save_during_an_open_never_looks_like_a_missing_diagram() {
    let (store, a, _, d) = two_machines();
    let id = d.diagram.id.clone();
    let replace = |title: &'static str| {
        let (store, id) = (store.clone(), id.clone());
        let mut newer = d.diagram.clone();
        newer.fields.title = title.into();
        move || {
            let text = encode(&newer).unwrap();
            store.put_directly(&name_of(&id), text.as_bytes(), format::for_new("s"));
        }
    };
    store.before(Op::Read, 0, replace("Newer"));
    let opened = a.svc.get(&id).unwrap();
    assert_eq!(opened.diagram.fields.title, "Newer");
    assert_eq!(opened.lock.version, version(&store, &id));

    store.before(Op::Read, 0, replace("Newer still"));
    store.before(Op::Read, 1, replace("Newest"));
    assert!(matches!(a.svc.get(&id), Err(RemoteError::Unavailable)));
}
