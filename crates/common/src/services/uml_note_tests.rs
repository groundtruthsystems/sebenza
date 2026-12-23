//! `uml` notes in the note service (track `uml_diagram_library_20261222`):
//! TS-14 (the shared scan reads entity codes decoded, on add, replace and
//! retype, and in history withholding) and TS-15 (the 128 KiB cap). The
//! daemon never parses a `uml` body.

use crate::adapters::inbox_store::{InboxStore, NotePatch};
use crate::adapters::projects_registry::ProjectsRegistry;
use crate::domain::note_codec::InboxNote;
use crate::services::inbox_service::{InboxService, InboxServiceError, NoteActor};
use std::sync::atomic::{AtomicUsize, Ordering};

const MINIMAL: &str = include_str!("../../tests/fixtures/bpmn/minimal.bpmn");
const CAP: usize = 128 * 1024;
const CLEAN: &str = "flowchart TB\n  a(\"«action» Review\")\n";

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// A service over a fresh store with one empty item.
fn fixture() -> (InboxService, String) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("sebenza-uml-note-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp base");
    let svc = InboxService::new(
        InboxStore::with_dir(base.join("inbox")),
        ProjectsRegistry::with_file(base.join("projects.json")),
    );
    let id = svc.create("UML item").unwrap().id;
    (svc, id)
}

fn add_as(
    svc: &InboxService,
    id: &str,
    confirmed: bool,
    note_type: &str,
    body: &str,
) -> Result<InboxNote, InboxServiceError> {
    let (_, list_hash) = svc.notes(id).unwrap();
    let actor = NoteActor {
        caller: None,
        confirmed,
    };
    svc.add_note_as(id, &actor, &list_hash, note_type, "Flow", body, None)
        .map(|w| w.note)
}

fn update(
    svc: &InboxService,
    id: &str,
    note: &InboxNote,
    note_type: Option<&str>,
    body: Option<&str>,
) -> Result<InboxNote, InboxServiceError> {
    let patch = NotePatch {
        note_type: note_type.map(str::to_string),
        body: body.map(str::to_string),
        ..Default::default()
    };
    svc.update_note(id, &None, &note.id, &note.hash(), patch)
        .map(|(n, _)| n)
}

fn stored(svc: &InboxService, id: &str) -> Vec<InboxNote> {
    svc.notes(id).unwrap().0
}

fn is_sensitive<T: std::fmt::Debug>(r: Result<T, InboxServiceError>) -> bool {
    matches!(r, Err(InboxServiceError::Sensitive { .. }))
}

/// Bodies whose secret, MRN or birth date only shows as written, only once
/// entity codes are decoded, or inside a property line.
fn sensitive_bodies() -> Vec<(&'static str, String)> {
    let token = format!("ghp_{}", "TEST".repeat(10));
    vec![
        (
            "secret label",
            format!("flowchart TB\n  a(\"«action» {token}\")"),
        ),
        (
            "encoded MRN label",
            "flowchart TB\n  a(\"«action» MRN #35;12345\")".to_string(),
        ),
        (
            "MRN property",
            "flowchart TB\n%% sebenza:element a {\"properties\":[\"mrn: 1234567\"]}".to_string(),
        ),
        (
            "birth date property",
            "flowchart TB\n%% sebenza:element a {\"properties\":[\"dob: 1980-04-02\"]}".to_string(),
        ),
    ]
}

#[test]
fn ts14_a_sensitive_uml_note_is_refused_until_confirmed() {
    for (what, body) in sensitive_bodies() {
        let (svc, id) = fixture();
        let before = stored(&svc, &id);
        assert!(
            is_sensitive(add_as(&svc, &id, false, "uml", &body)),
            "{what}"
        );
        assert_eq!(stored(&svc, &id), before, "{what}: nothing stored");
        let clean = add_as(&svc, &id, false, "uml", CLEAN).unwrap();
        assert!(
            is_sensitive(update(&svc, &id, &clean, None, Some(&body))),
            "{what}: replace"
        );
        let note = add_as(&svc, &id, true, "uml", &body).expect(what);
        assert_eq!(note.body, body, "{what}: stored as written");
    }
}

#[test]
fn ts14_encoded_text_is_found_in_every_text_note_type() {
    let (svc, id) = fixture();
    let refused = add_as(&svc, &id, false, "general", "see\nMRN #35;12345");
    match refused {
        Err(InboxServiceError::Sensitive { findings, .. }) => {
            assert_eq!(findings[0].line, Some(2), "line numbers survive decoding");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn ts14_retyping_to_uml_without_a_body_rescans() {
    let (svc, id) = fixture();
    // Stored before the scan existed: written past the pipeline.
    let legacy = "<!-- sebenza:note id=ll11 type=general title=\"Legacy\" -->\nMRN #35;12345\n";
    svc.store().force_write_body(&id, legacy).unwrap();
    let note = stored(&svc, &id).remove(0);
    assert!(is_sensitive(update(&svc, &id, &note, Some("uml"), None)));
    assert_eq!(stored(&svc, &id)[0].note_type, "general", "not retyped");
}

#[test]
fn ts14_retyping_a_bpmn_note_to_uml_rescans() {
    let (svc, id) = fixture();
    let xml = MINIMAL.replacen("Review request", "MRN #35;12345", 1);
    let note = add_as(&svc, &id, true, "diagram", &xml).unwrap();
    assert!(is_sensitive(update(&svc, &id, &note, Some("uml"), None)));
    let clean = add_as(&svc, &id, false, "diagram", MINIMAL).unwrap();
    let retyped = update(&svc, &id, &clean, Some("uml"), None).expect("clean retype");
    assert_eq!(retyped.note_type, "uml");
    assert_eq!(retyped.body, MINIMAL, "kept byte for byte");
}

#[test]
fn ts14_an_unconfirmed_old_version_is_withheld() {
    let (svc, id) = fixture();
    let legacy = "<!-- sebenza:note id=ll11 type=uml title=\"Legacy\" -->\nMRN #35;12345\n\
<!-- sebenza:note id=cc11 type=uml title=\"Clean\" -->\nflowchart TB\n";
    svc.store().force_write_body(&id, legacy).unwrap();
    for note in stored(&svc, &id) {
        update(&svc, &id, &note, None, Some(CLEAN)).expect("cleanup is never blocked");
        let versions = svc.note_versions(&id, &note.id, None).unwrap().versions;
        assert_eq!(versions[0].withheld, note.id == "ll11", "{}", note.id);
    }
}

#[test]
fn ts15_a_uml_body_is_capped_at_128_kib_in_bytes() {
    let (svc, id) = fixture();
    // Mixed widths, so characters and bytes differ.
    let full = format!("{}{}", "«»".repeat(CAP / 8), "x".repeat(CAP - CAP / 8 * 4));
    assert_eq!(full.len(), CAP);
    let note = add_as(&svc, &id, false, "uml", &full).expect("128 KiB stores");
    assert_eq!(note.body, full);
    let over = format!("{full}x");
    let too_large = |r: Result<InboxNote, InboxServiceError>| {
        matches!(r, Err(InboxServiceError::TooLarge { limit: CAP, .. }))
    };
    assert!(too_large(add_as(&svc, &id, false, "uml", &over)));
    assert!(too_large(update(&svc, &id, &note, None, Some(&over))));
    assert_eq!(stored(&svc, &id).last().unwrap().body, full, "unchanged");
    // Other text notes keep their own limit.
    assert!(matches!(
        add_as(&svc, &id, false, "general", &"x".repeat(CAP)),
        Err(InboxServiceError::TooLarge { .. })
    ));
}

#[test]
fn the_daemon_never_parses_a_uml_body() {
    let (svc, id) = fixture();
    let body = "<!DOCTYPE x>\nnot mermaid at all {{{";
    assert_eq!(add_as(&svc, &id, false, "uml", body).unwrap().body, body);
}
