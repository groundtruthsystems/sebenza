//! The conversation file: TS-21, TS-28 and the owner-only half of TS-31.

use super::*;
use common::util::id::random_ulid;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        Folder(std::env::temp_dir().join(format!("sebenza-chat-store-{}", random_ulid())))
    }

    fn store(&self) -> ChatStore {
        ChatStore::new(self.0.join("diagram-chat"))
    }

    fn conversation(&self) -> PathBuf {
        self.0.join(format!("diagram-chat/{CONVERSATION_ID}.json"))
    }

    fn body(&self, id: &str) -> PathBuf {
        self.0.join(format!("diagram-chat/bodies/{id}.json"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn at(day: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_700_000_000, 0).unwrap() + Duration::days(day)
}

fn message(id: &str) -> Message {
    Message {
        id: id.into(),
        author: Author::Helper,
        text: "hello".into(),
        created_at: stamp(at(0)),
        provider: "p".into(),
        grants_used: Vec::new(),
        selected_id: None,
        target_ids: Vec::new(),
        component_ids: Vec::new(),
        allow_changes: None,
    }
}

fn proposal(message_id: &str) -> Proposal {
    Proposal {
        id: random_ulid(),
        message_id: message_id.into(),
        diagram_id: Some(random_ulid()),
        is_new: true,
        title: "Intake".into(),
        diagram_type: "uml".into(),
        read_revision: None,
        body_hash: "h".into(),
        state: ProposalState::Pending,
        reason: None,
        created_at: stamp(at(0)),
        is_unrequested: false,
        needs_layout: false,
        sensitive: Vec::new(),
        components: Vec::new(),
        apply: None,
    }
}

fn grant(item: &str, revision: &str) -> Grant {
    Grant {
        id: random_ulid(),
        kind: ItemKind::Diagram,
        item_id: Some(item.into()),
        revision: revision.into(),
        provider: "p".into(),
        created_at: stamp(at(0)),
        ended_at: None,
        ended_why: None,
    }
}

type Change<'c> = &'c mut dyn FnMut(&mut OpenChat<'_>);

fn change(store: &ChatStore, day: i64, with: Change<'_>) {
    let run = |chat: &mut OpenChat<'_>| {
        with(chat);
        chat.save(at(day))
    };
    store.locked(run).unwrap();
}

/// Store one message with one pending proposal and its body.
fn seeded(store: &ChatStore) -> Proposal {
    let p = proposal("m1");
    change(store, 0, &mut |chat| {
        chat.put_body(&p.id, "flowchart TB").unwrap();
        chat.conversation.messages.push(message("m1"));
        chat.conversation.proposals.push(p.clone());
    });
    p
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn ts28_a_conversation_reads_back_as_it_was_saved() {
    let folder = Folder::new();
    let store = folder.store();
    assert!(store.read().unwrap().messages.is_empty());
    let p = seeded(&store);
    let g = grant("d1", "r1");
    change(&store, 1, &mut |chat| {
        chat.conversation.grants.push(g.clone())
    });

    let read = folder.store().read().unwrap();
    assert_eq!(read.messages, [message("m1")]);
    assert_eq!(read.proposals, std::slice::from_ref(&p));
    assert_eq!(read.grants, [g]);
    assert_eq!(folder.store().body(&p.id).unwrap(), "flowchart TB");
    // TS-31: only the owner can read any of it.
    for dir in ["diagram-chat", "diagram-chat/bodies"] {
        assert_eq!(mode(&folder.0.join(dir)), 0o700);
    }
    assert_eq!(mode(&folder.conversation()), 0o600);
    assert_eq!(mode(&folder.body(&p.id)), 0o600);
}

#[test]
fn an_unsaved_change_is_not_kept() {
    let folder = Folder::new();
    let store = folder.store();
    let run = |chat: &mut OpenChat<'_>| {
        chat.conversation.messages.push(message("m1"));
        Ok::<_, ChatStoreError>(())
    };
    store.locked(run).unwrap();
    assert!(store.read().unwrap().messages.is_empty());
}

#[test]
fn ts21_an_undecided_proposal_expires_and_its_body_goes() {
    let folder = Folder::new();
    let store = folder.store();
    let p = seeded(&store);
    change(&store, 7, &mut |_| {});
    assert_eq!(
        store.read().unwrap().proposals[0].state,
        ProposalState::Pending
    );
    assert!(folder.body(&p.id).exists());

    change(&store, 8, &mut |_| {});
    let after = &store.read().unwrap().proposals[0];
    assert_eq!(after.state, ProposalState::Stale);
    assert_eq!(after.title, "Intake");
    assert_eq!(
        after.reason.as_deref(),
        Some("It was not applied within 7 days.")
    );
    assert!(!folder.body(&p.id).exists());
}

#[test]
fn ts21_a_decided_proposal_loses_its_body() {
    use ProposalState::*;
    for (state, is_kept) in [
        (Pending, true),
        (Applying, true),
        (Applied, false),
        (Ignored, false),
        (Stale, false),
        (Refused, false),
    ] {
        let folder = Folder::new();
        let store = folder.store();
        let p = seeded(&store);
        change(&store, 0, &mut |chat| {
            chat.conversation.proposals[0].state = state
        });
        assert_eq!(folder.body(&p.id).exists(), is_kept, "{state:?}");
        assert!(store.body(&p.id).is_ok() == is_kept);
    }
}

#[test]
fn ts21_an_orphan_body_is_swept_only_when_the_conversation_is_known() {
    let folder = Folder::new();
    let store = folder.store();
    let p = seeded(&store);
    let orphan = folder.body(&random_ulid());
    std::fs::copy(folder.body(&p.id), &orphan).unwrap();
    std::fs::write(folder.conversation(), "{").unwrap();
    let refused = store.locked(|chat| chat.save(at(0)));
    assert!(matches!(refused, Err(ChatStoreError::Damaged(_))));
    assert!(orphan.exists() && folder.body(&p.id).exists());

    std::fs::remove_file(folder.conversation()).unwrap();
    change(&store, 0, &mut |_| {});
    assert!(!orphan.exists() && !folder.body(&p.id).exists());
}

#[test]
fn ts28_only_the_newest_messages_are_kept_with_their_proposals_and_grants() {
    let folder = Folder::new();
    let store = folder.store();
    let p = seeded(&store);
    let (used, unused, live) = (grant("a", "1"), grant("b", "1"), grant("c", "1"));
    change(&store, 0, &mut |chat| {
        let c = &mut chat.conversation;
        c.messages[0].grants_used = vec![used.id.clone(), unused.id.clone()];
        c.grants = vec![used.clone(), unused.clone(), live.clone()];
        c.grants[0].end(GrantEnd::Changed, at(0));
        c.grants[1].end(GrantEnd::Changed, at(0));
        for i in 0..MAX_MESSAGES {
            c.messages.push(message(&format!("n{i}")));
        }
        c.messages[9].grants_used = vec![used.id.clone()];
    });
    let read = store.read().unwrap();
    assert_eq!(read.messages.len(), MAX_MESSAGES);
    assert_eq!(read.messages[0].id, "n0");
    assert!(read.proposals.is_empty() && !folder.body(&p.id).exists());
    let kept: Vec<&str> = read.grants.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(kept, [used.id.as_str(), live.id.as_str()]);
}

#[test]
fn ts28_the_file_stays_within_its_size() {
    let folder = Folder::new();
    let store = folder.store();
    change(&store, 0, &mut |chat| {
        for i in 0..20 {
            let text = "x".repeat(1024 * 1024);
            chat.conversation.messages.push(Message {
                text,
                ..message(&format!("m{i}"))
            });
        }
    });
    let read = store.read().unwrap();
    assert!((10..20).contains(&read.messages.len()));
    assert_eq!(read.messages.last().unwrap().id, "m19");
}

#[test]
fn ts28_clear_removes_a_damaged_conversation_but_not_a_newer_one() {
    let folder = Folder::new();
    let store = folder.store();
    let p = seeded(&store);
    std::fs::write(folder.conversation(), "{\"schemaVersion\":2}").unwrap();
    assert!(matches!(store.read(), Err(ChatStoreError::Newer)));
    assert!(matches!(store.clear(), Err(ChatStoreError::Newer)));
    assert!(folder.conversation().exists() && folder.body(&p.id).exists());

    for damaged in ["nonsense", "{\"schemaVersion\":1,\"extra\":true}"] {
        std::fs::write(folder.conversation(), damaged).unwrap();
        assert!(matches!(store.read(), Err(ChatStoreError::Damaged(_))));
    }
    store.clear().unwrap();
    assert!(store.read().unwrap().messages.is_empty());
    assert!(!folder.body(&p.id).exists());
    store.clear().unwrap();
}

#[test]
fn one_turn_runs_at_a_time() {
    let folder = Folder::new();
    let (one, two) = (folder.store(), folder.store());
    let turn = one.try_turn().unwrap();
    assert!(turn.is_some());
    assert!(two.try_turn().unwrap().is_none());
    // The conversation can still be read and changed during a turn.
    change(&two, 0, &mut |_| {});
    drop(turn);
    assert!(two.try_turn().unwrap().is_some());
}

#[test]
fn ts26_a_grant_fits_one_item_revision_and_provider() {
    let c = Conversation {
        grants: vec![grant("d1", "r1")],
        ..Conversation::default()
    };
    let fits = |item, revision, provider| {
        c.grant_for(ItemKind::Diagram, Some(item), revision, provider)
            .is_some()
    };
    assert!(fits("d1", "r1", "p"));
    assert!(!fits("d2", "r1", "p") && !fits("d1", "r2", "p") && !fits("d1", "r1", "q"));
    assert!(
        c.grant_for(ItemKind::Component, Some("d1"), "r1", "p")
            .is_none()
    );
}

#[test]
fn ts26_revoking_covers_every_earlier_grant_for_the_item() {
    let mut old = grant("d1", "r1");
    old.end(GrantEnd::Changed, at(0));
    let (new, other) = (grant("d1", "r2"), grant("d2", "r1"));
    let message = |revision: &str| Grant {
        kind: ItemKind::Message,
        item_id: None,
        ..grant("", revision)
    };
    let (one, two) = (message("t1"), message("t2"));
    let mut c = Conversation {
        grants: vec![old, new.clone(), other, one.clone(), two],
        ..Conversation::default()
    };
    assert!(c.revoke(&new.id, at(3)) && c.revoke(&one.id, at(3)));
    assert!(!c.revoke("nothing", at(3)));
    let why: Vec<_> = c.grants.iter().map(|g| g.ended_why).collect();
    let revoked = Some(GrantEnd::Revoked);
    assert_eq!(why, [revoked, revoked, None, revoked, None]);
    // The first end stays on record.
    assert_eq!(c.grants[0].ended_at, Some(stamp(at(0))));
}

#[test]
fn ts28_a_read_works_while_the_file_is_being_replaced() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let folder = Folder::new();
    let store = folder.store();
    let save = || {
        let saved: Result<(), ChatStoreError> = store.locked(|chat| chat.save(at(0)));
        saved.unwrap();
    };
    save();
    let is_done = AtomicBool::new(false);
    std::thread::scope(|threads| {
        for _ in 0..3 {
            threads.spawn(|| {
                while !is_done.load(Ordering::Relaxed) {
                    store.read().unwrap();
                }
            });
        }
        (0..300).for_each(|_| save());
        is_done.store(true, Ordering::Relaxed);
    });
}
