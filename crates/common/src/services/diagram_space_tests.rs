//! The shared diagrams at the service level (track
//! `shared_diagram_space_20261223`): TS-01, TS-03, TS-05, TS-06, TS-09,
//! TS-10, TS-11, TS-40, TS-42 and the TS-45 timing.

use crate::adapters::diagram_space_store::{DiagramStore, DiagramSummary, MAX_DIAGRAMS};
use crate::domain::shared_diagram::*;
use crate::services::diagram_space::{DiagramSpaceError, DiagramSpaceService};
use crate::util::id::random_ulid;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static SEQ: AtomicUsize = AtomicUsize::new(0);
const UML: &str = "flowchart LR\n  a[Parcel] --> b[Van]\n";
const BPMN: &str = include_str!("../../tests/fixtures/bpmn/minimal.bpmn");
const SECRET: &str = "sk-TEST-0000000000000000000000";

struct Fx {
    svc: DiagramSpaceService,
    base: PathBuf,
}

impl Fx {
    fn new() -> Fx {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("sebenza-space-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let store = DiagramStore::with_dir(base.join("diagrams"));
        Fx {
            svc: DiagramSpaceService::new(store),
            base,
        }
    }

    fn dir(&self) -> PathBuf {
        self.base.join("diagrams")
    }

    fn file(&self, id: &str) -> PathBuf {
        self.dir().join(format!("{id}.json"))
    }

    fn create(&self, fields: DiagramFields) -> Result<SharedDiagram, DiagramSpaceError> {
        self.svc.create(fields, false).map(|s| s.diagram)
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn uml(title: &str) -> DiagramFields {
    DiagramFields {
        diagram_type: "uml".into(),
        title: title.into(),
        description: "How parcels move.\nTwo lines.".into(),
        tags: vec!["dispatch".into()],
        body: UML.into(),
    }
}

fn bpmn(title: &str) -> DiagramFields {
    DiagramFields {
        diagram_type: "diagram".into(),
        body: BPMN.into(),
        ..uml(title)
    }
}

fn valid_file(id: &str) -> Value {
    json!({
        "schemaVersion": 1, "id": id, "type": "uml", "title": "Dispatch", "body": UML,
        "createdAt": "2026-12-23T10:00:00Z", "updatedAt": "2026-12-23T10:00:00Z",
    })
}

#[test]
fn ts01_both_types_are_saved_listed_without_a_body_and_read_back_whole() {
    let f = Fx::new();
    assert!(f.svc.list().unwrap().entries.is_empty(), "no folder yet");
    let saved = [
        f.create(uml("Dispatch")).unwrap(),
        f.create(bpmn("Returns")).unwrap(),
    ];
    let mut expected: Vec<DiagramSummary> = saved.iter().cloned().map(Into::into).collect();
    expected.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(f.svc.list().unwrap().entries, expected);
    for d in saved {
        assert_eq!(f.svc.get(&d.id).unwrap(), d);
    }
    let twins = [
        f.create(uml("Same")).unwrap(),
        f.create(uml("Same")).unwrap(),
    ];
    assert_ne!(twins[0].id, twins[1].id, "titles may repeat");
}

#[test]
fn ts10_ts11_only_the_current_revision_changes_or_deletes_a_diagram() {
    for (first, second) in [
        (uml("Dispatch"), uml("Routes")),
        (bpmn("Dispatch"), bpmn("Routes")),
    ] {
        let f = Fx::new();
        let old = f.create(first.clone()).unwrap();
        let new = f
            .svc
            .update(&old.id, &old.revision(), second.clone(), false);
        let new = new.unwrap().diagram;
        assert_eq!((&new.id, &new.created_at), (&old.id, &old.created_at));
        assert_eq!(new.fields.title, "Routes");
        assert_ne!(new.revision(), old.revision());

        let now_at = |e: DiagramSpaceError| match e {
            DiagramSpaceError::StaleRevision(d) => d.revision(),
            other => panic!("{other}"),
        };
        let stale = f.svc.update(&old.id, &old.revision(), first, false);
        assert_eq!(now_at(stale.unwrap_err()), new.revision());
        let stale = f.svc.delete(&old.id, &old.revision());
        assert_eq!(now_at(stale.unwrap_err()), new.revision());

        let swapped = DiagramFields {
            diagram_type: if second.diagram_type == "uml" {
                "diagram"
            } else {
                "uml"
            }
            .into(),
            ..second
        };
        let retyped = f.svc.update(&new.id, &new.revision(), swapped, false);
        assert!(matches!(retyped, Err(DiagramSpaceError::Invalid(e)) if e.field == "type"));
        assert_eq!(f.svc.get(&new.id).unwrap(), new, "nothing changed");

        f.svc.delete(&new.id, &new.revision()).unwrap();
        let gone = f.svc.delete(&new.id, &new.revision());
        assert!(matches!(gone, Err(DiagramSpaceError::NotFound)));
    }
}

#[test]
fn ts03_sensitive_text_in_any_field_is_named_and_kept_only_when_confirmed() {
    let f = Fx::new();
    let secret = SECRET.to_string();
    let everywhere = DiagramFields {
        title: secret.clone(),
        description: secret.clone(),
        tags: vec![secret.clone()],
        body: format!("{UML}  %% {secret}\n"),
        ..uml("")
    };
    let named = |e: DiagramSpaceError| match e {
        DiagramSpaceError::Sensitive(hits) => {
            let mut fields: Vec<_> = hits.into_iter().map(|(field, _)| field).collect();
            fields.dedup();
            fields
        }
        other => panic!("{other}"),
    };
    let refused = f.svc.create(everywhere.clone(), false).unwrap_err();
    assert_eq!(named(refused), ["body", "title", "description", "tags"]);
    // An entity-encoded body, and one inside BPMN.
    let encoded = DiagramFields {
        body: "flowchart LR\n  a[\"MRN #35;12345678\"]\n".into(),
        ..uml("Coded")
    };
    assert_eq!(named(f.svc.create(encoded, false).unwrap_err()), ["body"]);
    assert!(!f.dir().exists(), "nothing was written");

    let kept = f.svc.create(everywhere.clone(), true).unwrap();
    assert!(kept.confirmed.iter().any(|(field, _)| *field == "tags"));
    let again = f.svc.update(
        &kept.diagram.id,
        &kept.diagram.revision(),
        everywhere,
        false,
    );
    assert!(
        matches!(again, Err(DiagramSpaceError::Sensitive(_))),
        "asks again"
    );
}

#[test]
fn ts04_invalid_bpmn_is_refused_with_its_code() {
    let f = Fx::new();
    let broken = DiagramFields {
        body: "<not-bpmn/>".into(),
        ..bpmn("Broken")
    };
    let refused = f.svc.create(broken, false).unwrap_err();
    assert!(matches!(refused, DiagramSpaceError::Rejected(r) if r.code() == "schema_invalid"));
    assert!(!f.dir().exists());
}

#[test]
fn ts05_each_field_passes_at_its_limit_and_is_refused_over_it() {
    let f = Fx::new();
    let body = |n: usize| format!("{UML}{}", "x".repeat(n - UML.len()));
    let at_limit = DiagramFields {
        title: "é".repeat(120),
        description: "d".repeat(1_000),
        tags: (0..10).map(|i| format!("{i}{}", "t".repeat(39))).collect(),
        body: body(MAX_BODY_BYTES),
        ..uml("")
    };
    let saved = f.create(at_limit.clone()).unwrap();
    assert_eq!(f.svc.get(&saved.id).unwrap(), saved);
    // The most a body can grow when escaped still fits a file.
    let escaped = DiagramFields {
        body: format!("a{}", "\"".repeat(MAX_BODY_BYTES - 1)),
        ..at_limit.clone()
    };
    let saved = f.create(escaped).unwrap();
    assert_eq!(f.svc.get(&saved.id).unwrap(), saved);

    let over = DiagramFields {
        body: body(MAX_BODY_BYTES + 1),
        ..at_limit.clone()
    };
    assert!(matches!(f.create(over), Err(DiagramSpaceError::TooLarge)));
    let change = |edit: fn(&mut DiagramFields)| {
        let mut fields = at_limit.clone();
        edit(&mut fields);
        fields
    };
    for (field, fields) in [
        ("type", change(|d| d.diagram_type = "general".into())),
        ("title", change(|d| d.title.push('x'))),
        ("title", change(|d| d.title = " ".into())),
        ("title", change(|d| d.title = "two\nlines".into())),
        ("description", change(|d| d.description.push('x'))),
        (
            "description",
            change(|d| d.description = "\u{1b}[2J".into()),
        ),
        ("tags", change(|d| d.tags.push("eleventh".into()))),
        ("tags", change(|d| d.tags[0].push('x'))),
        ("body", change(|d| d.body = " \n".into())),
        ("body", change(|d| d.body = "flowchart LR\u{1b}".into())),
    ] {
        match f.create(fields) {
            Err(DiagramSpaceError::Invalid(e)) => assert_eq!(e.field, field),
            other => panic!("{field}: {other:?}"),
        }
    }
}

#[test]
fn ts05_text_is_cleaned_before_it_is_stored() {
    let f = Fx::new();
    let saved = f
        .create(DiagramFields {
            title: "  Dispatch ".into(),
            tags: vec![" Van".into(), "van".into(), " ".into()],
            body: "flowchart LR\r\n  a --> b\r".into(),
            ..uml("")
        })
        .unwrap();
    assert_eq!(saved.fields.title, "Dispatch");
    assert_eq!(saved.fields.tags, ["Van"]);
    assert_eq!(saved.fields.body, "flowchart LR\n  a --> b\n");
}

#[test]
fn ts06_a_full_space_refuses_only_new_diagrams() {
    let f = Fx::new();
    let saved = f.create(uml("Kept")).unwrap();
    for _ in 1..MAX_DIAGRAMS {
        fs::write(f.file(&random_ulid()), "{}").unwrap();
    }
    assert!(matches!(
        f.create(uml("More")),
        Err(DiagramSpaceError::Full)
    ));
    let edit = f
        .svc
        .update(&saved.id, &saved.revision(), uml("Edited"), false);
    let edited = edit.unwrap().diagram;
    f.svc.delete(&edited.id, &edited.revision()).unwrap();
    f.create(uml("Fits again")).unwrap();
}

#[test]
fn ts09_unusable_files_are_listed_with_a_reason_and_left_alone() {
    let f = Fx::new();
    let good = f.create(uml("Good")).unwrap();
    let with = |key: &'static str, value: Value| {
        move |id: &str| {
            let mut file = valid_file(id);
            file[key] = value.clone();
            file.to_string().into_bytes()
        }
    };
    type Make = Box<dyn Fn(&str) -> Vec<u8>>;
    let cases: Vec<(&str, Make)> = vec![
        ("is not valid JSON", Box::new(|_| b"{half".to_vec())),
        ("is not UTF-8 text", Box::new(|_| vec![0xff])),
        (
            "is over 264 KiB",
            Box::new(|_| vec![b' '; MAX_FILE_BYTES + 1]),
        ),
        ("newer version", Box::new(with("schemaVersion", json!(2)))),
        (
            "no supported schemaVersion",
            Box::new(with("schemaVersion", json!("1"))),
        ),
        (
            "missing, unknown or wrong",
            Box::new(with("owner", json!("PRIVATE"))),
        ),
        ("does not match", Box::new(with("id", json!("PRIVATE")))),
        ("not a date", Box::new(with("updatedAt", json!("PRIVATE")))),
        (
            "breaks a rule: title",
            Box::new(with("title", json!("PRIVATE\n"))),
        ),
    ];
    for (reason, make) in cases {
        let id = random_ulid();
        let bytes = make(&id);
        fs::write(f.file(&id), &bytes).unwrap();
        let listing = f.svc.list().unwrap();
        assert_eq!(listing.entries.len(), 1, "the good one still lists");
        let told = &listing.unreadable[0].reason;
        assert!(told.contains(reason), "{reason}: {told}");
        assert!(!told.contains("PRIVATE"), "{told}");
        let unusable = |e| matches!(e, Err(DiagramSpaceError::Unreadable(_)));
        assert!(unusable(f.svc.get(&id).map(|_| ())));
        assert!(unusable(f.svc.delete(&id, "x")));
        assert!(unusable(
            f.svc.update(&id, "x", uml("X"), false).map(|_| ())
        ));
        assert_eq!(fs::read(f.file(&id)).unwrap(), bytes, "left alone");
        fs::remove_file(f.file(&id)).unwrap();
    }
    f.svc.get(&good.id).unwrap();
}

#[test]
fn ts40_symlinks_are_refused_for_reads_and_writes() {
    let f = Fx::new();
    f.create(uml("Real")).unwrap();
    let outside = f.base.join("outside.json");
    let id = random_ulid();
    fs::write(&outside, valid_file(&id).to_string()).unwrap();
    symlink(&outside, f.file(&id)).unwrap();
    let listing = f.svc.list().unwrap();
    assert_eq!(listing.unreadable[0].reason, "is not a regular file");
    assert!(matches!(
        f.svc.get(&id),
        Err(DiagramSpaceError::Unreadable(_))
    ));

    // The whole folder, on a list, a read by id and a write.
    let elsewhere = f.base.join("elsewhere");
    fs::rename(f.dir(), &elsewhere).unwrap();
    symlink(&elsewhere, f.dir()).unwrap();
    let real = fs::read_dir(&elsewhere)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().replace(".json", ""))
        .find(|n| n.len() == 26 && *n != id)
        .unwrap();
    let before = fs::read_dir(&elsewhere).unwrap().count();
    let io = |e| matches!(e, Err(DiagramSpaceError::Io(_)));
    assert!(io(f.svc.list().map(|_| ())));
    assert!(io(f.svc.get(&real).map(|_| ())));
    assert!(io(f.create(uml("X")).map(|_| ())));
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), before);
}

#[test]
fn ts40_the_folder_and_files_are_private() {
    let f = Fx::new();
    let saved = f.create(uml("Dispatch")).unwrap();
    let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(f.dir()), 0o700);
    assert_eq!(mode(f.file(&saved.id)), 0o600);
}

#[test]
fn ts39_ids_that_are_not_ulids_never_become_paths() {
    let f = Fx::new();
    for id in ["../sentinel", "..", "", ".lock", "/etc/passwd", "01ARZ3"] {
        let invalid = |e| matches!(e, Err(DiagramSpaceError::InvalidId));
        assert!(invalid(f.svc.get(id).map(|_| ())), "{id}");
        assert!(invalid(f.svc.delete(id, "x")), "{id}");
        assert!(
            invalid(f.svc.update(id, "x", uml("X"), false).map(|_| ())),
            "{id}"
        );
    }
}

#[test]
fn ts42_reads_answer_and_a_write_waits_while_the_lock_is_held() {
    let f = Fx::new();
    let saved = f.create(uml("Dispatch")).unwrap();
    // A separate open file, as another process would hold.
    let lock = fs::File::options()
        .write(true)
        .open(f.dir().join(".lock"))
        .unwrap();
    lock.lock().unwrap();
    std::thread::scope(|s| {
        let write = s.spawn(|| f.create(uml("Waiting")).map(|_| ()));
        let started = Instant::now();
        f.svc.get(&saved.id).unwrap();
        assert_eq!(f.svc.list().unwrap().entries.len(), 1);
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!write.is_finished(), "the write waits");
        lock.unlock().unwrap();
        write.join().unwrap().unwrap();
    });
}

#[test]
fn ts42_one_of_two_racing_updates_wins() {
    let f = Fx::new();
    let mut current = f.create(uml("Dispatch")).unwrap();
    for round in 0..10 {
        let revision = current.revision();
        let edit = |who: &str| {
            let fields = uml(&format!("{who} {round}"));
            f.svc.update(&current.id, &revision, fields, false).is_ok()
        };
        let (a, b) = std::thread::scope(|s| {
            let (a, b) = (s.spawn(|| edit("A")), s.spawn(|| edit("B")));
            (a.join().unwrap(), b.join().unwrap())
        });
        assert!(a != b, "exactly one wins");
        current = f.svc.get(&current.id).unwrap();
    }
}

// Run by hand and record the time:
// `cargo test -p common --release ts45 -- --ignored --nocapture`.
#[test]
#[ignore = "TS-45 timing: report only, never gates CI"]
fn ts45_listing_500_maximum_size_diagrams() {
    let f = Fx::new();
    let body = format!("a{}", "\"".repeat(MAX_BODY_BYTES - 1));
    for i in 0..MAX_DIAGRAMS {
        let fields = DiagramFields {
            body: body.clone(),
            ..uml(&format!("Dispatch {i}"))
        };
        f.create(fields).unwrap();
    }
    f.svc.list().unwrap();
    for _ in 0..3 {
        let started = Instant::now();
        assert_eq!(f.svc.list().unwrap().entries.len(), MAX_DIAGRAMS);
        eprintln!("TS-45 listing: {} ms", started.elapsed().as_millis());
    }
}

#[test]
fn a_diagram_can_be_created_once_under_a_given_id() {
    let fx = Fx::new();
    let id = crate::util::id::random_ulid();
    let create = |id: &str, title: &str| fx.svc.create_with_id(id, uml(title), false);
    let saved = create(&id, "First").unwrap().diagram;
    assert_eq!(saved.id, id);
    let taken = create(&id, "Second");
    assert!(matches!(taken, Err(DiagramSpaceError::StaleRevision(now)) if *now == saved));
    assert!(matches!(
        create("../x", "Out"),
        Err(DiagramSpaceError::InvalidId)
    ));
    std::fs::write(fx.file(&id), "{").unwrap();
    assert!(matches!(
        create(&id, "Third"),
        Err(DiagramSpaceError::Unreadable(_))
    ));
    assert_eq!(fx.svc.ids().unwrap(), [id]);
}
