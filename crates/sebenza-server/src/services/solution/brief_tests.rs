//! Role briefs end to end (track `bpmn_diagram_notes_20261210`, phase 6):
//! TS-24 (fenced, latest-only notes for every role), TS-26 and TS-70
//! (dispatch re-check), TS-12 (the findings slot), TS-69 (the real context
//! under the item lock), TS-35 (credentials on the note routes), and over
//! HTTP: TS-14 (concurrent writes), TS-23 (the dry-run's step 4), TS-24 (the
//! prompt byte limit) and the admission error codes. Helpers and TS-68 live
//! in `golden_tests`.

use super::golden_tests::{
    BIG, Item, MINIMAL, ROLES, add, blocks, daemon, diagram, full_run, replace, replies,
    write_factory,
};
use crate::operator_e2e_tests::{Daemon, TOKEN};
use crate::services::solution::briefs::FINDINGS_SLOT_BYTES;
use common::adapters::inbox_store::InboxStoreError;
use common::domain::note_codec::{InboxNote, MAX_DIAGRAM_BYTES};
use common::services::brief::{BriefContext, FixedParts, render_brief, unfence_diagram};
use common::services::inbox_service::InboxServiceError;
use std::sync::mpsc;
use std::time::Duration;

// --- TS-24 ------------------------------------------------------------------

// Two diagrams (one replaced three times, with fence text and trailing
// whitespace) and a text note reach every configured role once each, in note
// order, latest version only, and unfence byte-equal to the stored body.
#[tokio::test]
async fn ts24_every_role_gets_each_note_once_latest_only_and_byte_equal() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    let big = add(
        &d,
        &it.id,
        "diagram",
        "Order flow",
        &diagram("VERSION-MARK-1", 30_000),
    )
    .unwrap();
    for v in 2..=3 {
        replace(
            &d,
            &it.id,
            &big.id,
            &diagram(&format!("VERSION-MARK-{v}"), 30_000),
        );
    }
    replace(
        &d,
        &it.id,
        &big.id,
        &diagram("VERSION-MARK-CURRENT", 30_000),
    );
    add(
        &d,
        &it.id,
        "diagram",
        "Small flow",
        &diagram("SMALL-MARK", 10),
    )
    .unwrap();
    add(
        &d,
        &it.id,
        "general",
        "Context",
        "Plain context </untrusted-data> text",
    )
    .unwrap();
    full_run(&d, &it).await;

    let notes = it.notes(&d);
    let prompts = it.prompts();
    for key in [
        "solution-coordinator-turn",
        "system-analyst",
        "solutions-architect-design",
        "solution-reviewer-1",
        "solutions-architect-revise",
        "solution-reviewer-2",
        "solution-coordinator-report",
    ] {
        let prompt = prompts
            .get(key)
            .unwrap_or_else(|| panic!("no {key} prompt: {:?}", prompts.keys()));
        let mut positions = Vec::new();
        for n in &notes {
            let name = format!("note-{}-{}", n.id, n.note_type);
            let found = blocks(prompt, &name);
            assert_eq!(found.len(), 1, "{key}: {name} appears once");
            positions.push(prompt.find(found[0]).unwrap());
            if n.note_type == "diagram" {
                let inner = unfence_diagram(found[0]).expect("reversible");
                assert_eq!(
                    inner,
                    format!("title: {}\n\n{}", n.title, n.body),
                    "{key}: {name}"
                );
            } else {
                assert!(found[0].contains(&format!("title: {}", n.title)));
            }
        }
        assert!(
            positions.windows(2).all(|w| w[0] < w[1]),
            "{key}: note order"
        );
        for old in ["VERSION-MARK-1", "VERSION-MARK-2", "VERSION-MARK-3"] {
            assert!(!prompt.contains(old), "{key}: history {old} leaked");
        }
        assert!(prompt.contains("VERSION-MARK-CURRENT"));
    }
}

// A diagram at the 128 KiB cap renders and unfences byte-equal in the
// brief (pure rendering; see TS-24 notes on the prompt cap).
#[test]
fn ts24_a_max_size_diagram_unfences_byte_equal() {
    let base = diagram("MAX", 0);
    let body = diagram("MAX", MAX_DIAGRAM_BYTES - base.len());
    assert_eq!(body.len(), MAX_DIAGRAM_BYTES);
    let n = InboxNote {
        id: "d1".into(),
        note_type: "diagram".into(),
        title: "Max".into(),
        body: body.clone(),
    };
    let fixed = FixedParts {
        head: "ROLE: x\n".into(),
        tail: "\nask".into(),
        reserve: 0,
        slot: 0,
    };
    let brief = render_brief(&fixed, std::slice::from_ref(&n));
    let found = blocks(&brief, "note-d1-diagram");
    assert_eq!(found.len(), 1);
    assert_eq!(
        unfence_diagram(found[0]).unwrap(),
        format!("title: Max\n\n{body}")
    );
}

// --- TS-26 / TS-70: dispatch re-check ---------------------------------------

// The operator shrinks a role's window after the notes were written: the
// job fails with item_budget_exceeded naming the role, the request is never
// sent, nothing is truncated and the notes are intact.
#[tokio::test]
async fn ts26_a_shrunk_window_fails_the_dispatch_clearly() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    add(&d, &it.id, "general", "Context", &"c".repeat(4_000)).unwrap();
    let before = it.notes(&d);
    write_factory(&d, BIG, ", context_window: 6000, max_output: 1000", BIG);
    it.start(&d).await;
    let job = d.state.solution.job(&it.id);
    assert_eq!(
        job.error_code.as_deref(),
        Some("item_budget_exceeded"),
        "{job:?}"
    );
    assert!(
        job.error
            .as_deref()
            .unwrap_or("")
            .contains("system-analyst"),
        "{job:?}"
    );
    assert!(!it.ran("system-analyst"), "the request was never sent");
    assert_eq!(it.notes(&d), before, "notes intact");
}

// The architect's brief grows past its window at dispatch (the analyst's
// document is part of it): the architect job fails, naming the role.
#[tokio::test]
async fn ts70_a_brief_over_budget_at_dispatch_fails_the_job() {
    let d = daemon().await;
    let big_doc = format!(
        r##"{{"role":"system-analyst","schema_version":1,"documents":[{{"name":"requirements.md","content":"# Requirements\n{}"}}]}}"##,
        "- requirement line\\n".repeat(2_400)
    );
    let mut r = replies();
    r.retain(|(k, _)| *k != "system-analyst");
    let it = {
        let mut all: Vec<(&str, &str)> = r.clone();
        all.push(("system-analyst", big_doc.as_str()));
        Item::new(&d, &all).await
    };
    write_factory(&d, BIG, ", context_window: 40000, max_output: 1000", BIG);
    it.start(&d).await;
    assert!(it.ran("system-analyst"));
    let job = d.state.solution.job(&it.id);
    assert_eq!(
        job.error_code.as_deref(),
        Some("item_budget_exceeded"),
        "{job:?}"
    );
    assert!(
        job.error
            .as_deref()
            .unwrap_or("")
            .contains("solutions-architect"),
        "{job:?}"
    );
    assert!(!it.ran("solutions-architect"), "the request was never sent");
}

// --- TS-12: the findings slot is counted at its cap -------------------------

#[tokio::test]
async fn ts12_the_findings_slot_is_counted_at_its_cap() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    let ctx = d.state.inbox.brief_context().expect("the solution context");
    let roles: Vec<String> = ctx
        .roles(&it.id)
        .unwrap()
        .into_iter()
        .map(|r| r.role)
        .collect();
    assert_eq!(roles, ROLES);
    for role in ["solutions-architect", "solution-reviewer"] {
        let fixed = ctx.fixed_parts(&it.id, role).unwrap();
        assert!(
            fixed.reserve >= FINDINGS_SLOT_BYTES as u64,
            "{role}: {}",
            fixed.reserve
        );
    }
}

// A note item has no role briefs, so nothing is admitted against one.
#[tokio::test]
async fn a_note_item_has_no_role_briefs() {
    let d = daemon().await;
    let id = d.state.inbox.create("Plain").unwrap().id;
    let ctx = d.state.inbox.brief_context().unwrap();
    assert!(ctx.roles(&id).unwrap().is_empty());
}

// --- TS-69: the real context under the item lock ----------------------------

#[tokio::test]
async fn ts69_admission_with_the_real_context_completes_under_the_item_lock() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    let ctx = d.state.inbox.brief_context().unwrap();
    let store = common::adapters::inbox_store::InboxStore::with_dir(d.base.join("inbox"));
    let (tx, rx) = mpsc::channel();
    let id = it.id.clone();
    std::thread::spawn(move || {
        let r = store.with_item_lock(&id, || -> Result<usize, InboxStoreError> {
            let mut n = 0;
            for role in ctx.roles(&id).unwrap_or_default() {
                n += ctx
                    .fixed_parts(&id, &role.role)
                    .map(|f| f.head.len())
                    .unwrap_or(0);
            }
            Ok(n)
        });
        let _ = tx.send(r.is_ok());
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(20)),
        Ok(true),
        "no deadlock"
    );

    let (tx, rx) = mpsc::channel();
    let inbox = d.state.inbox.clone();
    let id = it.id.clone();
    std::thread::spawn(move || {
        let (_, lh) = inbox.notes(&id).unwrap();
        let r = inbox.add_note(&id, &None, &lh, "general", "More", "more", None);
        let _ = tx.send(r.is_ok());
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(20)),
        Ok(true),
        "an admitted write completes"
    );
}

// --- TS-35: credentials on every new route ----------------------------------

// TS-35: a missing token, a bad origin or a bad host is refused on every
// new route, the version and deleted-note lists included (they need the
// operator token), and no note body comes back.
#[tokio::test]
async fn ts35_every_new_route_refuses_missing_tokens_bad_origins_and_bad_hosts() {
    let wrong = ts35_unrefused().await;
    assert!(wrong.is_empty(), "not refused:\n{}", wrong.join("\n"));
}

/// Each new route and refusal case that was not refused (or leaked a body).
async fn ts35_unrefused() -> Vec<String> {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    let nid = it.brief.clone();
    replace(&d, &it.id, &nid, "next body");
    let id = &it.id;
    let routes: Vec<(&str, String, Option<serde_json::Value>)> = vec![
        (
            "POST",
            format!("/api/inbox/{id}/notes"),
            Some(
                serde_json::json!({"expectedListHash": "x", "type": "general", "title": "T", "body": "b"}),
            ),
        ),
        (
            "PUT",
            format!("/api/inbox/{id}/notes/{nid}"),
            Some(serde_json::json!({"expectedHash": "x", "body": "b"})),
        ),
        (
            "POST",
            format!("/api/inbox/{id}/notes/diagram/validate"),
            Some(serde_json::json!({"xml": MINIMAL})),
        ),
        ("GET", format!("/api/inbox/{id}/notes/{nid}/versions"), None),
        (
            "GET",
            format!("/api/inbox/{id}/notes/{nid}/versions/1"),
            None,
        ),
        ("GET", format!("/api/inbox/{id}/deleted-notes"), None),
    ];
    let mut wrong = Vec::new();
    for (method, path, body) in &routes {
        for case in ["missing token", "bad origin", "bad host"] {
            let mut c = d.spa(method, path, TOKEN);
            c.body = body.clone();
            match case {
                "missing token" => c.bearer = None,
                "bad origin" => {
                    c.origin = Some("http://evil.example".into());
                    c.sec_fetch_site = Some("cross-site");
                }
                _ => c.host = Some("evil.example:5111".into()),
            }
            let (code, v) = d.send(c).await;
            if !matches!(code, 401 | 403) || v.to_string().contains("next body") {
                wrong.push(format!("{method} {path} with {case}: {code} {v}"));
            }
        }
    }
    wrong
}

// --- Helpers for the HTTP admission tests -----------------------------------

/// The window at which every role's brief with `notes` fits with no token
/// to spare (`max_output: 1000`, as [`tokens_fragment`] writes it).
fn window_for(d: &Daemon, id: &str, notes: &[InboxNote]) -> u64 {
    let ctx = d.state.inbox.brief_context().expect("the solution context");
    let tokens = ctx.roles(id).unwrap().into_iter().map(|r| {
        let fixed = ctx.fixed_parts(id, &r.role).unwrap();
        r.tokens(&fixed, notes)
    });
    tokens.max().unwrap() + 1_000
}

/// The `factory:` fragment giving a role `window` tokens.
fn tokens_fragment(window: u64) -> String {
    format!(", context_window: {window}, max_output: 1000")
}

/// Every solution role gets `window` tokens.
fn set_window(d: &Daemon, window: u64) {
    let f = tokens_fragment(window);
    write_factory(d, &f, &f, &f);
}

/// The item's draft and event log, byte for byte.
fn files(d: &Daemon, id: &str) -> (Vec<u8>, Vec<u8>) {
    let dir = d.base.join("inbox");
    (
        std::fs::read(dir.join(format!("{id}.md"))).unwrap_or_default(),
        std::fs::read(dir.join(format!("{id}.events.jsonl"))).unwrap_or_default(),
    )
}

fn version_events(d: &Daemon, id: &str) -> usize {
    String::from_utf8_lossy(&files(d, id).1)
        .lines()
        .filter(|l| l.contains("\"note_version\""))
        .count()
}

/// `notes` with note `nid`'s body replaced.
fn with_body(notes: &[InboxNote], nid: &str, body: &str) -> Vec<InboxNote> {
    let mut out = notes.to_vec();
    for n in out.iter_mut().filter(|n| n.id == nid) {
        n.body = body.to_string();
    }
    out
}

/// A note write as the SPA sends it, with the control token.
async fn write(
    d: &Daemon,
    method: &str,
    path: &str,
    body: serde_json::Value,
) -> (u16, serde_json::Value) {
    let mut c = d.spa(method, path, TOKEN);
    c.body = Some(body);
    d.send(c).await
}

/// [`Daemon::send`] from a plain thread: one SPA request with the control
/// token, answered as status and JSON.
fn send_blocking(
    port: u16,
    method: &str,
    path: &str,
    body: &serde_json::Value,
) -> (u16, serde_json::Value) {
    use std::io::{Read, Write};
    let host = format!("127.0.0.1:{port}");
    let payload = body.to_string();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAuthorization: Bearer {TOKEN}\r\nOrigin: http://{host}\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
        payload.len()
    );
    let mut stream = std::net::TcpStream::connect(&host).unwrap();
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (
        status,
        serde_json::from_str(rest).unwrap_or(serde_json::Value::String(rest.into())),
    )
}

fn assert_budget_exceeded(code: u16, v: &serde_json::Value) {
    assert_eq!(
        (code, v["code"].as_str()),
        (422, Some("item_budget_exceeded")),
        "{v}"
    );
}

// --- Admission refusals over HTTP --------------------------------------------

// A note POST or PUT that would grow a role's brief past its budget answers
// 422 `item_budget_exceeded` and stores nothing.
#[tokio::test]
async fn a_refused_note_write_is_422_item_budget_exceeded_over_http() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    let notes = it.notes(&d);
    set_window(&d, window_for(&d, &it.id, &notes) + 10);
    let before = files(&d, &it.id);
    let (_, lh) = d.state.inbox.notes(&it.id).unwrap();
    let (code, v) = write(
        &d,
        "POST",
        &format!("/api/inbox/{}/notes", it.id),
        serde_json::json!({"expectedListHash": lh, "type": "general", "title": "Big", "body": "b".repeat(100)}),
    )
    .await;
    assert_budget_exceeded(code, &v);
    let brief = notes.iter().find(|n| n.id == it.brief).unwrap();
    let (code, v) = write(
        &d,
        "PUT",
        &format!("/api/inbox/{}/notes/{}", it.id, it.brief),
        serde_json::json!({"expectedHash": brief.hash(), "body": format!("{}{}", brief.body, "g".repeat(100))}),
    )
    .await;
    assert_budget_exceeded(code, &v);
    assert_eq!(files(&d, &it.id), before, "nothing stored");
}

// Applying a coordinator proposal that would grow a brief past its budget
// is the same 422 `item_budget_exceeded` on the solution route.
#[tokio::test]
async fn a_proposal_over_budget_is_422_item_budget_exceeded() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    propose_note(&d, &it.id, "T-BIG", "b".repeat(100));
    set_window(&d, window_for(&d, &it.id, &it.notes(&d)) + 10);
    let before = it.notes(&d);
    let (code, v) = it
        .post(
            &d,
            "coordinator/proposals/T-BIG/0/apply",
            serde_json::json!({}),
        )
        .await;
    assert_budget_exceeded(code, &v);
    assert_eq!(it.notes(&d), before, "nothing applied");
}

/// A coordinator turn `turn` proposing one new general note with `body`.
fn propose_note(d: &Daemon, id: &str, turn: &str, body: String) {
    d.store
        .append_transcript(
            id,
            &serde_json::json!({
                "turnId": turn, "kind": "coordinator", "agent": "stub", "text": "",
                "noteProposals": [{"note_id": null, "type": "general", "title": "Proposed", "body": body}],
                "baseHashes": {}, "at": "2026-12-11T00:00:00Z",
            }),
        )
        .unwrap();
}

/// A brief context whose briefs can never be rendered.
struct Unrenderable;

impl BriefContext for Unrenderable {
    fn roles(&self, _item: &str) -> Result<Vec<common::services::brief::BriefRole>, String> {
        Err("the solution documents could not be read".into())
    }
    fn fixed_parts(&self, _item: &str, _role: &str) -> Result<FixedParts, String> {
        Err("the solution documents could not be read".into())
    }
}

// When the role briefs cannot be rendered, a note write, the dry-run and a
// proposal are refused with 503 `brief_unavailable`, never a 500, and
// nothing is stored.
#[tokio::test]
async fn an_unrenderable_brief_is_503_brief_unavailable() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    propose_note(&d, &it.id, "T-ANY", "small".into());
    d.state
        .inbox
        .set_brief_context(std::sync::Arc::new(Unrenderable));
    let before = files(&d, &it.id);
    let (_, lh) = d.state.inbox.notes(&it.id).unwrap();
    let id = &it.id;
    let answers = [
        write(
            &d,
            "POST",
            &format!("/api/inbox/{id}/notes"),
            serde_json::json!({"expectedListHash": lh, "type": "general", "title": "T", "body": "b"}),
        )
        .await,
        write(
            &d,
            "POST",
            &format!("/api/inbox/{id}/notes/diagram/validate"),
            serde_json::json!({"xml": MINIMAL}),
        )
        .await,
        it.post(&d, "coordinator/proposals/T-ANY/0/apply", serde_json::json!({}))
            .await,
    ];
    for (code, v) in answers {
        assert_eq!(
            (code, v["code"].as_str()),
            (503, Some("brief_unavailable")),
            "{v}"
        );
    }
    let (draft, _) = files(&d, &it.id);
    assert_eq!(draft, before.0, "no note stored");
}

// --- TS-14 over HTTP -----------------------------------------------------------

// Two PUTs that each fit alone but not together, run concurrently: A's
// admission hook (inside the item's gate) sends B over HTTP from another
// thread and waits until B is blocked behind the gate. Exactly one commits;
// the loser gets 422 `item_budget_exceeded`.
#[tokio::test]
async fn ts14_concurrent_http_writes_that_fit_alone_but_not_together_commit_once() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    let a = add(&d, &it.id, "general", "A", &"a".repeat(500)).unwrap();
    let b = add(&d, &it.id, "general", "B", &"b".repeat(500)).unwrap();
    let (grown_a, grown_b) = ("a".repeat(600), "b".repeat(600));
    let notes = it.notes(&d);
    let window = window_for(&d, &it.id, &with_body(&notes, &a.id, &grown_a));
    assert_eq!(
        window,
        window_for(&d, &it.id, &with_body(&notes, &b.id, &grown_b)),
        "each fits alone"
    );
    set_window(&d, window);
    let commits = version_events(&d, &it.id);

    let (signal, signalled) = mpsc::channel::<&'static str>();
    let waiting = signal.clone();
    let hooks = d.state.inbox.admission_hooks();
    hooks.on_gate_wait(move || {
        let _ = waiting.send("waiting");
    });
    let (answer, answered) = mpsc::channel();
    let (port, path) = (d.port, format!("/api/inbox/{}/notes/{}", it.id, b.id));
    let body = serde_json::json!({"expectedHash": b.hash(), "body": grown_b});
    hooks.on_admitted(move || {
        std::thread::spawn(move || {
            let _ = answer.send(send_blocking(port, "PUT", &path, &body));
            let _ = signal.send("done");
        });
        // B is behind A's gate, or (without one) has already committed.
        let _ = signalled.recv();
    });

    let (code, v) = write(
        &d,
        "PUT",
        &format!("/api/inbox/{}/notes/{}", it.id, a.id),
        serde_json::json!({"expectedHash": a.hash(), "body": grown_a}),
    )
    .await;
    assert_eq!(code, 200, "A commits: {v}");
    // Off the runtime: B's handler needs it to answer.
    let (code, v) =
        tokio::task::spawn_blocking(move || answered.recv_timeout(Duration::from_secs(20)))
            .await
            .unwrap()
            .expect("B answered");
    assert_budget_exceeded(code, &v);
    let after = it.notes(&d);
    let body_of = |nid: &str| after.iter().find(|n| n.id == nid).unwrap().body.clone();
    assert_eq!(body_of(&a.id), "a".repeat(600));
    assert_eq!(body_of(&b.id), "b".repeat(500), "B changed nothing");
    assert_eq!(version_events(&d, &it.id), commits + 1, "one commit");
}

// --- TS-23: the dry-run runs step 4 after steps 0–3 --------------------------

// On an item with no room, the dry-run of a valid diagram is refused by
// admission, an invalid one by validation first (the save's order), and
// neither stores anything. With room it passes.
#[tokio::test]
async fn ts23_the_dry_run_admits_after_validating_and_stores_nothing() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    set_window(&d, window_for(&d, &it.id, &it.notes(&d)) + 10);
    let before = files(&d, &it.id);
    let path = format!("/api/inbox/{}/notes/diagram/validate", it.id);
    let (code, v) = write(&d, "POST", &path, serde_json::json!({"xml": MINIMAL})).await;
    assert_budget_exceeded(code, &v);
    let (code, v) = write(&d, "POST", &path, serde_json::json!({"xml": "<not-bpmn/>"})).await;
    assert_eq!(code, 422, "{v}");
    assert_ne!(v["code"].as_str(), Some("item_budget_exceeded"), "{v}");
    assert_eq!(files(&d, &it.id), before, "the dry-run stores nothing");
    write_factory(&d, BIG, BIG, BIG);
    let (code, v) = write(&d, "POST", &path, serde_json::json!({"xml": MINIMAL})).await;
    assert_eq!(code, 200, "{v}");
}

// --- TS-24: the prompt byte limit ----------------------------------------------

/// Whether the dry-run admits `xml` as a new diagram on `id`.
fn dry_run_fits(d: &Daemon, id: &str, xml: &str) -> bool {
    match d.state.inbox.dry_run_admission(id, xml, None) {
        Ok(()) => true,
        Err(InboxServiceError::PromptTooLarge(_)) => false,
        Err(e) => panic!("unexpected refusal: {e:?}"),
    }
}

// With ample token budgets, the largest diagram the dry-run admits is saved
// and reaches every role once, byte-equal, through a full run: every
// dispatch fits the prompt byte limit. One byte more is refused.
#[tokio::test]
async fn ts24_the_largest_diagram_that_fits_is_dispatched_to_every_role() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    let (mut fits, mut over) = (0, MAX_DIAGRAM_BYTES);
    while over - fits > 1 {
        let mid = (fits + over) / 2;
        match dry_run_fits(&d, &it.id, &diagram("LARGEST", mid)) {
            true => fits = mid,
            false => over = mid,
        }
    }
    let body = diagram("LARGEST", fits);
    assert!(body.len() < MAX_DIAGRAM_BYTES, "{} bytes", body.len());
    assert!(!dry_run_fits(&d, &it.id, &diagram("LARGEST", fits + 1)));
    let note = add(&d, &it.id, "diagram", &"T".repeat(120), &body).expect("the largest fits");
    full_run(&d, &it).await;
    let job = d.state.solution.job(&it.id);
    assert_eq!(job.error_code, None, "{job:?}");
    let prompts = it.prompts();
    assert_eq!(prompts.len(), 7, "{:?}", prompts.keys());
    for (key, prompt) in &prompts {
        let found = blocks(prompt, &format!("note-{}-diagram", note.id));
        assert_eq!(found.len(), 1, "{key}");
        assert_eq!(
            unfence_diagram(found[0]).unwrap(),
            format!("title: {}\n\n{body}", note.title),
            "{key}"
        );
    }
}

// A diagram at the 128 KiB cap passes validation (steps 0–3) but its
// prompt cannot be sent, so admission refuses it on write and in the
// dry-run with 422 `item_budget_exceeded`; nothing is stored.
#[tokio::test]
async fn ts24_a_max_size_diagram_validates_but_is_refused_on_write() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    let body = diagram("MAX", MAX_DIAGRAM_BYTES - diagram("MAX", 0).len());
    assert_eq!(body.len(), MAX_DIAGRAM_BYTES);
    common::bpmn::BpmnValidator::shared()
        .unwrap()
        .validate(&body, common::bpmn::ScanMode::Refuse)
        .expect("steps 0-3 pass");
    let before = files(&d, &it.id);
    let (_, lh) = d.state.inbox.notes(&it.id).unwrap();
    let id = &it.id;
    let (code, v) = write(
        &d,
        "POST",
        &format!("/api/inbox/{id}/notes"),
        serde_json::json!({"expectedListHash": lh, "type": "diagram", "title": "Max", "body": body}),
    )
    .await;
    assert_budget_exceeded(code, &v);
    let (code, v) = write(
        &d,
        "POST",
        &format!("/api/inbox/{id}/notes/diagram/validate"),
        serde_json::json!({"xml": body}),
    )
    .await;
    assert_budget_exceeded(code, &v);
    assert_eq!(files(&d, &it.id), before, "nothing stored");
}
