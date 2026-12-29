//! Writes whose answer never arrives: each is sent once, and success is
//! claimed only when the stored object proves it.

use super::locks::{clear_lock, save, stored, token};
use super::*;

const NEVER: Fault = Fault::Error(StoreError::ResponseLost);
const APPLIED: Fault = Fault::LostAfterApplying;

fn unknown<T: std::fmt::Debug>(result: Result<T, RemoteError>) {
    assert!(
        matches!(result, Err(RemoteError::OutcomeUnknown)),
        "{result:?}"
    );
}

#[test]
fn ts18_an_applied_write_is_recognised_by_its_own_evidence() {
    let (store, a, b, _) = two_machines();
    store.fail(Op::Create, 0, APPLIED);
    let d = a.create(uml("Second")).unwrap();
    let id = &d.diagram.id;
    assert_eq!(b.svc.get(id).unwrap(), d);

    store.fail(Op::SetMetadata, 0, APPLIED);
    let held = token(&a, id);
    store.fail(Op::Replace, 0, APPLIED);
    let saved = save(&a, &d, &held, "One").unwrap().remote;
    assert_eq!(b.svc.get(id).unwrap(), saved);
    store.fail(Op::SetMetadata, 0, APPLIED);
    a.svc.release(id, Some(&held)).unwrap();
    assert_eq!(b.listed_lock(id), LockView::Unlocked);
}

#[test]
fn ts19_a_write_that_did_not_arrive_is_unknown_and_never_sent_again() {
    for fault in [NEVER, Fault::AppliedLate] {
        let (store, a, _, d) = two_machines();
        let id = &d.diagram.id;
        store.fail(Op::Create, 0, fault);
        unknown(a.create(uml("x")));
        store.fail(Op::SetMetadata, 0, fault);
        unknown(a.svc.lock(id));
        assert_eq!(store.count(Op::Create), 2);
        assert_eq!(store.count(Op::SetMetadata), 1);

        let held = token(&a, id);
        let before = stored(&store, id);
        store.fail(Op::Replace, 0, fault);
        unknown(save(&a, &d, &held, "x"));
        store.fail(Op::SetMetadata, 0, fault);
        unknown(a.svc.release(id, Some(&held)));
        store.fail(Op::Delete, 0, fault);
        unknown(a.svc.delete(id, Some(&held), &d.diagram.revision()));
        assert_eq!(stored(&store, id), before);
        assert_eq!(store.count(Op::Replace), 1);
        assert_eq!(store.count(Op::SetMetadata), 3);
        assert_eq!(store.count(Op::Delete), 1);
    }
}

#[test]
fn a_lost_answer_stays_unknown_when_the_object_cannot_be_read_again() {
    let (store, a, _, d) = two_machines();
    let held = token(&a, &d.diagram.id);
    store.fail(Op::Replace, 0, APPLIED);
    store.fail(Op::Stat, 1, Fault::Error(StoreError::Unavailable));
    unknown(save(&a, &d, &held, "x"));
    let saved = a.svc.get(&d.diagram.id).unwrap();
    store.fail(Op::Replace, 0, APPLIED);
    let other = store.clone();
    store.before(Op::Privacy, 2, move || {
        other.set_privacy(Ok(Privacy::NotEnforced));
    });
    unknown(save(&a, &saved, &held, "y"));
}

#[test]
fn a_save_whose_diagram_was_then_deleted_is_unknown_not_missing() {
    let (store, a, _, d) = two_machines();
    let held = token(&a, &d.diagram.id);
    store.fail(Op::Replace, 0, NEVER);
    let (other, name) = (store.clone(), name_of(&d.diagram.id));
    store.before(Op::Stat, 1, move || other.remove_directly(&name));
    unknown(save(&a, &d, &held, "x"));
}

#[test]
fn ts31_of_two_saves_with_one_token_the_loser_never_claims_success() {
    let (store, a, _, d) = two_machines();
    let held = token(&a, &d.diagram.id);
    let twin = Machine {
        svc: service(&store, "Ada", &a.journal),
        journal: a.journal.with_file_name("twin/unused/journal.jsonl"),
    };
    let (rival, same, same_token) = (twin, d.clone(), held.clone());
    store.before(Op::Replace, 0, move || {
        save(&rival, &same, &same_token, "Winner").unwrap();
    });
    // The first replace to run is the winner's.
    store.fail(Op::Replace, 1, NEVER);
    unknown(save(&a, &d, &held, "Loser"));
    let now = a.svc.get(&d.diagram.id).unwrap();
    assert_eq!(now.diagram.fields.title, "Winner");
}

#[test]
fn a_release_succeeded_if_that_lock_or_the_object_is_gone() {
    let gone: fn(&FakeObjectStore, &str) = |store, id| store.remove_directly(&name_of(id));
    for change in [gone, clear_lock] {
        let (store, a, _, d) = two_machines();
        let id = d.diagram.id.clone();
        let held = token(&a, &id);
        store.fail(Op::SetMetadata, 0, NEVER);
        let (other, target) = (store.clone(), id.clone());
        store.before(Op::Stat, 1, move || change(&other, &target));
        a.svc.release(&id, Some(&held)).unwrap();
    }
}

#[test]
fn ts51_a_delete_with_a_lost_answer_reports_only_that_the_diagram_is_gone() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    store.fail(Op::Delete, 0, APPLIED);
    let deleted = a.svc.delete(id, Some(&held), &d.diagram.revision());
    assert_eq!(deleted.unwrap(), Deleted::Gone);
    assert_eq!(store.count(Op::Delete), 1);
}

#[test]
fn ts52_a_failed_delete_overtaken_by_a_force_unlock_is_never_a_success() {
    for locks_again in [false, true] {
        let (store, a, b, d) = two_machines();
        let id = d.diagram.id.clone();
        let lock = a.svc.lock(&id).unwrap();
        store.fail(Op::Delete, 0, NEVER);
        let target = id.clone();
        store.before(Op::Stat, 1, move || {
            let confirmed = Confirmation::Lock(lock.lock_id);
            b.svc.force_unlock(&target, &confirmed).unwrap();
            if locks_again {
                b.svc.lock(&target).unwrap();
            }
        });
        let held = lock.token.reveal();
        let refused = a.svc.delete(&id, Some(&held), &d.diagram.revision());
        assert!(matches!(refused, Err(RemoteError::LockLost)), "{refused:?}");
        assert_eq!(a.svc.get(&id).unwrap().diagram, d.diagram);
    }
}

#[test]
fn ts53_a_delete_that_cannot_be_checked_is_unknown_and_the_token_still_works() {
    let (store, a, _, d) = two_machines();
    let id = &d.diagram.id;
    let held = token(&a, id);
    let revision = d.diagram.revision();
    store.fail(Op::Delete, 0, NEVER);
    unknown(a.svc.delete(id, Some(&held), &revision));
    store.fail(Op::Delete, 0, NEVER);
    store.fail(Op::Stat, 1, Fault::Error(StoreError::Unavailable));
    unknown(a.svc.delete(id, Some(&held), &revision));
    let deleted = a.svc.delete(id, Some(&held), &revision).unwrap();
    assert_eq!(deleted, Deleted::Confirmed);
}

#[test]
fn a_release_the_bucket_did_not_carry_out_is_never_a_success() {
    let (store, a, _, d) = two_machines();
    let held = token(&a, &d.diagram.id);
    store.keep_omitted_metadata();
    unknown(a.svc.release(&d.diagram.id, Some(&held)));
}
