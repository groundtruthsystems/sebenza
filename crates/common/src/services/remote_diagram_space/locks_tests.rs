//! Locking, saving, releasing and deleting, and the races between two
//! machines doing so.

use super::*;
use std::sync::Mutex;

/// Shares what a paused operation's rival did with the test.
pub(super) type Slot<T> = Arc<Mutex<Option<T>>>;

pub(super) fn stored(store: &FakeObjectStore, id: &str) -> (Metadata, Vec<u8>) {
    let (info, bytes) = store.object(&name_of(id)).unwrap();
    (info.metadata, bytes)
}

pub(super) fn token(m: &Machine, id: &str) -> String {
    m.svc.lock(id).unwrap().token.reveal()
}

pub(super) fn save(
    m: &Machine,
    d: &RemoteDiagram,
    token: &str,
    title: &str,
) -> Result<RemoteSaved, RemoteError> {
    let (id, revision) = (&d.diagram.id, d.diagram.revision());
    m.svc.save(id, Some(token), &revision, uml(title), false)
}

pub(super) fn holder(view: LockView) -> format::Holder {
    match view {
        LockView::Locked(holder) => holder,
        other => panic!("not locked: {other:?}"),
    }
}

/// Clear the lock outside the service, as a force unlock would.
pub(super) fn clear_lock(store: &FakeObjectStore, id: &str) {
    store.edit_directly(&name_of(id), |o| {
        o.metadata = format::with_force_unlock(&o.metadata, &random_ulid());
    });
}

#[test]
fn a_lock_a_save_and_a_release_work_with_one_token() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    let lock = a.svc.lock(id).unwrap();
    let held = token_of(&lock);
    let saved = save(&a, &d, &held, "One").unwrap().remote;
    assert_eq!(holder(saved.lock.state.clone()).lock_id, lock.lock_id);
    assert_eq!(saved.lock.version, version(&store, id));
    assert_eq!(saved.diagram.created_at, d.diagram.created_at);
    let again = save(&a, &saved, &held, "Two").unwrap().remote;
    assert_eq!(b.svc.get(id).unwrap(), again);
    a.svc.release(id, Some(&held)).unwrap();
    b.svc.lock(id).unwrap();
}

fn token_of(lock: &AcquiredLock) -> String {
    lock.token.reveal()
}

#[test]
fn a_save_makes_five_calls_and_one_of_them_writes() {
    let (store, a, _, d) = two_machines();
    let held = token(&a, &d.diagram.id);
    let before = store.calls().len();
    save(&a, &d, &held, "One").unwrap();
    assert_eq!(
        store.calls()[before..],
        [Op::Privacy, Op::Stat, Op::Read, Op::Privacy, Op::Replace]
    );
}

#[test]
fn ts07_privacy_lost_between_a_check_and_its_write_stops_every_write() {
    type Change = fn(&Machine, &RemoteDiagram, &str) -> Option<RemoteError>;
    let changes: [(bool, Change); 4] = [
        (false, |m, d, _| m.svc.lock(&d.diagram.id).err()),
        (true, |m, d, t| save(m, d, t, "x").err()),
        (true, |m, d, t| m.svc.release(&d.diagram.id, Some(t)).err()),
        (true, |m, d, t| {
            let revision = d.diagram.revision();
            m.svc.delete(&d.diagram.id, Some(t), &revision).err()
        }),
    ];
    for (needs_lock, change) in changes {
        let (store, a, _, d) = two_machines();
        let held = match needs_lock {
            true => token(&a, &d.diagram.id),
            false => String::new(),
        };
        let (at, writes) = (version(&store, &d.diagram.id), store.writes());
        let other = store.clone();
        store.before(Op::Privacy, 1, move || {
            other.set_privacy(Ok(Privacy::NotEnforced));
        });
        let refused = change(&a, &d, &held);
        assert!(
            matches!(refused, Some(RemoteError::NotPrivate)),
            "{refused:?}"
        );
        assert_eq!(version(&store, &d.diagram.id), at);
        assert_eq!(store.writes(), writes);
    }
}

#[test]
fn ts13_a_warm_cache_never_hides_a_lock_change() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    assert_eq!(b.listed_lock(id), LockView::Unlocked);
    let lock = a.svc.lock(id).unwrap();
    assert_eq!(holder(b.listed_lock(id)).lock_id, lock.lock_id);
    a.svc.release(id, Some(&token_of(&lock))).unwrap();
    assert_eq!(b.listed_lock(id), LockView::Unlocked);
    let lock = a.svc.lock(id).unwrap();
    let confirmed = Confirmation::Lock(lock.lock_id);
    a.svc.force_unlock(id, &confirmed).unwrap();
    assert_eq!(b.listed_lock(id), LockView::Unlocked);
    assert_eq!(store.count(Op::Read), 1, "the content was read once");
}

#[test]
fn ts23_a_save_changes_only_the_save_id() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    clear_lock(&store, id);
    store.edit_directly(&name_of(id), |o| {
        o.metadata.insert("someone-elses".into(), "kept".into());
    });
    let held = token(&a, id);
    let before = stored(&store, id).0;
    save(&a, &d, &held, "One").unwrap();
    let after = stored(&store, id).0;
    let new_save = format::save_id(&after).unwrap();
    assert_ne!(Some(new_save), format::save_id(&before));
    assert_eq!(after, format::with_save(&before, new_save));
    assert!(after.contains_key("sebenza-unlock-ids"));
}

#[test]
fn locking_and_releasing_leave_the_evidence_and_the_content_alone() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    clear_lock(&store, id);
    let before = stored(&store, id);
    let held = token(&a, id);
    a.svc.release(id, Some(&held)).unwrap();
    assert_eq!(stored(&store, id), before);
    assert_eq!(
        a.svc.get(id).unwrap().diagram.revision(),
        d.diagram.revision()
    );
}

#[test]
fn ts24_a_held_lock_names_its_holder_and_reveals_no_token() {
    let store = FakeObjectStore::new();
    let long = format!("Ada\u{202E}{}", "é".repeat(300));
    let (a, b) = (machine(&store, &long), machine(&store, "Grace"));
    let id = a.create(uml("Parcel")).unwrap().diagram.id;
    let lock = a.svc.lock(&id).unwrap();
    let refused = b.svc.lock(&id).unwrap_err();
    let RemoteError::Locked(held) = &refused else {
        panic!("{refused:?}");
    };
    assert_eq!(held.lock_id, lock.lock_id);
    let machine = crate::util::host::machine_name();
    assert!(held.label.starts_with("Adaé"), "{}", held.label);
    assert!(held.label.ends_with(&format!("({machine})")));
    assert!(chrono::DateTime::parse_from_rfc3339(&held.started_at).is_ok());
    let shown = format!("{refused} {refused:?} {:?}", b.svc.get(&id));
    assert!(!shown.contains(&token_of(&lock)));
    assert!(!shown.contains(&lock.token.hash()));
}

#[test]
fn ts25_of_two_machines_locking_at_once_exactly_one_wins() {
    let (store, a, b, d) = two_machines();
    let id = d.diagram.id.clone();
    let won: Slot<String> = Slot::default();
    let (rival, slot, target) = (b, won.clone(), id.clone());
    store.before(Op::SetMetadata, 0, move || {
        *slot.lock().unwrap() = Some(rival.svc.lock(&target).unwrap().lock_id);
    });
    let refused = a.svc.lock(&id).unwrap_err();
    let RemoteError::Locked(held) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(Some(held.lock_id), won.lock().unwrap().clone());
}

#[test]
fn ts25_many_threads_locking_at_once_give_one_token() {
    let (store, _, _, d) = two_machines();
    let machines: Vec<_> = (0..8).map(|n| machine(&store, &format!("M{n}"))).collect();
    let start = std::sync::Barrier::new(machines.len());
    let won = std::thread::scope(|scope| {
        let tries: Vec<_> = machines
            .iter()
            .map(|m| {
                scope.spawn(|| {
                    start.wait();
                    m.svc.lock(&d.diagram.id)
                })
            })
            .collect();
        let results = tries.into_iter().map(|t| t.join().unwrap());
        results.filter(|r| r.is_ok()).count()
    });
    assert_eq!(won, 1);
}

#[test]
fn ts26_every_change_needs_the_current_token_and_revision() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    let revision = d.diagram.revision();
    let released = token(&b, id);
    b.svc.release(id, Some(&released)).unwrap();
    let foreign = format::LockToken::new(
        &Space {
            bucket: "other-bucket".into(),
            ..space()
        },
        "a".repeat(64),
    );
    let held = token(&a, id);
    let before = (version(&store, id), stored(&store, id));

    type Refused = fn(&RemoteError) -> bool;
    let lost: Refused = |e| matches!(e, RemoteError::LockLost);
    let needed: Refused = |e| matches!(e, RemoteError::LockRequired);
    for (sent, expected) in [
        (None, needed),
        (Some(released.as_str()), lost),
        (Some(foreign.reveal().as_str()), lost),
        (Some("garbage"), lost),
    ] {
        let save = a.svc.save(id, sent, &revision, uml("x"), false);
        assert!(expected(&save.unwrap_err()));
        assert!(expected(&a.svc.delete(id, sent, &revision).unwrap_err()));
        assert!(expected(&a.svc.release(id, sent).unwrap_err()));
    }

    let held = Some(held.as_str());
    let stale = |e: RemoteError| match e {
        RemoteError::StaleRevision(current) => assert_eq!(*current, d.diagram),
        other => panic!("{other:?}"),
    };
    stale(a.svc.save(id, held, "old", uml(" "), false).unwrap_err());
    stale(a.svc.delete(id, held, "old").unwrap_err());
    let retyped = a.svc.save(id, held, &revision, bpmn("x", BPMN), false);
    let Err(RemoteError::Check(CheckError::Invalid(e))) = retyped else {
        panic!("{retyped:?}");
    };
    assert_eq!(e.field, "type");
    let blank = a.svc.save(id, held, &revision, uml(" "), false);
    assert!(matches!(blank, Err(RemoteError::Check(_))));
    assert_eq!((version(&store, id), stored(&store, id)), before);
}

#[test]
fn a_token_for_another_space_is_refused_before_the_bucket_is_asked() {
    let (store, a, _, d) = two_machines();
    let calls = store.calls().len();
    let elsewhere = Space {
        prefix: "other".into(),
        ..space()
    };
    let foreign = format::LockToken::new(&elsewhere, "a".repeat(64)).reveal();
    let refused = save(&a, &d, &foreign, "x");
    assert!(matches!(refused, Err(RemoteError::LockLost)));
    assert_eq!(store.calls().len(), calls);
}

/// Touch metadata Sebenza does not use, `times` times, each just before a
/// save is sent.
fn touch_before_saves(store: &FakeObjectStore, id: &str, times: usize) {
    for n in 0..times {
        let (other, name) = (store.clone(), name_of(id));
        store.before(Op::Replace, n, move || {
            other.edit_directly(&name, |o| {
                o.metadata.insert("outside".into(), n.to_string());
            });
        });
    }
}

#[test]
fn ts27_an_unrelated_change_is_worked_around_once() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    touch_before_saves(&store, id, 1);
    let saved = save(&a, &d, &held, "One").unwrap().remote;
    assert_eq!(store.count(Op::Replace), 2);
    assert_eq!(stored(&store, id).0["outside"], "0");

    touch_before_saves(&store, id, 2);
    let refused = save(&a, &saved, &held, "Two");
    assert!(matches!(refused, Err(RemoteError::Unavailable)));
    assert_eq!(store.count(Op::Replace), 4);
    assert_eq!(a.svc.get(id).unwrap().diagram, saved.diagram);
}

#[test]
fn ts28_content_written_outside_sebenza_is_not_overwritten() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    let mut outside = d.diagram.clone();
    outside.fields.title = "Outside".into();
    let (other, name, text) = (store.clone(), name_of(id), encode(&outside).unwrap());
    store.before(Op::Replace, 0, move || {
        let metadata = other.object(&name).unwrap().0.metadata;
        other.put_directly(&name, text.as_bytes(), metadata);
    });
    let refused = save(&a, &d, &held, "Mine");
    assert!(matches!(refused, Err(RemoteError::StaleRevision(_))));
    assert_eq!(a.svc.get(id).unwrap().diagram, outside);
}

#[test]
fn ts35_edits_of_a_deleted_diagram_start_again_without_its_history() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    clear_lock(&store, id);
    let held = token(&a, id);
    store.remove_directly(&name_of(id));
    let refused = save(&a, &d, &held, "Mine");
    assert!(matches!(refused, Err(RemoteError::NotFound)));
    let new = a.create(uml("Mine")).unwrap();
    assert_ne!(new.diagram.id, *id);
    assert_eq!(new.lock.state, LockView::Unlocked);
    let metadata = stored(&store, &new.diagram.id).0;
    let save_id = format::save_id(&metadata).unwrap();
    assert_eq!(metadata, format::for_new(save_id));
}

#[test]
fn ts40_a_former_holder_cannot_release_a_newer_lock() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    let old = token(&a, id);
    clear_lock(&store, id);
    assert!(matches!(
        a.svc.release(id, Some(&old)),
        Err(RemoteError::LockLost)
    ));
    let newer = b.svc.lock(id).unwrap();
    assert!(matches!(
        a.svc.release(id, Some(&old)),
        Err(RemoteError::LockLost)
    ));
    assert_eq!(holder(a.listed_lock(id)).lock_id, newer.lock_id);
}

#[test]
fn a_locked_diagram_at_the_right_revision_is_deleted() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    let deleted = a.svc.delete(id, Some(&held), &d.diagram.revision());
    assert_eq!(deleted.unwrap(), Deleted::Confirmed);
    assert!(store.names().is_empty());
    let again = a.svc.delete(id, Some(&held), &d.diagram.revision());
    assert!(matches!(again, Err(RemoteError::NotFound)));
}

#[test]
fn an_unusable_object_can_be_neither_changed_nor_locked() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    store.edit_directly(&name_of(id), |o| {
        o.metadata.insert("sebenza-format".into(), "2".into());
    });
    let before = version(&store, id);
    let unusable = |e: RemoteError| assert!(matches!(e, RemoteError::Unusable(_)), "{e:?}");
    unusable(save(&a, &d, &held, "x").unwrap_err());
    unusable(a.svc.delete(id, Some(&held), "r").unwrap_err());
    unusable(a.svc.release(id, Some(&held)).unwrap_err());
    unusable(a.svc.lock(id).unwrap_err());
    assert_eq!(version(&store, id), before);
}
