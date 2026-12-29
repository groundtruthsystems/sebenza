//! The component library at the service level (track
//! `uml_diagram_library_20261222`): TS-26, TS-40 to TS-45, TS-47, TS-48 and
//! TS-49. TS-44 and TS-45 run this test binary again as a second process
//! ([`child_process`]), since the lock must hold between processes.

use crate::adapters::diagram_library_store::{LibraryStore, MAX_COMPONENTS};
use crate::domain::diagram_component::*;
use crate::services::diagram_library::{DiagramLibraryService, LibraryError};
use crate::util::id::random_ulid;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static SEQ: AtomicUsize = AtomicUsize::new(0);

struct Fx {
    svc: DiagramLibraryService,
    base: PathBuf,
}

impl Fx {
    fn new() -> Fx {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("sebenza-library-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        Fx {
            svc: service(&base),
            base,
        }
    }

    fn dir(&self) -> PathBuf {
        self.base.join("diagram-library")
    }

    fn file(&self, id: &str) -> PathBuf {
        self.dir().join(format!("{id}.json"))
    }

    fn json(&self, id: &str) -> Value {
        serde_json::from_slice(&fs::read(self.file(id)).unwrap()).unwrap()
    }

    fn hand_write(&self, id: &str, value: &Value) {
        fs::write(self.file(id), value.to_string()).unwrap();
    }

    fn create(&self, fields: ComponentFields) -> Result<Component, LibraryError> {
        self.svc.create(fields, false)
    }

    /// Every file of the folder, by name, with its bytes.
    fn snapshot(&self) -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<_> = fs::read_dir(self.dir())
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                (name, fs::read(e.path()).unwrap())
            })
            .collect();
        out.sort();
        out
    }
}

fn service(base: &Path) -> DiagramLibraryService {
    DiagramLibraryService::new(LibraryStore::with_dir(base.join("diagram-library")))
}

fn fields(uml_type: &str, name: &str) -> ComponentFields {
    ComponentFields {
        uml_type: uml_type.into(),
        name: name.into(),
        ..Default::default()
    }
}

fn full(name: &str) -> ComponentFields {
    ComponentFields {
        stereotype: "voice".into(),
        description: "The demo PBX.\nTwo lines.".into(),
        tags: vec!["pbx".into(), "voice".into()],
        properties: [("host".to_string(), "pbx.example.invalid".to_string())].into(),
        ..fields("swimlane", name)
    }
}

fn is_name_taken<T>(r: Result<T, LibraryError>, by: &str) -> bool {
    matches!(r, Err(LibraryError::NameTaken(c)) if c.id == by)
}

fn is_stale<T>(r: Result<T, LibraryError>, now: &str) -> bool {
    matches!(r, Err(LibraryError::StaleRevision(c)) if c.revision() == now)
}

// --- Saving, reading, names ---------------------------------------------

#[test]
fn a_component_is_saved_read_changed_and_deleted() {
    let f = Fx::new();
    assert!(f.svc.list().unwrap().components.is_empty(), "no folder yet");
    let saved = f.create(full("Sangoma")).unwrap();
    assert_eq!(f.svc.get(&saved.id).unwrap(), saved);
    assert_eq!(f.json(&saved.id)["schemaVersion"], 1);
    let renamed = ComponentFields {
        name: "Asterisk".into(),
        ..saved.fields.clone()
    };
    let changed = f
        .svc
        .update(&saved.id, &saved.revision(), renamed, false)
        .unwrap();
    assert_eq!(changed.created_at, saved.created_at);
    assert_eq!(
        f.svc.list().unwrap().components,
        std::slice::from_ref(&changed)
    );
    f.svc.delete(&saved.id, &changed.revision()).unwrap();
    assert!(matches!(f.svc.get(&saved.id), Err(LibraryError::NotFound)));
}

#[test]
fn ts26_names_are_unique_per_type_ignoring_case_and_spacing() {
    let f = Fx::new();
    let lane = f.create(fields("swimlane", "Sangoma  PBX")).unwrap();
    assert!(is_name_taken(
        f.create(fields("swimlane", " sangoma pbx ")),
        &lane.id
    ));
    f.create(fields("node", " sangoma pbx ")).expect("as node");
    let other = f.create(fields("swimlane", "Asterisk")).unwrap();
    let rename = fields("swimlane", "SANGOMA PBX");
    assert!(is_name_taken(
        f.svc
            .update(&other.id, &other.revision(), rename.clone(), false),
        &lane.id
    ));
    f.svc
        .update(&lane.id, &lane.revision(), rename, false)
        .expect("a component may recase its own name");
    assert_eq!(f.svc.list().unwrap().components.len(), 3);
}

#[test]
fn ts40_a_stale_update_or_delete_returns_the_current_component() {
    let f = Fx::new();
    let old = f.create(full("Sangoma")).unwrap();
    let mut edit = old.fields.clone();
    edit.description = "Moved".into();
    let now = f
        .svc
        .update(&old.id, &old.revision(), edit.clone(), false)
        .unwrap()
        .revision();
    let before = f.snapshot();
    assert!(is_stale(
        f.svc.update(&old.id, &old.revision(), edit, false),
        &now
    ));
    assert!(is_stale(f.svc.delete(&old.id, &old.revision()), &now));
    assert_eq!(f.snapshot(), before);
}

#[test]
fn ts41_a_hand_edit_makes_an_earlier_revision_stale() {
    let f = Fx::new();
    let saved = f.create(full("Sangoma")).unwrap();
    let mut file = f.json(&saved.id);
    file["properties"]["host"] = json!("edited.example.invalid");
    f.hand_write(&saved.id, &file);
    let before = f.snapshot();
    let now = f.svc.get(&saved.id).unwrap().revision();
    assert!(is_stale(
        f.svc
            .update(&saved.id, &saved.revision(), saved.fields.clone(), false),
        &now
    ));
    assert_eq!(f.snapshot(), before, "the hand edit survives");
}

// --- Files that cannot be used --------------------------------------------

#[test]
fn ts42_unusable_files_are_listed_with_a_reason_and_left_alone() {
    let f = Fx::new();
    let good = f.create(full("Sangoma")).unwrap();
    let base = f.json(&good.id);
    let with = |key: &str, value: Value| {
        let mut v = base.clone();
        v[key] = value;
        v
    };
    // Each file has its own id, except the one that must not match.
    let cases: Vec<(&str, Value)> = vec![
        (
            "over 64 KiB",
            with("description", json!("x".repeat(70_000))),
        ),
        ("too long", with("name", json!("x".repeat(121)))),
        ("too many", with("tags", json!(vec!["a"; 11]))),
        (
            "reserved key",
            with("properties", json!({"__proto__": "x"})),
        ),
        ("unknown", with("colour", json!("red"))),
        ("newer version", with("schemaVersion", json!(2))),
        ("schemaVersion", with("schemaVersion", json!("1"))),
        ("not a UML type", with("umlType", json!("decision"))),
        ("timestamp", with("createdAt", json!("yesterday"))),
        ("does not match", base.clone()),
    ];
    let mut expected = Vec::new();
    for (reason, mut value) in cases {
        let id = random_ulid();
        if reason != "does not match" {
            value["id"] = json!(id);
        }
        f.hand_write(&id, &value);
        expected.push((id, reason));
    }
    for (reason, bytes) in [("not valid JSON", &b"{oops"[..]), ("UTF-8", b"\xff\xfe")] {
        let id = random_ulid();
        fs::write(f.file(&id), bytes).unwrap();
        expected.push((id, reason));
    }
    fs::write(f.dir().join("Sangoma copy.json"), base.to_string()).unwrap();
    expected.push(("Sangoma copy".into(), "file name"));

    let before = f.snapshot();
    let listing = f.svc.list().unwrap();
    assert_eq!(
        listing.components,
        std::slice::from_ref(&good),
        "the good one still works"
    );
    assert_eq!(listing.unreadable.len(), expected.len());
    for (id, reason) in &expected {
        let found = listing.unreadable.iter().find(|u| u.id == *id).unwrap();
        assert!(found.reason.contains(reason), "{reason}: {}", found.reason);
    }
    for (id, _) in expected.iter().filter(|(id, _)| id.len() == 26) {
        let unreadable = |e| matches!(e, Err(LibraryError::Unreadable(_)));
        assert!(unreadable(f.svc.get(id).map(|_| ())));
        assert!(unreadable(f.svc.delete(id, &good.revision())));
        let edit = f.svc.update(id, &good.revision(), full("New"), false);
        assert!(unreadable(edit.map(|_| ())));
    }
    f.create(fields("node", "Another"))
        .expect("saves still work");
    let after = f.snapshot();
    assert!(before.iter().all(|file| after.contains(file)), "unchanged");
}

#[test]
fn ts43_hand_made_duplicate_names_are_flagged_until_renamed() {
    let f = Fx::new();
    let first = f.create(full("Sangoma")).unwrap();
    f.create(fields("node", "Sangoma")).unwrap();
    let copy_id = random_ulid();
    let mut copy = f.json(&first.id);
    copy["id"] = json!(copy_id);
    copy["name"] = json!("SANGOMA");
    f.hand_write(&copy_id, &copy);

    let flagged: Vec<_> = f.svc.list().unwrap().components;
    for c in &flagged {
        assert_eq!(c.duplicate_name, c.fields.uml_type == "swimlane", "{c:?}");
    }
    let second = f.svc.get(&copy_id).unwrap();
    let mut edit = second.fields.clone();
    edit.description = "Same name".into();
    let update = |fields| {
        f.svc
            .update(&copy_id, &second.revision(), fields, false)
            .map(|_| ())
    };
    assert!(is_name_taken(update(edit.clone()), &first.id));
    edit.name = "Sangoma 2".into();
    update(edit).expect("a new name saves");
    let after = f.svc.list().unwrap().components;
    assert!(after.iter().all(|c| !c.duplicate_name));
}

// --- Between processes ------------------------------------------------------

const CHILD_ROLE: &str = "SEBENZA_LIBRARY_TEST_CHILD";
const CHILD_BASE: &str = "SEBENZA_LIBRARY_TEST_BASE";
const CHILD_TARGET: &str = "SEBENZA_LIBRARY_TEST_TARGET";

/// Start this test binary again, running only [`child_process`] as `role`.
fn spawn(role: &str, base: &Path, target: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--nocapture"])
        .arg("services::diagram_library_tests::child_process")
        .env(CHILD_ROLE, role)
        .env(CHILD_BASE, base)
        .env(CHILD_TARGET, target)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn wait_for(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !path.exists() {
        assert!(Instant::now() < deadline, "no {}", path.display());
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Not a test of its own: the second process of TS-44 and TS-45. It does
/// nothing in an ordinary run.
#[test]
fn child_process() {
    let Ok(role) = std::env::var(CHILD_ROLE) else {
        return;
    };
    let base = PathBuf::from(std::env::var(CHILD_BASE).unwrap());
    let target = std::env::var(CHILD_TARGET).unwrap();
    let svc = service(&base);
    let me = std::process::id().to_string();
    let ready = || fs::write(base.join(format!("ready-{me}")), "").unwrap();
    match role.as_str() {
        "create" => {
            ready();
            wait_for(&base.join("go"));
            report(svc.create(fields("swimlane", &target), false));
        }
        "update" => {
            let current = svc.get(&target).unwrap();
            let mut edit = current.fields.clone();
            edit.description = format!("by {me}");
            ready();
            wait_for(&base.join("go"));
            report(svc.update(&target, &current.revision(), edit, false));
        }
        "hold" => {
            let lock = base.join("diagram-library/.lock");
            let lock = fs::OpenOptions::new().write(true).open(lock).unwrap();
            lock.lock().unwrap();
            fs::write(base.join("held"), "").unwrap();
            wait_for(&base.join("release"));
            fs::write(base.join("released"), "").unwrap();
        }
        other => panic!("unknown role {other}"),
    }
}

fn report(result: Result<Component, LibraryError>) {
    println!(
        "\nRESULT={}",
        match result {
            Ok(_) => "won",
            Err(LibraryError::NameTaken(_)) => "name_taken",
            Err(LibraryError::StaleRevision(_)) => "stale_revision",
            Err(e) => panic!("{e}"),
        }
    );
}

/// Run `n` children as `role` at the same moment; their sorted results.
fn race(f: &Fx, role: &str, target: &str, n: usize) -> Vec<String> {
    for entry in fs::read_dir(&f.base).unwrap().flatten() {
        if entry.path().is_file() {
            fs::remove_file(entry.path()).unwrap();
        }
    }
    let children: Vec<Child> = (0..n).map(|_| spawn(role, &f.base, target)).collect();
    for child in &children {
        wait_for(&f.base.join(format!("ready-{}", child.id())));
    }
    fs::write(f.base.join("go"), "").unwrap();
    let mut results: Vec<String> = children
        .into_iter()
        .map(|c| {
            let out = String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap();
            let line = out.lines().find_map(|l| l.strip_prefix("RESULT="));
            line.unwrap_or_else(|| panic!("no result: {out}")).into()
        })
        .collect();
    results.sort();
    results
}

#[test]
fn ts44_racing_processes_leave_one_winner_each() {
    let f = Fx::new();
    let kept = f.create(full("Kept")).unwrap();
    let leftover = f.dir().join(".01ARZ3NDEKTSV4RRFFQ69G5FAV.tmp");
    fs::write(&leftover, "{half").unwrap();
    f.svc.list().unwrap();
    assert!(leftover.exists(), "a read cleans nothing");
    for round in 0..5 {
        let name = format!("Raced {round}");
        assert_eq!(race(&f, "create", &name, 2), ["name_taken", "won"]);
        assert_eq!(race(&f, "update", &kept.id, 2), ["stale_revision", "won"]);
    }
    assert!(!leftover.exists(), "the next write removes it");
    let listing = f.svc.list().unwrap();
    assert_eq!(listing.components.len(), 6);
    assert!(listing.unreadable.is_empty(), "every file parses");
    let names: Vec<String> = f.snapshot().into_iter().map(|(n, _)| n).collect();
    assert_eq!(names.len(), 7, "six components and the lock: {names:?}");
}

#[test]
fn ts45_reads_answer_and_a_write_waits_while_the_lock_is_held() {
    let f = Fx::new();
    let saved = f.create(full("Sangoma")).unwrap();
    let mut holder = spawn("hold", &f.base, "");
    wait_for(&f.base.join("held"));
    let released = f.base.join("released");
    std::thread::scope(|s| {
        let write = s.spawn(|| {
            let result = f.svc.create(fields("node", "Waiting"), false);
            (result.map(|_| ()), released.exists())
        });
        let started = Instant::now();
        assert_eq!(f.svc.list().unwrap().components.len(), 1);
        f.svc.get(&saved.id).unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!write.is_finished(), "the write waits for the lock");
        fs::write(f.base.join("release"), "").unwrap();
        let (result, after_release) = write.join().unwrap();
        result.unwrap();
        assert!(after_release, "it finished only after the release");
    });
    holder.wait().unwrap();
}

// --- Paths and modes ----------------------------------------------------------

#[test]
fn ts47_ids_that_are_not_ulids_never_become_paths() {
    let f = Fx::new();
    f.create(full("Sangoma")).unwrap();
    let outside = f.base.join("sentinel.json");
    fs::write(&outside, "keep").unwrap();
    for id in ["../sentinel", "..", "", ".lock", "/etc/passwd", "01ARZ3"] {
        let invalid = |r| matches!(r, Err(LibraryError::InvalidId));
        assert!(invalid(f.svc.get(id).map(|_| ())), "{id}");
        assert!(invalid(f.svc.delete(id, "x")), "{id}");
        let edit = f.svc.update(id, "x", full("X"), false);
        assert!(invalid(edit.map(|_| ())), "{id}");
    }
    assert_eq!(fs::read(&outside).unwrap(), b"keep");
}

#[test]
fn ts47_symlinks_are_refused_and_nothing_outside_changes() {
    // An entry.
    let f = Fx::new();
    let good = f.create(full("Sangoma")).unwrap();
    let outside = f.base.join("outside.json");
    let id = random_ulid();
    let mut value = f.json(&good.id);
    value["id"] = json!(id);
    fs::write(&outside, value.to_string()).unwrap();
    symlink(&outside, f.file(&id)).unwrap();
    let listing = f.svc.list().unwrap();
    assert_eq!(listing.components.len(), 1);
    assert_eq!(listing.unreadable[0].reason, "is not a regular file");
    assert!(f.svc.delete(&id, &good.revision()).is_err());
    assert_eq!(fs::read(&outside).unwrap(), value.to_string().as_bytes());

    // The lock, dangling: following it would create the target.
    let f = Fx::new();
    let target = f.base.join("lock-target");
    fs::create_dir_all(f.dir()).unwrap();
    symlink(&target, f.dir().join(".lock")).unwrap();
    assert!(matches!(f.create(full("A")), Err(LibraryError::Io(_))));
    assert!(!target.exists());

    // The folder.
    let f = Fx::new();
    let elsewhere = f.base.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    symlink(&elsewhere, f.dir()).unwrap();
    assert!(matches!(f.svc.list(), Err(LibraryError::Io(_))));
    assert!(matches!(f.create(full("A")), Err(LibraryError::Io(_))));
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn ts47_the_folder_and_files_are_private() {
    let f = Fx::new();
    let saved = f.create(full("Sangoma")).unwrap();
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&f.dir()), 0o700);
    assert_eq!(mode(&f.dir().join(".lock")), 0o600);
    f.svc
        .update(&saved.id, &saved.revision(), full("Renamed"), false)
        .unwrap();
    assert_eq!(mode(&f.file(&saved.id)), 0o600);
}

// --- Limits and scanning ----------------------------------------------------------

/// `fields` with one field changed.
fn altered(change: impl FnOnce(&mut ComponentFields)) -> ComponentFields {
    let mut f = full("Limits");
    change(&mut f);
    f
}

fn properties(n: usize, key: usize, value: usize) -> std::collections::BTreeMap<String, String> {
    (0..n)
        .map(|i| (format!("{i:0key$}"), "é".repeat(value)))
        .collect()
}

#[test]
fn ts48_each_limit_is_exact() {
    let f = Fx::new();
    // Two-byte characters, so a limit counted in bytes would refuse these.
    let at_limit = ComponentFields {
        uml_type: "swimlane".into(),
        name: "é".repeat(120),
        stereotype: "é".repeat(40),
        description: "é".repeat(1_000),
        tags: (0..10).map(|i| format!("{i}{}", "é".repeat(39))).collect(),
        properties: properties(20, 40, 200),
    };
    let saved = f.create(at_limit).expect("everything at its limit");
    assert_eq!(f.svc.get(&saved.id).unwrap(), saved, "and it reads back");

    let refused: Vec<(&str, ComponentFields)> = vec![
        ("name", altered(|c| c.name = "x".repeat(121))),
        ("name", altered(|c| c.name = " ".into())),
        ("name", altered(|c| c.name = "two\nlines".into())),
        ("name", altered(|c| c.name = "two\u{2028}lines".into())),
        ("stereotype", altered(|c| c.stereotype = "x".repeat(41))),
        ("stereotype", altered(|c| c.stereotype = "a,b".into())),
        ("stereotype", altered(|c| c.stereotype = "«a»".into())),
        (
            "description",
            altered(|c| c.description = "x".repeat(1_001)),
        ),
        (
            "description",
            altered(|c| c.description = "\u{1b}[2J".into()),
        ),
        (
            "tags",
            altered(|c| c.tags = (0..11).map(|i| i.to_string()).collect()),
        ),
        ("tags", altered(|c| c.tags = vec!["x".repeat(41)])),
        (
            "properties",
            altered(|c| c.properties = properties(21, 2, 1)),
        ),
        (
            "properties",
            altered(|c| c.properties = properties(1, 41, 1)),
        ),
        (
            "properties",
            altered(|c| c.properties = properties(1, 1, 201)),
        ),
    ];
    let before = f.snapshot();
    let expect_invalid = |field: &str, fields: ComponentFields| match f.create(fields) {
        Err(LibraryError::Invalid(e)) => assert_eq!(e.field, field),
        other => panic!("{field}: {other:?}"),
    };
    for (field, fields) in refused {
        expect_invalid(field, fields);
    }
    for key in ["", "a:b", "__proto__", "constructor", "prototype", "a\nb"] {
        expect_invalid(
            "properties",
            altered(|c| c.properties = [(key.to_string(), "v".to_string())].into()),
        );
    }
    for glyph in [
        "initial",
        "final",
        "flow-final",
        "decision",
        "merge",
        "fork",
        "join",
        "note",
        "",
    ] {
        expect_invalid("umlType", altered(|c| c.uml_type = glyph.into()));
    }
    let retyped = altered(|c| c.uml_type = "node".into());
    assert!(matches!(
        f.svc.update(&saved.id, &saved.revision(), retyped, false),
        Err(LibraryError::Invalid(e)) if e.field == "umlType"
    ));
    assert_eq!(f.snapshot(), before, "nothing written");
}

#[test]
fn ts48_the_library_holds_2_000_files() {
    let f = Fx::new();
    let first = f.create(fields("node", "First")).unwrap();
    let mut value = f.json(&first.id);
    for i in 1..MAX_COMPONENTS {
        let id = random_ulid();
        value["id"] = json!(id);
        value["name"] = json!(format!("Node {i}"));
        // An unreadable file takes a place too.
        value["schemaVersion"] = json!(if i == 1 { 9 } else { 1 });
        f.hand_write(&id, &value);
    }
    let refused = f.create(fields("node", "One more"));
    assert!(matches!(refused, Err(LibraryError::Full)));
    let edit = fields("node", "Renamed");
    f.svc
        .update(&first.id, &first.revision(), edit, false)
        .expect("a full library can still be edited");
    let renamed = f.svc.get(&first.id).unwrap();
    f.svc.delete(&first.id, &renamed.revision()).unwrap();
    f.create(fields("node", "One more")).expect("room again");
}

#[test]
fn ts49_sensitive_text_in_any_field_needs_confirming() {
    let f = Fx::new();
    // Fits the shortest field, a 40-character stereotype.
    let secret = "sk-TEST-0000000000000000000000";
    let line = |k: &str, v: &str| [(k.to_string(), v.to_string())].into();
    let cases: Vec<(&str, ComponentFields)> = vec![
        ("name", altered(|c| c.name = secret.into())),
        ("stereotype", altered(|c| c.stereotype = secret.into())),
        (
            "description",
            altered(|c| c.description = format!("a\n{secret}")),
        ),
        (
            "tags",
            altered(|c| c.tags = vec!["a".into(), secret.into()]),
        ),
        ("properties", altered(|c| c.properties = line(secret, "v"))),
        ("properties", altered(|c| c.properties = line("k", secret))),
        (
            "properties",
            altered(|c| c.properties = line("mrn", "1234567")),
        ),
    ];
    for (i, (field, fields)) in cases.into_iter().enumerate() {
        let before = f.svc.list().unwrap();
        match f.create(fields.clone()) {
            Err(LibraryError::Sensitive(hits)) => assert_eq!(hits[0].0, field),
            other => panic!("{i} {field}: {other:?}"),
        }
        assert_eq!(f.svc.list().unwrap(), before, "nothing stored");
        let saved = f.svc.create(fields.clone(), true).expect("confirmed");
        let edit = f.svc.update(&saved.id, &saved.revision(), fields, false);
        assert!(matches!(edit, Err(LibraryError::Sensitive(_))), "{field}");
        f.svc.delete(&saved.id, &saved.revision()).unwrap();
    }
}

#[test]
fn nothing_changes_the_library_while_it_is_held() {
    let fx = Fx::new();
    let saved = fx.create(fields("node", "Server")).unwrap();
    let base = fx.base.clone();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = done.clone();
    let writer = fx
        .svc
        .held(|library| {
            assert_eq!(library.components, std::slice::from_ref(&saved));
            let writer = std::thread::spawn(move || {
                service(&base)
                    .create(fields("node", "Other"), false)
                    .unwrap();
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
            });
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert!(!done.load(std::sync::atomic::Ordering::SeqCst));
            writer
        })
        .unwrap();
    writer.join().unwrap();
    assert_eq!(fx.svc.list().unwrap().components.len(), 2);
}
