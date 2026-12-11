//! Slice-1 authorisation of role replies, end to end (TS-28 to TS-34).
//!
//! The real daemon runs with every agent CLI replaced by the checked-in stub
//! (`role_runner/testdata/stub-role.sh`), steered by `STUB-…` lines in the
//! item's brief note. Reply files are written after the item exists, so a
//! reply can name the brief's note id.

use crate::adapters::projects_registry::{ProjectEntry, ProjectsRegistry};
use crate::domain::inbox_events::InboxEventKind;
use crate::operator_e2e_tests::{Daemon, TOKEN};
use common::domain::solution::SolutionPhase;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

static SEQ: AtomicUsize = AtomicUsize::new(0);

const ANALYST: &str = r##"{"role":"system-analyst","schema_version":1,"documents":[{"name":"requirements.md","content":"# Requirements\n- FR-01 invoices"}]}"##;
const DESIGN: &str = "# Design\\n\\n## Affected projects\\n\\n| Project | Responsibility |\\n|---|---|\\n| acme-billing | builds it |\\n";

fn architect(extra_docs: &str) -> String {
    format!(
        r##"{{"role":"solutions-architect","schema_version":1,"documents":[{{"name":"solution-design.md","content":"{DESIGN}"}}{extra_docs}]}}"##
    )
}

fn reviewer(verdict: &str) -> String {
    format!(
        r#"{{"role":"solution-reviewer","schema_version":1,"verdict":"{verdict}","problems":[]}}"#
    )
}

struct Item {
    id: String,
    op: String,
    log: PathBuf,
    dir: PathBuf,
    brief: String,
}

impl Item {
    async fn new(d: &Daemon, mode: &str) -> Item {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = d.base.join(format!("auth-item-{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("log");
        let roles = [
            "solution-coordinator",
            "system-analyst",
            "solutions-architect",
            "solution-reviewer",
        ];
        let mut lines = vec![
            format!("STUB-LOG: {}", log.display()),
            format!("STUB-MODE: {mode}"),
        ];
        for role in roles {
            lines.push(format!(
                "STUB-REPLY-{role}: {}",
                dir.join(format!("{role}.json")).display()
            ));
        }
        let op = d.operator_token().await;
        let mut c = d.spa("POST", "/api/inbox", TOKEN);
        c.body = Some(serde_json::json!({"title": "Billing", "kind": "solution"}));
        let (code, v) = d.send(c).await;
        assert_eq!(code, 200, "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        let (_, lh) = d.state.inbox.notes(&id).unwrap();
        let (note, _) = d
            .state
            .inbox
            .add_note(
                &id,
                &None,
                &lh,
                "general",
                "Brief",
                &format!("Invoices for acme.\n{}", lines.join("\n")),
                None,
            )
            .unwrap();
        Item {
            id,
            op,
            log,
            dir,
            brief: note.id,
        }
    }

    fn reply(&self, role: &str, json: &str) {
        std::fs::write(self.dir.join(format!("{role}.json")), json).unwrap();
    }

    async fn post(
        &self,
        d: &Daemon,
        path: &str,
        body: serde_json::Value,
    ) -> (u16, serde_json::Value) {
        let mut c = d.spa("POST", &format!("/api/inbox/{}/{path}", self.id), &self.op);
        c.body = Some(body);
        d.send(c).await
    }

    async fn settle(&self, d: &Daemon) {
        d.state.solution.settle(&self.id).await;
    }

    async fn wait_for_role(&self, role: &str) {
        for _ in 0..500 {
            let order = std::fs::read_to_string(self.log.join("order")).unwrap_or_default();
            if order.lines().any(|l| l.starts_with(role)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{role} never started");
    }

    fn docs(&self, d: &Daemon) -> BTreeSet<String> {
        d.store
            .solution_docs(&self.id)
            .unwrap()
            .into_keys()
            .collect()
    }

    fn phase(&self, d: &Daemon) -> SolutionPhase {
        d.state.solution.fold(&self.id).unwrap().phase
    }

    fn rounds(&self, d: &Daemon) -> usize {
        d.store
            .read_events(&self.id)
            .unwrap()
            .into_iter()
            .filter(|e| matches!(e.kind, InboxEventKind::ReviewRoundRecorded { .. }))
            .count()
    }

    fn notes_fingerprint(&self, d: &Daemon) -> Vec<(String, String)> {
        let (notes, _) = d.state.inbox.notes(&self.id).unwrap();
        notes.iter().map(|n| (n.id.clone(), n.hash())).collect()
    }

    async fn turn(&self, d: &Daemon) -> String {
        let (code, v) = self
            .post(
                d,
                "coordinator/turn",
                serde_json::json!({"message": "Go on."}),
            )
            .await;
        assert_eq!(code, 202, "{v}");
        self.settle(d).await;
        v["turnId"].as_str().unwrap().to_string()
    }

    async fn transcript_kinds(&self, d: &Daemon) -> Vec<String> {
        d.store
            .read_transcript(&self.id)
            .unwrap()
            .iter()
            .map(|e| e["kind"].as_str().unwrap_or("").to_string())
            .collect()
    }
}

async fn daemon() -> Daemon {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let mut c = d.spa("PUT", "/api/factory/config", &op);
    c.body = Some(serde_json::json!({
        "solution": {"designer": {"agent": "claude", "model": "claude-opus-5-5"}, "reviewer": {"agent": "codex"}},
        "project": {"reviewer": {"agent": "claude", "model": "claude-fable-5-2"}}
    }));
    let (code, v) = d.send(c).await;
    assert_eq!(code, 200, "{v}");
    ProjectsRegistry::with_file(d.base.join("projects.json")).add(ProjectEntry {
        path: "/code/acme-billing".into(),
        name: "acme-billing".into(),
        added_at: 0,
    });
    d
}

// TS-28: valid replies write only their own documents; approval, notes and
// configuration stay as they were.
#[tokio::test]
async fn ts28_valid_replies_write_only_their_documents() {
    let d = daemon().await;
    let it = Item::new(&d, "reply").await;
    it.reply("system-analyst", ANALYST);
    it.reply(
        "solutions-architect",
        &architect(r##",{"name":"data-architecture.md","content":"# Data"}"##),
    );
    it.reply("solution-reviewer", &reviewer("agreed"));
    let notes = it.notes_fingerprint(&d);
    let config = std::fs::read(d.base.join("sebenza.yaml")).unwrap();
    let (code, v) = it
        .post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    assert_eq!(code, 202, "{v}");
    it.settle(&d).await;
    assert_eq!(
        it.docs(&d),
        [
            "data-architecture.md",
            "requirements.md",
            "solution-design.md"
        ]
        .map(String::from)
        .into()
    );
    assert_eq!(it.phase(&d), SolutionPhase::Agreed);
    assert!(
        d.state
            .solution
            .fold(&it.id)
            .unwrap()
            .design_approval
            .is_none()
    );
    assert_eq!(it.notes_fingerprint(&d), notes);
    assert_eq!(std::fs::read(d.base.join("sebenza.yaml")).unwrap(), config);
}

// TS-29 and TS-30: a coordinator reply asking for approval or carrying a
// transition is rejected as an unknown key and changes nothing.
#[tokio::test]
async fn ts29_ts30_coordinator_cannot_approve_or_transition() {
    let d = daemon().await;
    for extra in [r#""approve":true"#, r#""transition":"agreed""#] {
        let it = Item::new(&d, "reply").await;
        it.reply(
            "solution-coordinator",
            &format!(
                r#"{{"role":"solution-coordinator","schema_version":1,"reply":"done",{extra}}}"#
            ),
        );
        let notes = it.notes_fingerprint(&d);
        it.turn(&d).await;
        assert_eq!(
            it.transcript_kinds(&d).await,
            ["operator", "error"],
            "{extra}"
        );
        assert_eq!(it.phase(&d), SolutionPhase::Requirements);
        assert!(
            d.state
                .solution
                .fold(&it.id)
                .unwrap()
                .design_approval
                .is_none()
        );
        assert_eq!(it.notes_fingerprint(&d), notes);
        assert!(it.docs(&d).is_empty());
    }
}

// TS-31: a reply from the wrong role, naming an item, or writing a document
// outside the allow-list or outside its stage is rejected; nothing is written.
#[tokio::test]
async fn ts31_wrong_role_item_document_or_stage_is_rejected() {
    let d = daemon().await;
    let wrong_role = ANALYST.replace("system-analyst", "solution-reviewer");
    let names_item = ANALYST.replace(
        r#""schema_version":1,"#,
        r#""schema_version":1,"item_id":"other","#,
    );
    let off_list = ANALYST.replace("requirements.md", "notes.md");
    for analyst in [wrong_role, names_item, off_list] {
        let it = Item::new(&d, "reply").await;
        it.reply("system-analyst", &analyst);
        let other = Item::new(&d, "reply").await;
        let (code, v) = it
            .post(&d, "solution/start-design", serde_json::json!({}))
            .await;
        assert_eq!(code, 202, "{v}");
        it.settle(&d).await;
        assert!(it.docs(&d).is_empty(), "{analyst}");
        assert!(other.docs(&d).is_empty());
        assert_eq!(
            d.state.solution.job(&it.id).error_code.as_deref(),
            Some("invalid_output")
        );
    }

    // Stage: a design-mode architect may not write a handover.
    let it = Item::new(&d, "reply").await;
    it.reply("system-analyst", ANALYST);
    it.reply(
        "solutions-architect",
        &architect(r##",{"name":"handover/acme-billing.md","content":"# Build it"}"##),
    );
    it.reply("solution-reviewer", &reviewer("agreed"));
    it.post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    it.settle(&d).await;
    assert_eq!(it.docs(&d), ["requirements.md"].map(String::from).into());
    assert_eq!(
        d.state.solution.job(&it.id).error_code.as_deref(),
        Some("stale_reply")
    );
}

// TS-32: a reply that lands after the documents changed is dropped.
#[tokio::test]
async fn ts32_a_reply_after_a_revision_change_changes_nothing() {
    let d = daemon().await;
    let it = Item::new(&d, "slow").await;
    it.reply("system-analyst", ANALYST);
    it.reply("solutions-architect", &architect(""));
    it.reply("solution-reviewer", &reviewer("agreed"));
    it.post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    it.wait_for_role("solutions-architect").await;
    d.store
        .write_solution_doc(
            &it.id,
            "requirements.md",
            "# Requirements\n- edited",
            Some("*"),
        )
        .unwrap();
    it.settle(&d).await;
    assert_eq!(it.docs(&d), ["requirements.md"].map(String::from).into());
    assert_eq!(
        d.state.solution.job(&it.id).error_code.as_deref(),
        Some("stale_reply")
    );
    assert_eq!(it.rounds(&d), 0);
}

// TS-33: a replace proposal is bound to the note as the coordinator saw it,
// and a proposal is applied once even when applied concurrently.
#[tokio::test]
async fn ts33_proposals_bind_to_their_base_and_apply_once() {
    let d = daemon().await;
    let it = Item::new(&d, "reply").await;
    let replace = |body: &str| {
        format!(
            r#"{{"role":"solution-coordinator","schema_version":1,"reply":"Rewrote the brief.","note_proposals":[{{"note_id":"{}","type":"general","title":"Brief","body":"{body}"}},{{"note_id":null,"type":"constraints","title":"Constraints","body":"- loopback only"}}]}}"#,
            it.brief
        )
    };
    it.reply(
        "solution-coordinator",
        &replace("Invoices for acme, monthly."),
    );
    let turn = it.turn(&d).await;

    // The operator edits the brief after the turn: the replace is stale.
    let (notes, _) = d.state.inbox.notes(&it.id).unwrap();
    let brief = notes.iter().find(|n| n.id == it.brief).unwrap().clone();
    d.state
        .inbox
        .update_note(
            &it.id,
            &None,
            &brief.id,
            &brief.hash(),
            common::adapters::inbox_store::NotePatch {
                note_type: None,
                title: None,
                body: Some(format!("{}\nEdited by the operator.", brief.body)),
            },
        )
        .unwrap();
    let edited = it.notes_fingerprint(&d);
    let (code, v) = it
        .post(
            &d,
            &format!("coordinator/proposals/{turn}/0/apply"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(code, 409, "{v}");
    assert_eq!(
        it.notes_fingerprint(&d),
        edited,
        "a stale replace changes nothing"
    );

    // Two concurrent applies of the add: exactly one succeeds.
    let path = format!("coordinator/proposals/{turn}/1/apply");
    let (a, b) = tokio::join!(
        it.post(&d, &path, serde_json::json!({})),
        it.post(&d, &path, serde_json::json!({}))
    );
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(codes, [200, 409], "{a:?} {b:?}");
    let applied = d
        .store
        .read_transcript(&it.id)
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "applied" && e["index"] == 1)
        .count();
    assert_eq!(applied, 1, "one applied marker");
    let (notes, _) = d.state.inbox.notes(&it.id).unwrap();
    assert_eq!(
        notes
            .iter()
            .filter(|n| n.note_type == "constraints")
            .count(),
        1
    );
}

// TS-34: an agreed verdict never approves, and a verdict on documents that
// changed while the reviewer ran is dropped without consuming the round.
#[tokio::test]
async fn ts34_verdicts_never_approve_and_bind_to_the_dispatched_documents() {
    let d = daemon().await;
    let it = Item::new(&d, "slow").await;
    it.reply("system-analyst", ANALYST);
    it.reply("solutions-architect", &architect(""));
    it.reply("solution-reviewer", &reviewer("agreed"));
    it.post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    it.wait_for_role("solution-reviewer").await;
    d.store
        .write_solution_doc(
            &it.id,
            "solution-design.md",
            "# Design\nedited mid-review",
            Some("*"),
        )
        .unwrap();
    it.settle(&d).await;
    assert_eq!(it.rounds(&d), 0, "the stale verdict consumed no round");
    assert_eq!(it.phase(&d), SolutionPhase::Revising);
    assert_eq!(
        d.state.solution.job(&it.id).error_code.as_deref(),
        Some("stale_reply")
    );
    assert!(
        d.state
            .solution
            .fold(&it.id)
            .unwrap()
            .design_approval
            .is_none()
    );
}
