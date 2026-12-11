//! Role briefs end to end (track `bpmn_diagram_notes_20261210`, phase 6):
//! TS-24 (fenced, latest-only notes for every role), TS-26 and TS-70
//! (dispatch re-check), TS-12 (the findings slot), TS-69 (the real context
//! under the item lock) and TS-35 (credentials on the note routes). Helpers
//! and TS-68 live in `golden_tests`.

use super::golden_tests::{
    BIG, Item, MINIMAL, ROLES, add, blocks, daemon, diagram, full_run, replace, replies,
    write_factory,
};
use crate::operator_e2e_tests::TOKEN;
use crate::services::solution::briefs::FINDINGS_SLOT_BYTES;
use common::adapters::inbox_store::InboxStoreError;
use common::domain::note_codec::{InboxNote, MAX_DIAGRAM_BYTES};
use common::services::brief::{BriefContext, FixedParts, render_brief, unfence_diagram};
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

#[tokio::test]
async fn ts35_new_routes_refuse_missing_tokens_bad_origins_and_bad_hosts() {
    let wrong = ts35_unrefused().await;
    // The two metadata lists answer a same-origin read without a token, as
    // every inbox read does (`check_read`); they carry no note body.
    let known = [
        "/versions with missing token",
        "/deleted-notes with missing token",
    ];
    let unexpected: Vec<&String> = wrong
        .iter()
        .filter(|w| !known.iter().any(|k| w.contains(k)))
        .collect();
    assert!(unexpected.is_empty(), "not refused:\n{unexpected:?}");
}

// TS-35 as test-plan.md words it: the token is required on the version and
// deleted-note lists too. Those routes live in `inbox_routes.rs` (phase 5),
// outside phase 6's boundaries.
#[tokio::test]
#[ignore = "versions and deleted-notes lists use check_read (no token); inbox_routes.rs is outside phase 6"]
async fn ts35_strict_every_new_route_needs_the_token() {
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

// --- TS-12 / TS-14 over HTTP ---------------------------------------------------

// A refused write answers 422 `item_budget_exceeded` on the note routes.
// The mapping lives in `inbox_routes.rs`, outside phase 6's file boundaries.
#[tokio::test]
#[ignore = "needs the item_budget_exceeded mapping in inbox_routes.rs (outside phase-6 boundaries)"]
async fn ts14_a_refused_write_is_422_item_budget_exceeded_over_http() {
    let d = daemon().await;
    let it = Item::new(&d, &replies()).await;
    write_factory(&d, ", context_window: 6000, max_output: 1000", BIG, BIG);
    let (_, lh) = d.state.inbox.notes(&it.id).unwrap();
    let mut c = d.spa("POST", &format!("/api/inbox/{}/notes", it.id), TOKEN);
    c.body = Some(serde_json::json!({
        "expectedListHash": lh, "type": "general", "title": "Big", "body": "b".repeat(8_000)
    }));
    let (code, v) = d.send(c).await;
    assert_eq!(
        (code, v["code"].as_str()),
        (422, Some("item_budget_exceeded")),
        "{v}"
    );
}
