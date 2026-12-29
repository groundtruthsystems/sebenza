//! Force unlocks: what they remove, what the journal keeps, and how an
//! unfinished one is worked out later.

use super::locks::{Slot, clear_lock, holder, save, stored, token};
use super::*;
use crate::adapters::unlock_journal::Intent;
use serde_json::Value;

fn records(m: &Machine) -> Vec<Value> {
    let text = std::fs::read_to_string(&m.journal).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn outcomes(m: &Machine) -> Vec<String> {
    let all = records(m).into_iter();
    all.filter(|r| r["kind"] == "outcome")
        .map(|r| r["outcome"].as_str().unwrap().to_string())
        .collect()
}

/// Remove whatever lock is there, as a user who was just shown it.
fn force(m: &Machine, id: &str) -> Result<ForceUnlocked, RemoteError> {
    m.svc.force_unlock(id, &shown(m, id))
}

fn shown(m: &Machine, id: &str) -> Confirmation {
    let lock = m.svc.get(id).unwrap().lock;
    match lock.state {
        LockView::Locked(holder) => Confirmation::Lock(holder.lock_id),
        _ => Confirmation::Damaged(lock.version),
    }
}

/// Journal a force unlock of the current lock that was never heard of again.
fn stopped_after_intent(m: &Machine, store: &FakeObjectStore, id: &str) -> Intent {
    let info = store.object(&name_of(id)).unwrap().0;
    let lock_id = match shown(m, id) {
        Confirmation::Lock(id) => Some(id),
        Confirmation::Damaged(_) => None,
    };
    let intent = Intent {
        operation_id: random_ulid(),
        ts: "2026-12-28T10:00:00Z".into(),
        bucket: space().bucket,
        prefix: space().prefix,
        diagram_id: id.into(),
        confirmed_lock_id: lock_id,
        generation: info.version.generation,
        metageneration: info.version.metageneration,
        previous_holder: "Ada".into(),
        actor: "Grace".into(),
    };
    let journal = UnlockJournal::new(m.journal.clone());
    journal.append_intent(&intent).unwrap();
    intent
}

/// Start the daemon again over the same journal.
fn restart(m: &mut Machine, store: &FakeObjectStore) {
    m.svc = service(store, "Grace", &m.journal);
    m.svc.reconcile().unwrap();
}

fn changed<T: std::fmt::Debug>(result: Result<T, RemoteError>) {
    assert!(
        matches!(result, Err(RemoteError::LockChanged)),
        "{result:?}"
    );
}

#[test]
fn ts41_a_force_unlock_clears_the_lock_and_records_who_did_what() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    let lock = a.svc.lock(id).unwrap();
    let at = version(&store, id);
    let done = force(&b, id).unwrap();
    let previous = done.previous.unwrap();
    assert_eq!(previous.lock_id, lock.lock_id);
    let now = b.svc.get(id).unwrap();
    assert_eq!(
        (now.lock.state, now.diagram),
        (LockView::Unlocked, d.diagram.clone())
    );
    assert!(format::unlock_ids(&stored(&store, id).0).contains(&done.operation_id));

    let [intent, outcome] = &records(&b)[..] else {
        panic!("{:?}", records(&b));
    };
    assert_eq!(intent["operationId"], done.operation_id);
    assert_eq!(intent["confirmedLockId"], lock.lock_id);
    assert_eq!(intent["generation"], at.generation);
    assert_eq!(intent["metageneration"], at.metageneration);
    assert_eq!(intent["previousHolder"], previous.label);
    assert!(
        intent["previousHolder"]
            .as_str()
            .unwrap()
            .starts_with("Ada")
    );
    assert!(intent["actor"].as_str().unwrap().starts_with("Grace"));
    assert_eq!(outcome["outcome"], "committed");
    let text = std::fs::read_to_string(&b.journal).unwrap();
    for secret in [&lock.token.reveal(), &lock.token.hash(), "Parcel"] {
        assert!(!text.contains(secret));
    }
    assert!(records(&a).is_empty(), "only the acting machine keeps it");
}

#[test]
fn ts29_the_former_holder_can_no_longer_save() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    force(&b, id).unwrap();
    let before = stored(&store, id);
    let refused = save(&a, &d, &held, "Late");
    assert!(matches!(refused, Err(RemoteError::LockLost)));
    assert_eq!(stored(&store, id), before);
}

#[test]
fn ts30_a_paused_former_holder_cannot_overwrite_the_new_one() {
    let (store, a, b, d) = two_machines();
    let held = token(&a, &d.diagram.id);
    let read = d.clone();
    store.before(Op::Replace, 0, move || {
        force(&b, &read.diagram.id).unwrap();
        let newer = token(&b, &read.diagram.id);
        save(&b, &read, &newer, "New holder").unwrap();
    });
    let refused = save(&a, &d, &held, "Former holder");
    assert!(matches!(refused, Err(RemoteError::LockLost)));
    let now = a.svc.get(&d.diagram.id).unwrap();
    assert_eq!(now.diagram.fields.title, "New holder");
}

#[test]
fn ts70_a_paused_delete_or_release_leaves_the_new_lock_alone() {
    for op in [Op::Delete, Op::SetMetadata] {
        let (store, a, b, d) = two_machines();
        let id = d.diagram.id.clone();
        let held = token(&a, &id);
        let newer: Slot<String> = Slot::default();
        let (slot, target) = (newer.clone(), id.clone());
        store.before(op, 0, move || {
            force(&b, &target).unwrap();
            *slot.lock().unwrap() = Some(b.svc.lock(&target).unwrap().lock_id);
        });
        let refused = match op {
            Op::Delete => {
                let revision = d.diagram.revision();
                a.svc.delete(&id, Some(&held), &revision).unwrap_err()
            }
            _ => a.svc.release(&id, Some(&held)).unwrap_err(),
        };
        assert!(matches!(refused, RemoteError::LockLost), "{refused:?}");
        let lock = holder(a.listed_lock(&id));
        assert_eq!(Some(lock.lock_id), newer.lock().unwrap().clone());
    }
}

#[test]
fn ts43_only_the_confirmed_lock_is_removed() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    let old = shown(&b, id);
    a.svc.release(id, Some(&held)).unwrap();
    changed(b.svc.force_unlock(id, &old));
    let newer = a.svc.lock(id).unwrap();
    changed(b.svc.force_unlock(id, &old));
    changed(
        b.svc
            .force_unlock(id, &Confirmation::Damaged(version(&store, id))),
    );
    assert_eq!(holder(b.listed_lock(id)).lock_id, newer.lock_id);
    assert!(records(&b).is_empty(), "nothing was about to be sent");
}

/// Lock data with every field damaged.
fn damage(store: &FakeObjectStore, id: &str) {
    store.edit_directly(&name_of(id), |o| {
        for value in o.metadata.values_mut() {
            *value = "damaged".into();
        }
    });
}

#[test]
fn a_damaged_lock_that_changed_since_it_was_shown_is_left_alone() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    a.svc.lock(id).unwrap();
    damage(&store, id);
    let seen = shown(&b, id);
    damage(&store, id);
    changed(b.svc.force_unlock(id, &seen));
    assert_eq!(b.listed_lock(id), LockView::Malformed);
}

#[test]
fn ts43_recovering_a_damaged_lock_never_removes_a_newer_one() {
    let (store, a, b, d) = two_machines();
    let id = d.diagram.id.clone();
    a.svc.lock(&id).unwrap();
    damage(&store, &id);
    let seen = shown(&b, &id);
    let newer: Slot<String> = Slot::default();
    let (slot, target) = (newer.clone(), id.clone());
    store.before(Op::SetMetadata, 0, move || {
        force(&a, &target).unwrap();
        *slot.lock().unwrap() = Some(a.svc.lock(&target).unwrap().lock_id);
    });
    changed(b.svc.force_unlock(&id, &seen));
    let lock = holder(b.listed_lock(&id));
    assert_eq!(Some(lock.lock_id), newer.lock().unwrap().clone());
    assert_eq!(outcomes(&b), ["refused"]);
}

type Damage = Box<dyn Fn(&mut Metadata)>;

#[test]
fn ts44_every_damaged_lock_blocks_editing_until_it_is_force_unlocked() {
    let set = |key: &'static str, value: &'static str| {
        move |m: &mut Metadata| drop(m.insert(key.into(), value.into()))
    };
    let cut = |key: &'static str| move |m: &mut Metadata| drop(m.remove(key));
    let damages: Vec<Damage> = vec![
        Box::new(cut("sebenza-lock-id")),
        Box::new(cut("sebenza-lock-token-sha256")),
        Box::new(cut("sebenza-lock-holder")),
        Box::new(cut("sebenza-lock-started-at")),
        Box::new(cut("sebenza-format")),
        Box::new(set("sebenza-lock-id", "x")),
        Box::new(set("sebenza-lock-token-sha256", "x")),
        Box::new(set("sebenza-lock-holder", "")),
        Box::new(set("sebenza-lock-started-at", "x")),
        Box::new(set("sebenza-format", "x")),
        Box::new(|m| m.values_mut().for_each(|v| *v = "damaged".into())),
    ];
    for damaged in damages {
        let (store, a, b, d) = two_machines();
        let id = &d.diagram.id;
        let held = token(&a, id);
        store.edit_directly(&name_of(id), |o| damaged(&mut o.metadata));
        assert_eq!(b.listed_lock(id), LockView::Malformed);
        let revision = d.diagram.revision();
        for refused in [
            b.svc.lock(id).unwrap_err(),
            save(&a, &d, &held, "x").unwrap_err(),
            a.svc.release(id, Some(&held)).unwrap_err(),
            a.svc.delete(id, Some(&held), &revision).unwrap_err(),
        ] {
            assert!(matches!(refused, RemoteError::LockMalformed), "{refused:?}");
        }
        assert_eq!(force(&b, id).unwrap().previous, None);
        assert_eq!(records(&b)[0]["previousHolder"], "unknown");
        assert_eq!(records(&b)[0]["confirmedLockId"], "malformed");
        assert_eq!(outcomes(&b), ["committed"]);
        b.svc.lock(id).unwrap();
    }
}

#[test]
fn ts45_without_a_journal_nothing_is_unlocked() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    let lock = a.svc.lock(id).unwrap();
    let folder = b.journal.parent().unwrap();
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    std::fs::write(folder, "in the way").unwrap();
    let writes = store.writes();
    let refused = force(&b, id);
    assert!(matches!(refused, Err(RemoteError::AuditUnavailable)));
    assert_eq!(store.writes(), writes);
    assert_eq!(holder(b.listed_lock(id)).lock_id, lock.lock_id);
}

#[test]
fn ts46_a_save_after_a_crash_proves_the_unlock_never_happened() {
    let (store, a, mut b, d) = two_machines();
    let id = &d.diagram.id;
    let lock = a.svc.lock(id).unwrap();
    stopped_after_intent(&b, &store, id);
    save(&a, &d, &lock.token.reveal(), "Still mine").unwrap();
    restart(&mut b, &store);
    assert_eq!(outcomes(&b), ["refused"]);
    assert_eq!(holder(b.listed_lock(id)).lock_id, lock.lock_id);
}

#[test]
fn a_kept_lock_proves_refusal_even_when_the_unlock_list_is_full() {
    let (store, a, mut b, d) = two_machines();
    let id = &d.diagram.id;
    (0..10).for_each(|_| clear_lock(&store, id));
    let held = token(&a, id);
    stopped_after_intent(&b, &store, id);
    save(&a, &d, &held, "Still mine").unwrap();
    restart(&mut b, &store);
    assert_eq!(outcomes(&b), ["refused"]);
}

#[test]
fn ts47_an_unlock_that_could_still_land_stays_unfinished() {
    let (store, a, mut b, d) = two_machines();
    let id = &d.diagram.id;
    a.svc.lock(id).unwrap();
    let lost = Fault::AppliedLate;
    store.fail(Op::SetMetadata, 0, lost);
    let refused = force(&b, id);
    assert!(matches!(refused, Err(RemoteError::OutcomeUnknown)));
    restart(&mut b, &store);
    assert!(outcomes(&b).is_empty());
    store.deliver_late_writes();
    restart(&mut b, &store);
    assert_eq!(outcomes(&b), ["committed"]);
}

#[test]
fn ts47_an_unlock_is_recognised_after_the_diagram_was_locked_again() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    a.svc.lock(id).unwrap();
    let confirmed = shown(&b, id);
    store.fail(Op::SetMetadata, 0, Fault::LostAfterApplying);
    store.fail(Op::Stat, 1, Fault::Error(StoreError::Unavailable));
    let refused = b.svc.force_unlock(id, &confirmed);
    assert!(matches!(refused, Err(RemoteError::OutcomeUnknown)));
    assert!(outcomes(&b).is_empty());
    a.svc.lock(id).unwrap();
    force(&b, id).unwrap();
    let kinds: Vec<_> = records(&b).iter().map(|r| r["kind"].clone()).collect();
    assert_eq!(kinds, ["intent", "outcome", "intent", "outcome"]);
    assert_eq!(outcomes(&b), ["committed", "committed"]);
}

#[test]
fn a_lost_answer_is_settled_at_once_when_the_object_shows_it() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    a.svc.lock(id).unwrap();
    store.fail(Op::SetMetadata, 0, Fault::LostAfterApplying);
    force(&b, id).unwrap();
    assert_eq!(outcomes(&b), ["committed"]);
    assert_eq!(store.count(Op::SetMetadata), 2);
}

#[test]
fn ts48_what_the_object_can_no_longer_show_is_unknown() {
    type Later = fn(&FakeObjectStore, &str);
    let gone: Later = |store, id| store.remove_directly(&name_of(id));
    let ten_more: Later = |store, id| (0..10).for_each(|_| clear_lock(store, id));
    let nine_more: Later = |store, id| (0..9).for_each(|_| clear_lock(store, id));
    let newer: Later = |store, id| {
        store.edit_directly(&name_of(id), |o| {
            o.metadata.insert("sebenza-format".into(), "2".into());
        });
    };
    for (later, expected) in [
        (gone, "unknown"),
        (ten_more, "unknown"),
        (nine_more, "refused"),
        (newer, "unknown"),
    ] {
        let (store, a, mut b, d) = two_machines();
        a.svc.lock(&d.diagram.id).unwrap();
        stopped_after_intent(&b, &store, &d.diagram.id);
        later(&store, &d.diagram.id);
        restart(&mut b, &store);
        assert_eq!(outcomes(&b), [expected]);
    }
}

#[test]
fn ts48_an_unreadable_bucket_or_another_space_changes_nothing() {
    let (store, a, mut b, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    stopped_after_intent(&b, &store, id);
    save(&a, &d, &held, "x").unwrap();
    store.fail(Op::Stat, 0, Fault::Error(StoreError::Unavailable));
    restart(&mut b, &store);
    assert!(outcomes(&b).is_empty());

    let elsewhere = RemoteDiagramsConfig {
        space: Space {
            bucket: "other-bucket".into(),
            ..space()
        },
        display_name: String::new(),
    };
    let calls = store.calls().len();
    let journal = UnlockJournal::new(b.journal.clone());
    let other = RemoteDiagramService::new(Arc::new(store.clone()), elsewhere, journal);
    other.reconcile().unwrap();
    assert_eq!(store.calls().len(), calls);
    assert!(outcomes(&b).is_empty());
}

#[test]
fn ts57_a_lost_token_is_replaced_by_unlocking_and_locking_again() {
    let (_, a, _, d) = two_machines();
    let id = &d.diagram.id;
    let lost = token(&a, id);
    force(&a, id).unwrap();
    let new = token(&a, id);
    assert_ne!(new, lost);
    save(&a, &d, &new, "Mine").unwrap();
}

#[test]
fn ts71_a_save_that_lands_first_stops_the_unlock() {
    let (store, a, b, d) = two_machines();
    let id = d.diagram.id.clone();
    let lock = a.svc.lock(&id).unwrap();
    let confirmed = shown(&b, &id);
    let writes = store.writes();
    store.before(Op::SetMetadata, 0, move || {
        save(&a, &d, &lock.token.reveal(), "First").unwrap();
    });
    changed(b.svc.force_unlock(&id, &confirmed));
    assert_eq!(store.writes(), writes + 2, "one save and one unlock");
    assert_eq!(outcomes(&b), ["refused"]);
    assert_eq!(shown(&b, &id), confirmed);
}

#[test]
fn a_diagram_deleted_before_the_unlock_lands_is_reported_missing() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    a.svc.lock(id).unwrap();
    let (other, name) = (store.clone(), name_of(id));
    store.before(Op::SetMetadata, 0, move || other.remove_directly(&name));
    let refused = force(&b, id);
    assert!(matches!(refused, Err(RemoteError::NotFound)));
    assert_eq!(outcomes(&b), ["refused"]);
}

#[test]
fn ts80_a_damaged_unlock_list_proves_success_but_never_failure() {
    let (store, a, mut b, d) = two_machines();
    let id = &d.diagram.id;
    a.svc.lock(id).unwrap();
    store.edit_directly(&name_of(id), |o| {
        o.metadata.insert("sebenza-unlock-ids".into(), "x,y".into());
    });
    stopped_after_intent(&b, &store, id);
    store.fail(Op::SetMetadata, 0, Fault::LostAfterApplying);
    force(&b, id).unwrap();
    assert_eq!(outcomes(&b), ["committed"]);
    restart(&mut b, &store);
    assert_eq!(outcomes(&b), ["committed", "unknown"]);
}

#[test]
fn ts81_without_privacy_nothing_is_sent_or_read() {
    let (store, a, b, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    let confirmed = shown(&b, id);
    let writes = store.writes();
    let off = |store: &FakeObjectStore| {
        let other = store.clone();
        move || other.set_privacy(Ok(Privacy::NotEnforced))
    };
    store.before(Op::Privacy, 1, off(&store));
    let refused = b.svc.force_unlock(id, &confirmed);
    assert!(matches!(refused, Err(RemoteError::NotPrivate)));
    assert_eq!(outcomes(&b), ["refused"]);
    assert_eq!(store.writes(), writes);

    store.set_privacy(Ok(Privacy::Enforced));
    stopped_after_intent(&b, &store, id);
    store.set_privacy(Ok(Privacy::NotEnforced));
    let stats = store.count(Op::Stat);
    b.svc.reconcile().unwrap();
    assert_eq!(store.count(Op::Stat), stats);
    assert_eq!(outcomes(&b), ["refused"], "the second is still unfinished");

    store.set_privacy(Ok(Privacy::Enforced));
    let (other, name, off) = (store.clone(), name_of(id), off(&store));
    store.before(Op::Replace, 0, move || {
        other.edit_directly(&name, |_| {});
        off();
    });
    let refused = save(&a, &d, &held, "x");
    assert!(matches!(refused, Err(RemoteError::NotPrivate)));
    assert_eq!(store.count(Op::Replace), 1, "the second try was not sent");
}

#[test]
fn ts84_an_unlock_that_left_the_lock_in_place_is_never_committed() {
    for damaged in [false, true] {
        let (store, a, mut b, d) = two_machines();
        let id = &d.diagram.id;
        a.svc.lock(id).unwrap();
        if damaged {
            store.edit_directly(&name_of(id), |o| {
                o.metadata.remove("sebenza-lock-holder");
            });
        }
        store.keep_omitted_metadata();
        let refused = force(&b, id);
        assert!(matches!(refused, Err(RemoteError::OutcomeUnknown)));
        restart(&mut b, &store);
        assert_eq!(outcomes(&b), ["unknown"]);
    }
}

#[test]
fn ts84_after_a_restart_only_a_different_lock_means_it_worked() {
    for same_lock in [true, false] {
        let (store, a, mut b, d) = two_machines();
        let id = &d.diagram.id;
        a.svc.lock(id).unwrap();
        let intent = stopped_after_intent(&b, &store, id);
        store.edit_directly(&name_of(id), |o| {
            let unlocked = format::with_force_unlock(&o.metadata, &intent.operation_id);
            match same_lock {
                true => o.metadata.extend(unlocked),
                false => o.metadata = unlocked,
            }
        });
        if !same_lock {
            a.svc.lock(id).unwrap();
        }
        restart(&mut b, &store);
        let expected = if same_lock { "unknown" } else { "committed" };
        assert_eq!(outcomes(&b), [expected]);
    }
}

#[test]
fn an_outcome_that_cannot_be_recorded_does_not_undo_the_unlock() {
    let (store, a, mut b, d) = two_machines();
    let id = &d.diagram.id;
    a.svc.lock(id).unwrap();
    let folder = b.journal.parent().unwrap().to_path_buf();
    let aside = folder.with_file_name("aside");
    let (from, to) = (folder.clone(), aside.clone());
    store.before(Op::SetMetadata, 0, move || {
        std::fs::rename(&from, &to).unwrap();
        std::fs::write(&from, "in the way").unwrap();
    });
    force(&b, id).unwrap();
    assert_eq!(b.listed_lock(id), LockView::Unlocked);
    std::fs::remove_file(&folder).unwrap();
    std::fs::rename(&aside, &folder).unwrap();
    assert!(outcomes(&b).is_empty());
    restart(&mut b, &store);
    assert_eq!(outcomes(&b), ["committed"]);
}

#[test]
fn an_unlocked_missing_or_newer_diagram_cannot_be_force_unlocked() {
    let (store, _, b, d) = two_machines();
    let id = &d.diagram.id;
    changed(b.svc.force_unlock(id, &Confirmation::Lock(random_ulid())));
    let missing = b
        .svc
        .force_unlock(&random_ulid(), &Confirmation::Lock("x".into()));
    assert!(matches!(missing, Err(RemoteError::NotFound)));
    store.edit_directly(&name_of(id), |o| {
        o.metadata.insert("sebenza-format".into(), "2".into());
    });
    let at = Confirmation::Damaged(version(&store, id));
    let newer = b.svc.force_unlock(id, &at);
    assert!(matches!(newer, Err(RemoteError::Unusable(_))));
}
