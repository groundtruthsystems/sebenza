//! Brief admission in the note write transaction (track
//! `bpmn_diagram_notes_20261210`, phase 6): TS-12, TS-13, TS-14, TS-19,
//! TS-20, TS-23 (replace vs add), TS-65 (admit once), TS-69 (construction)
//! and TS-74 at the service level, against a fake [`BriefContext`] with small
//! synthetic budgets. The server's real context is tested in
//! `sebenza-server`'s `solution::brief_tests`.

use crate::adapters::inbox_store::{InboxStore, NotePatch};
use crate::adapters::projects_registry::ProjectsRegistry;
use crate::domain::factory::{RoleBudget, Tokenizer};
use crate::domain::model::InboxDraftView;
use crate::domain::note_codec::{InboxNote, MAX_TITLE_CHARS, render_notes};
use crate::services::brief::{BriefContext, BriefRole, FixedParts, render_brief};
use crate::services::inbox_service::{InboxService, InboxServiceError, NoteActor};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};

const MINIMAL: &str = include_str!("../../tests/fixtures/bpmn/minimal.bpmn");
const MAX_OUTPUT: u64 = 1_000;
/// The findings slot of the fake context, counted on every admission.
const RESERVE: u64 = 4_096;

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// One role with an adjustable window and prompt byte limit; fixed head
/// and tail.
struct FakeBriefs {
    window: Mutex<u64>,
    max_bytes: Mutex<Option<u64>>,
}

impl FakeBriefs {
    fn fixed() -> FixedParts {
        FixedParts {
            head: "ROLE: solution-reviewer\n\n".into(),
            tail: "\nReview round 1 of 3.".into(),
            reserve: RESERVE,
            slot: RESERVE,
        }
    }

    fn set_window(&self, window: u64) {
        *self.window.lock().unwrap() = window;
    }
}

impl BriefContext for FakeBriefs {
    fn roles(&self, _item: &str) -> Result<Vec<BriefRole>, String> {
        Ok(vec![BriefRole {
            role: "solution-reviewer".into(),
            budget: RoleBudget {
                context_window: *self.window.lock().unwrap(),
                max_output: MAX_OUTPUT,
                tokenizer: Tokenizer::Bytes,
            },
            counter: None,
            max_prompt_bytes: *self.max_bytes.lock().unwrap(),
        }])
    }

    fn fixed_parts(&self, _item: &str, _role: &str) -> Result<FixedParts, String> {
        Ok(Self::fixed())
    }
}

struct Fx {
    svc: Arc<InboxService>,
    briefs: Arc<FakeBriefs>,
    base: PathBuf,
}

fn fixture() -> Fx {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("sebenza-admission-{}-{}", std::process::id(), n));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp base");
    let briefs = Arc::new(FakeBriefs {
        window: Mutex::new(u64::MAX / 2),
        max_bytes: Mutex::new(None),
    });
    let svc = InboxService::for_roles(
        InboxStore::with_dir(base.join("inbox")),
        ProjectsRegistry::with_file(base.join("projects.json")),
        Some(briefs.clone()),
    )
    .expect("a context was given");
    Fx {
        svc: Arc::new(svc),
        briefs,
        base,
    }
}

/// Tokens of the brief the fake role would receive with `notes`.
fn tokens(notes: &[InboxNote]) -> u64 {
    render_brief(&FakeBriefs::fixed(), notes).len() as u64 + RESERVE
}

/// The window at which `notes` fit with no byte to spare.
fn exact(notes: &[InboxNote]) -> u64 {
    tokens(notes) + MAX_OUTPUT
}

fn operator() -> NoteActor {
    NoteActor::default()
}

fn notes(f: &Fx, id: &str) -> Vec<InboxNote> {
    f.svc.notes(id).unwrap().0
}

fn note(f: &Fx, id: &str, nid: &str) -> InboxNote {
    notes(f, id).into_iter().find(|n| n.id == nid).unwrap()
}

fn text(nid: &str, title: &str, body: &str) -> InboxNote {
    InboxNote {
        id: nid.into(),
        note_type: "general".into(),
        title: title.into(),
        body: body.into(),
    }
}

/// The notes an add of `n` would leave (new ids are 8 characters).
fn with_added(f: &Fx, id: &str, n: InboxNote) -> Vec<InboxNote> {
    let mut all = notes(f, id);
    all.push(InboxNote {
        id: "zzzz9999".into(),
        ..n
    });
    all
}

fn with_replaced(f: &Fx, id: &str, nid: &str, body: &str) -> Vec<InboxNote> {
    notes(f, id)
        .into_iter()
        .map(|n| match n.id == nid {
            true => InboxNote {
                body: body.into(),
                ..n
            },
            false => n,
        })
        .collect()
}

fn add(
    f: &Fx,
    id: &str,
    note_type: &str,
    title: &str,
    body: &str,
) -> Result<InboxNote, InboxServiceError> {
    let (_, lh) = f.svc.notes(id).unwrap();
    f.svc
        .add_note_as(id, &operator(), &lh, note_type, title, body, None)
        .map(|w| w.note)
}

fn replace(f: &Fx, id: &str, nid: &str, body: &str) -> Result<InboxNote, InboxServiceError> {
    let current = note(f, id, nid);
    f.svc
        .update_note_as(
            id,
            &operator(),
            nid,
            &current.hash(),
            NotePatch {
                body: Some(body.into()),
                ..Default::default()
            },
        )
        .map(|w| w.note)
}

fn item(f: &Fx) -> String {
    f.svc.create("Admission").unwrap().id
}

fn files(f: &Fx, id: &str) -> (Vec<u8>, Vec<u8>) {
    let dir = f.base.join("inbox");
    (
        std::fs::read(dir.join(format!("{id}.md"))).unwrap_or_default(),
        std::fs::read(dir.join(format!("{id}.events.jsonl"))).unwrap_or_default(),
    )
}

fn draft_body(f: &Fx, id: &str) -> String {
    match f.svc.get(id).unwrap().0 {
        InboxDraftView::Parsed(d) => d.body,
        InboxDraftView::Raw { .. } => panic!("parsed"),
    }
}

fn body_hash(f: &Fx, id: &str) -> String {
    crate::domain::model::FileRevision::of_body(&draft_body(f, id)).body_hash
}

fn over_budget(r: Result<impl std::fmt::Debug, InboxServiceError>) -> String {
    match r {
        Err(InboxServiceError::BudgetExceeded(e)) => {
            assert_eq!(e.code(), "item_budget_exceeded");
            e.role.clone()
        }
        other => panic!("expected item_budget_exceeded, got {other:?}"),
    }
}

/// A valid diagram `pad` bytes longer than the minimal one.
fn diagram(pad: usize) -> String {
    let comment = format!("<!--{}-->", "p".repeat(pad.saturating_sub(7)));
    MINIMAL.replacen(
        "</bpmn:definitions>",
        &format!("{comment}</bpmn:definitions>"),
        1,
    )
}

fn version_events(f: &Fx, id: &str) -> usize {
    String::from_utf8_lossy(&files(f, id).1)
        .lines()
        .filter(|l| l.contains("\"note_version\""))
        .count()
}

// --- TS-69 (construction) -------------------------------------------------

#[test]
fn ts69_a_service_for_roles_needs_a_brief_context() {
    let base = Path::new("/nonexistent-sebenza-admission");
    let err = InboxService::for_roles(
        InboxStore::with_dir(base.join("inbox")),
        ProjectsRegistry::with_file(base.join("projects.json")),
        None,
    )
    .err()
    .expect("no context is a construction error");
    assert!(matches!(err, InboxServiceError::NoBriefContext), "{err:?}");
}

// --- TS-12 ------------------------------------------------------------------

#[test]
fn ts12_a_brief_exactly_at_the_budget_is_admitted_and_one_byte_more_is_not() {
    let f = fixture();
    let id = item(&f);
    let body = "b".repeat(300);
    f.briefs
        .set_window(exact(&with_added(&f, &id, text("", "Fits", &body))));
    add(&f, &id, "general", "Fits", &body).expect("exactly at the budget");

    let id = item(&f);
    f.briefs
        .set_window(exact(&with_added(&f, &id, text("", "Fits", &body))));
    let before = files(&f, &id);
    let role = over_budget(add(&f, &id, "general", "Fits", &format!("{body}b")));
    assert_eq!(role, "solution-reviewer");
    assert_eq!(files(&f, &id), before, "draft and events byte-equal");
}

#[test]
fn ts12_a_diagram_replace_is_exact_too() {
    let f = fixture();
    let id = item(&f);
    let d = add(&f, &id, "diagram", "Flow", &diagram(10)).unwrap();
    let grown = diagram(200);
    f.briefs
        .set_window(exact(&with_replaced(&f, &id, &d.id, &grown)));
    let before = files(&f, &id);
    over_budget(replace(&f, &id, &d.id, &diagram(201)));
    assert_eq!(files(&f, &id), before);
    replace(&f, &id, &d.id, &grown).expect("exactly at the budget");
}

// --- TS-13 ------------------------------------------------------------------

#[test]
fn ts13_a_replace_counts_without_the_old_body_and_an_add_does_not() {
    let f = fixture();
    let id = item(&f);
    let old = add(&f, &id, "general", "Spec", &"o".repeat(2_000)).unwrap();
    let new_body = "n".repeat(2_100);
    f.briefs
        .set_window(exact(&with_replaced(&f, &id, &old.id, &new_body)));
    let before = files(&f, &id);
    over_budget(add(&f, &id, "general", "Spec", &new_body));
    assert_eq!(files(&f, &id), before);
    replace(&f, &id, &old.id, &new_body).expect("fits in place of the old body");
}

// --- TS-14 ------------------------------------------------------------------

// Two growing edits that each fit alone but not together. Writer A's
// admission hook starts writer B and waits until B is either blocked behind
// A or finished; exactly one may commit, whatever the scheduling.
#[test]
fn ts14_concurrent_writes_that_fit_alone_but_not_together_commit_once() {
    let f = fixture();
    let id = item(&f);
    let a = add(&f, &id, "general", "A", &"a".repeat(500)).unwrap();
    let b = add(&f, &id, "general", "B", &"b".repeat(500)).unwrap();
    let grow = 100;
    f.briefs.set_window(exact(&with_replaced(
        &f,
        &id,
        &a.id,
        &"a".repeat(500 + grow),
    )));
    assert_eq!(
        tokens(&with_replaced(&f, &id, &b.id, &"b".repeat(500 + grow))),
        tokens(&with_replaced(&f, &id, &a.id, &"a".repeat(500 + grow))),
        "each fits alone"
    );
    let events_before = version_events(&f, &id);

    let (signal_tx, signal_rx) = mpsc::channel::<&'static str>();
    let (result_tx, result_rx) = mpsc::channel();
    let waiting = signal_tx.clone();
    f.svc.admission_hooks().on_gate_wait(move || {
        let _ = waiting.send("waiting");
    });
    let svc = f.svc.clone();
    let (item_id, b_id, b_hash) = (id.clone(), b.id.clone(), b.hash());
    f.svc.admission_hooks().on_admitted(move || {
        let done = signal_tx.clone();
        std::thread::spawn(move || {
            let r = svc.update_note_as(
                &item_id,
                &NoteActor::default(),
                &b_id,
                &b_hash,
                NotePatch {
                    body: Some("b".repeat(500 + grow)),
                    ..Default::default()
                },
            );
            let _ = result_tx.send(r.map(|w| w.note));
            let _ = done.send("done");
        });
        // B is behind A's gate, or (without one) has already committed.
        let _ = signal_rx.recv();
    });

    replace(&f, &id, &a.id, &"a".repeat(500 + grow)).expect("A commits");
    let b_result = result_rx.recv().expect("B finished");
    over_budget(b_result);
    assert_eq!(note(&f, &id, &a.id).body.len(), 500 + grow);
    assert_eq!(note(&f, &id, &b.id).body.len(), 500, "B changed nothing");
    assert_eq!(version_events(&f, &id), events_before + 1, "one commit");
}

// --- TS-19 ------------------------------------------------------------------

#[test]
fn ts19_a_text_note_added_or_grown_past_the_budget_is_refused() {
    let f = fixture();
    let id = item(&f);
    let n = add(&f, &id, "general", "Grows", "small").unwrap();
    f.briefs
        .set_window(tokens(&notes(&f, &id)) + MAX_OUTPUT + 10);
    let before = files(&f, &id);
    over_budget(add(&f, &id, "general", "More", &"m".repeat(50)));
    over_budget(replace(&f, &id, &n.id, &"g".repeat(50)));
    assert_eq!(files(&f, &id), before);
    replace(&f, &id, &n.id, "small and 5").expect("within the 10 spare bytes");
}

#[test]
fn ts19_the_16_kib_text_cap_is_unchanged_and_comes_first() {
    let f = fixture();
    let id = item(&f);
    f.briefs.set_window(1);
    let over_cap = "x".repeat(16 * 1024 + 1);
    match add(&f, &id, "general", "Huge", &over_cap) {
        Err(InboxServiceError::TooLarge {
            field: "body",
            limit,
        }) => assert_eq!(limit, 16 * 1024),
        other => panic!("expected the existing cap error, got {other:?}"),
    }
}

// --- TS-20 (Q3) ---------------------------------------------------------------

#[test]
fn ts20_an_over_budget_item_may_shrink_keep_size_delete_and_reorder() {
    let f = fixture();
    let id = item(&f);
    let a = add(&f, &id, "general", "A", &"a".repeat(1_000)).unwrap();
    let b = add(&f, &id, "general", "B", &"b".repeat(1_000)).unwrap();
    let c = add(&f, &id, "general", "C", "c").unwrap();
    f.briefs
        .set_window(tokens(&notes(&f, &id)) + MAX_OUTPUT - 500);
    replace(&f, &id, &a.id, &"a".repeat(900)).expect("a shrinking edit");
    replace(&f, &id, &a.id, &"z".repeat(900)).expect("a same-size edit");
    let (_, lh) = f.svc.notes(&id).unwrap();
    let order: Vec<String> = notes(&f, &id).iter().rev().map(|n| n.id.clone()).collect();
    f.svc
        .reorder_notes(&id, &None, &order, &lh)
        .expect("a reorder");
    let (_, lh) = f.svc.notes(&id).unwrap();
    f.svc.delete_note(&id, &None, &c.id, &lh).expect("a delete");
    let before = files(&f, &id);
    over_budget(replace(&f, &id, &b.id, &"b".repeat(1_001)));
    assert_eq!(files(&f, &id), before);
}

// --- TS-65 (admit once) and save_body -----------------------------------------

#[test]
fn ts65_a_whole_body_save_is_admitted_once_against_the_final_set() {
    let f = fixture();
    let id = item(&f);
    add(&f, &id, "general", "Text", "one").unwrap();
    let d = add(&f, &id, "diagram", "Flow", &diagram(10)).unwrap();
    let mut changed = notes(&f, &id);
    for n in changed.iter_mut() {
        if n.id == d.id {
            n.body = diagram(40);
        } else if n.title == "Text" {
            n.body = "two".into();
        }
    }
    let admitted = f.svc.admission_hooks().admissions();
    f.svc
        .save_body_as(
            &id,
            &operator(),
            &body_hash(&f, &id),
            &render_notes(&changed),
        )
        .expect("save");
    assert_eq!(
        f.svc.admission_hooks().admissions(),
        admitted + 1,
        "admit once"
    );

    // Over budget: the whole save is refused and nothing is written.
    f.briefs.set_window(tokens(&notes(&f, &id)) + MAX_OUTPUT);
    let mut grown = notes(&f, &id);
    grown[0].body.push_str(" and more");
    let before = files(&f, &id);
    let writes = f.svc.store().test_hooks().draft_writes();
    over_budget(
        f.svc
            .save_body_as(&id, &operator(), &body_hash(&f, &id), &render_notes(&grown)),
    );
    assert_eq!(files(&f, &id), before);
    assert_eq!(f.svc.store().test_hooks().draft_writes(), writes);
}

#[test]
fn ts65_an_invalid_diagram_is_refused_before_admission() {
    let f = fixture();
    let id = item(&f);
    let d = add(&f, &id, "diagram", "Flow", &diagram(10)).unwrap();
    let mut changed = notes(&f, &id);
    for n in changed.iter_mut().filter(|n| n.id == d.id) {
        n.body = "<not-bpmn/>".into();
    }
    let admitted = f.svc.admission_hooks().admissions();
    let before = files(&f, &id);
    let r = f.svc.save_body_as(
        &id,
        &operator(),
        &body_hash(&f, &id),
        &render_notes(&changed),
    );
    assert!(
        matches!(r, Err(InboxServiceError::Rejected { .. })),
        "{r:?}"
    );
    assert_eq!(f.svc.admission_hooks().admissions(), admitted);
    assert_eq!(files(&f, &id), before);
}

// --- TS-23 (replace vs add) and TS-74: the dry-run's step 4 -------------------

#[test]
fn ts23_a_dry_run_admits_a_replace_and_an_add_differently() {
    let f = fixture();
    let id = item(&f);
    let d = add(&f, &id, "diagram", "Flow", &diagram(1_000)).unwrap();
    let candidate = diagram(1_050);
    f.briefs
        .set_window(exact(&with_replaced(&f, &id, &d.id, &candidate)));
    let before = files(&f, &id);
    f.svc
        .dry_run_admission(&id, &candidate, Some(&d.id))
        .expect("a replace fits");
    over_budget(f.svc.dry_run_admission(&id, &candidate, None));
    assert_eq!(files(&f, &id), before, "the dry-run stores nothing");
}

/// The widest title a note may have: [`MAX_TITLE_CHARS`] four-byte
/// characters.
fn widest_title() -> String {
    "\u{1D54F}".repeat(MAX_TITLE_CHARS)
}

// The dry-run counts a replacement with the replaced note's title and a new
// diagram with the widest valid title, so a passing dry-run means the save
// passes whatever valid title it carries; one token less and the dry-run
// already refuses. Refused saves change nothing.
#[test]
fn ts74_the_dry_run_equals_the_save_at_the_boundary() {
    let xml = diagram(500);
    let widest = InboxNote {
        id: String::new(),
        note_type: "diagram".into(),
        title: widest_title(),
        body: xml.clone(),
    };
    for title in ["T".to_string(), "T".repeat(MAX_TITLE_CHARS), widest_title()] {
        let f = fixture();
        let id = item(&f);
        f.briefs
            .set_window(exact(&with_added(&f, &id, widest.clone())));
        f.svc
            .dry_run_admission(&id, &xml, None)
            .expect("the dry-run fits exactly");
        add(&f, &id, "diagram", &title, &xml)
            .unwrap_or_else(|e| panic!("a passing dry-run admits {title:?}: {e:?}"));
    }
    let f = fixture();
    let id = item(&f);
    f.briefs
        .set_window(exact(&with_added(&f, &id, widest.clone())) - 1);
    over_budget(f.svc.dry_run_admission(&id, &xml, None));

    // Replacements on an over-budget item: the dry-run and the save agree.
    f.briefs.set_window(u64::MAX / 2);
    let d = add(&f, &id, "diagram", "Flow", &xml).unwrap();
    f.briefs
        .set_window(tokens(&notes(&f, &id)) + MAX_OUTPUT - 100);
    let bigger = diagram(520);
    let smaller = diagram(480);
    over_budget(f.svc.dry_run_admission(&id, &bigger, Some(&d.id)));
    over_budget(replace(&f, &id, &d.id, &bigger));
    f.svc
        .dry_run_admission(&id, &smaller, Some(&d.id))
        .expect("a shrinking dry-run");
    replace(&f, &id, &d.id, &smaller).expect("a shrinking save");
}

// --- TS-24: the prompt byte limit at write time ----------------------------

/// The prompt bytes the fake role would be sent with `notes`.
fn prompt_bytes(notes: &[InboxNote]) -> u64 {
    render_brief(&FakeBriefs::fixed(), notes).len() as u64 + RESERVE
}

// A diagram whose prompt would pass the role's byte limit is refused when
// it is written, with the token budget ample: the dry-run and the save both
// answer `item_budget_exceeded`, and nothing is stored.
#[test]
fn ts24_a_write_over_the_prompt_byte_limit_is_refused() {
    let f = fixture();
    let id = item(&f);
    let xml = diagram(2_000);
    let added = InboxNote {
        id: String::new(),
        note_type: "diagram".into(),
        title: "Flow".into(),
        body: xml.clone(),
    };
    *f.briefs.max_bytes.lock().unwrap() = Some(prompt_bytes(&with_added(&f, &id, added)) - 1);
    let before = files(&f, &id);
    for r in [
        f.svc.dry_run_admission(&id, &xml, None).map(|_| ()),
        add(&f, &id, "diagram", "Flow", &xml).map(|_| ()),
    ] {
        match r {
            Err(InboxServiceError::PromptTooLarge(e)) => {
                assert_eq!(e.code(), "item_budget_exceeded");
                assert_eq!(e.role, "solution-reviewer");
            }
            other => panic!("expected the prompt byte limit, got {other:?}"),
        }
    }
    assert_eq!(files(&f, &id), before, "nothing stored");
    add(&f, &id, "diagram", "Flow", &diagram(1_000)).expect("a smaller diagram fits");
}

// A plain service (no roles) admits nothing: every existing caller of
// `InboxService::new` keeps its behaviour.
#[test]
fn a_service_without_roles_skips_admission() {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!(
        "sebenza-admission-plain-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let svc = InboxService::new(
        InboxStore::with_dir(base.join("inbox")),
        ProjectsRegistry::with_file(base.join("projects.json")),
    );
    let id = svc.create("Plain").unwrap().id;
    let (_, lh) = svc.notes(&id).unwrap();
    svc.add_note(
        &id,
        &None,
        &lh,
        "general",
        "Big",
        &"x".repeat(16 * 1024),
        None,
    )
    .expect("no budget applies");
}

// --- TS-40 (benchmark, report only) ---------------------------------------

/// Five roles with the default budget, so every write is admitted and the
/// timings measure the work rather than a refusal.
struct FiveRoles;

impl BriefContext for FiveRoles {
    fn roles(&self, _item: &str) -> Result<Vec<BriefRole>, String> {
        Ok((1..=5)
            .map(|n| BriefRole {
                role: format!("role-{n}"),
                budget: RoleBudget {
                    context_window: 1_000_000,
                    max_output: 16_384,
                    tokenizer: Tokenizer::Bytes,
                },
                counter: None,
                max_prompt_bytes: None,
            })
            .collect())
    }

    fn fixed_parts(&self, _item: &str, _role: &str) -> Result<FixedParts, String> {
        Ok(FakeBriefs::fixed())
    }
}

fn timed<T>(label: &str, f: impl FnOnce() -> T) -> T {
    let start = std::time::Instant::now();
    let out = f();
    eprintln!(
        "TS-40 {label}: {:.1} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    out
}

// Non-gating: run with `cargo test -p common --release ts40 -- --ignored
// --nocapture` and record the printed timings.
#[test]
#[ignore = "TS-40 benchmark: report only, never gates CI"]
fn ts40_benchmark_a_max_size_diagram_on_an_item_with_20_notes_and_5_roles() {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("sebenza-ts40-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let svc = InboxService::for_roles(
        InboxStore::with_dir(base.join("inbox")),
        ProjectsRegistry::with_file(base.join("projects.json")),
        Some(Arc::new(FiveRoles)),
    )
    .expect("a context was given");
    let id = svc.create("Benchmark").unwrap().id;
    let add = |kind: &str, title: &str, body: &str| {
        let (_, lh) = svc.notes(&id).unwrap();
        svc.add_note_as(&id, &operator(), &lh, kind, title, body, None)
            .expect("admitted")
            .note
    };
    let existing = svc.notes(&id).unwrap().0.len();
    for i in existing..19 {
        add(
            "general",
            &format!("Note {i}"),
            &"synthetic text ".repeat(70),
        );
    }
    let max = diagram(crate::bpmn::MAX_DIAGRAM_BYTES - MINIMAL.len());
    assert_eq!(max.len(), crate::bpmn::MAX_DIAGRAM_BYTES);

    let validator = crate::bpmn::BpmnValidator::new().expect("schemas compile");
    timed("validate 128 KiB diagram (steps 0-3)", || {
        validator
            .validate(&max, crate::bpmn::ScanMode::Refuse)
            .expect("valid")
    });
    let saved = timed(
        "add 128 KiB diagram as note 20 (pipeline + 5-role admission + write)",
        || add("diagram", "Flow", &max),
    );
    let current = svc.notes(&id).unwrap().0;
    assert_eq!(current.len(), 20);
    timed("render briefs for 5 roles", || {
        for _ in 0..5 {
            render_brief(&FakeBriefs::fixed(), &current);
        }
    });
    timed(
        "replace the diagram (pipeline + admission + history event)",
        || {
            svc.update_note_as(
                &id,
                &operator(),
                &saved.id,
                &saved.hash(),
                NotePatch {
                    body: Some(diagram(crate::bpmn::MAX_DIAGRAM_BYTES - MINIMAL.len() - 1)),
                    ..Default::default()
                },
            )
            .expect("admitted")
        },
    );
    let _ = std::fs::remove_dir_all(&base);
}
