//! Loopback end-to-end tests for the coordinator chat and the solution
//! pipeline (TS-04, TS-05, TS-07..TS-17, TS-20, TS-44, TS-45, TS-47, TS-11).
//!
//! The real router runs with every agent CLI replaced by the checked-in stub
//! (`services/role_runner/testdata/stub-role.sh`). A test steers the stub with
//! `STUB-…` lines in the item's notes, which reach every role's prompt:
//! `STUB-REPLY-<role>[-<round>]: <file>` picks a reply, `STUB-LOG: <dir>`
//! records each launch, and `STUB-MODE: hang` makes it hang.

use crate::adapters::projects_registry::{ProjectEntry, ProjectsRegistry};
use crate::domain::inbox_events::InboxEventKind;
use crate::operator_e2e_tests::{Daemon, TOKEN};
use common::domain::solution::{ReviewLevel, SolutionPhase};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

struct Item {
    id: String,
    op: String,
    log: PathBuf,
    dir: PathBuf,
}

const ANALYST: &str = r##"{"role":"system-analyst","schema_version":1,"documents":[{"name":"requirements.md","content":"# Requirements\n- FR-01 invoices"}]}"##;

fn architect(projects: &[&str]) -> String {
    let rows: String = projects
        .iter()
        .map(|p| format!("| {p} | builds it |\\n"))
        .collect();
    format!(
        r##"{{"role":"solutions-architect","schema_version":1,"documents":[{{"name":"solution-design.md","content":"# Design\n\n## Affected projects\n\n| Project | Responsibility |\n|---|---|\n{rows}\n## Risks\n- none"}}]}}"##
    )
}

fn reviewer(verdict: &str, problems: &[(&str, &str)]) -> String {
    let p: Vec<String> = problems
        .iter()
        .map(|(id, t)| format!(r#"{{"problem_id":"{id}","title":"{t}","detail":"fix {t}"}}"#))
        .collect();
    format!(
        r#"{{"role":"solution-reviewer","schema_version":1,"verdict":"{verdict}","problems":[{}],"report":"round done"}}"#,
        p.join(",")
    )
}

const COORD: &str = r#"{"role":"solution-coordinator","schema_version":1,"reply":"Shall I start the design? (start design)","report":"Agreed: billing builds invoices."}"#;

impl Item {
    /// A solution item whose stub replies come from `replies` (role[-round] -> json).
    async fn new(d: &Daemon, replies: &[(&str, String)], mode: &str) -> Item {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = d.base.join(format!("item-{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("log");
        let mut lines = vec![
            format!("STUB-LOG: {}", log.display()),
            format!("STUB-MODE: {mode}"),
        ];
        for (key, json) in replies {
            let file = dir.join(format!("{key}.json"));
            std::fs::write(&file, json).unwrap();
            lines.push(format!("STUB-REPLY-{key}: {}", file.display()));
        }
        let op = d.operator_token().await;
        let mut c = d.spa("POST", "/api/inbox", TOKEN);
        c.body = Some(serde_json::json!({"title": "Billing", "kind": "solution"}));
        let (code, v) = d.send(c).await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["kind"], "solution");
        let id = v["id"].as_str().unwrap().to_string();
        // The brief: one note carrying the stub's steering lines.
        let (notes, lh) = d.state.inbox.notes(&id).unwrap();
        let _ = notes;
        d.state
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
        Item { id, op, log, dir }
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

    async fn settle(&self, d: &Daemon) -> serde_json::Value {
        d.state.solution.settle(&self.id).await;
        let (code, v) = d
            .send(d.spa("GET", &format!("/api/inbox/{}/solution", self.id), TOKEN))
            .await;
        assert_eq!(code, 200, "{v}");
        v
    }

    fn order(&self) -> Vec<String> {
        std::fs::read_to_string(self.log.join("order"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .collect()
    }

    /// Every argv the stub recorded, joined.
    fn argvs(&self) -> Vec<String> {
        std::fs::read_dir(&self.log)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("argv."))
                    .map(|e| std::fs::read_to_string(e.path()).unwrap())
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn transcript(&self, d: &Daemon) -> Vec<serde_json::Value> {
        let (_, v) = d
            .send(d.spa(
                "GET",
                &format!("/api/inbox/{}/coordinator/transcript", self.id),
                TOKEN,
            ))
            .await;
        v["entries"].as_array().cloned().unwrap_or_default()
    }

    fn events(&self, d: &Daemon) -> Vec<InboxEventKind> {
        d.store
            .read_events(&self.id)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect()
    }
}

async fn configure(d: &Daemon, solution_reviewer: serde_json::Value) {
    let op = d.operator_token().await;
    let mut c = d.spa("PUT", "/api/factory/config", &op);
    c.body = Some(serde_json::json!({
        "solution": {"designer": {"agent": "claude", "model": "claude-opus-5-5"}, "reviewer": solution_reviewer},
        "project": {"reviewer": {"agent": "claude", "model": "claude-fable-5-2"}}
    }));
    let (code, v) = d.send(c).await;
    assert_eq!(code, 200, "{v}");
}

fn register(d: &Daemon, name: &str) {
    ProjectsRegistry::with_file(d.base.join("projects.json")).add(ProjectEntry {
        path: format!("/code/{name}"),
        name: name.to_string(),
        added_at: 0,
    });
}

async fn daemon() -> Daemon {
    let d = Daemon::start().await;
    configure(&d, serde_json::json!({"agent": "codex"})).await;
    register(&d, "acme-billing");
    d
}

// TS-04 + TS-08 + TS-47 + TS-45: a turn streams into a persisted transcript;
// a coordinator "start" in prose starts nothing; oversize and unconfirmed
// secret-looking turns are refused before anything runs.
#[tokio::test]
async fn ts04_ts08_coordinator_turns_persist_and_never_start_design() {
    let d = daemon().await;
    let it = Item::new(&d, &[("solution-coordinator", COORD.into())], "reply").await;
    let (code, v) = it
        .post(
            &d,
            "coordinator/turn",
            serde_json::json!({"message": "We need invoices."}),
        )
        .await;
    assert_eq!(code, 202, "{v}");
    let turn = v["turnId"].as_str().unwrap().to_string();
    let state = it.settle(&d).await;
    let t = it.transcript(&d).await;
    assert_eq!(t.len(), 2);
    assert_eq!(
        (t[0]["kind"].as_str(), t[0]["text"].as_str()),
        (Some("operator"), Some("We need invoices."))
    );
    assert_eq!(t[1]["kind"], "coordinator");
    assert_eq!(t[1]["turnId"], turn.as_str());
    assert!(t[1]["text"].as_str().unwrap().contains("start design"));
    // TS-04: persisted — a fresh store reads the same transcript.
    let fresh = common::adapters::inbox_store::InboxStore::with_dir(d.base.join("inbox"));
    assert_eq!(fresh.read_transcript(&it.id).unwrap().len(), 2);
    assert!(
        it.events(&d)
            .iter()
            .any(|k| matches!(k, InboxEventKind::CoordinatorTurn { .. }))
    );
    // TS-08: no analyst ran and the phase did not move.
    assert_eq!(state["state"]["phase"], "requirements");
    assert_eq!(it.order(), vec!["solution-coordinator".to_string()]);

    // TS-47: an oversized turn is rejected and nothing is recorded.
    let (code, v) = it
        .post(
            &d,
            "coordinator/turn",
            serde_json::json!({"message": "x".repeat(16 * 1024 + 1)}),
        )
        .await;
    assert_eq!((code, v["code"].as_str()), (413, Some("too_large")));
    // TS-45 (input): a secret-looking message needs confirmation.
    let secret = "deploy with AKIAABCDEFGHIJKLMNOP";
    let (code, v) = it
        .post(
            &d,
            "coordinator/turn",
            serde_json::json!({"message": secret}),
        )
        .await;
    assert_eq!((code, v["code"].as_str()), (422, Some("scan_warning")));
    assert_eq!(
        it.transcript(&d).await.len(),
        2,
        "refused turns leave no trace"
    );
    let (code, _) = it
        .post(
            &d,
            "coordinator/turn",
            serde_json::json!({"message": secret, "confirmWarnings": true}),
        )
        .await;
    assert_eq!(code, 202);
    it.settle(&d).await;
    let t = it.transcript(&d).await;
    assert_eq!(t[2]["warnings"][0], "AWS access key");

    // Operator-only: the shared token cannot chat.
    let mut c = d.spa(
        "POST",
        &format!("/api/inbox/{}/coordinator/turn", it.id),
        TOKEN,
    );
    c.body = Some(serde_json::json!({"message": "hi"}));
    assert_eq!(d.send(c).await.1["code"], "operator_required");
}

// TS-05: proposals of three note types are applied by the operator, badged
// `coordinator` (NoteUpserted), applied once, and notes reach prompts fenced.
#[tokio::test]
async fn ts05_note_proposals_are_applied_and_badged() {
    let d = daemon().await;
    let reply = r#"{"role":"solution-coordinator","schema_version":1,"reply":"Here are three notes.","note_proposals":[
        {"note_id":null,"type":"general","title":"Overview","body":"Invoices for acme."},
        {"note_id":null,"type":"constraints","title":"Constraints","body":"- loopback only"},
        {"note_id":null,"type":"acceptance_criteria","title":"Acceptance Criteria","body":"1. An invoice is emailed."}]}"#;
    let it = Item::new(&d, &[("solution-coordinator", reply.into())], "reply").await;
    // Run the coordinator on codex so its prompt (argv) can be inspected.
    let mut c = d.spa(
        "PUT",
        &format!("/api/inbox/{}/factory/agents", it.id),
        &it.op,
    );
    c.body = Some(serde_json::json!({"coordinator": {"agent": "codex"}}));
    assert_eq!(d.send(c).await.0, 200);
    let (_, v) = it
        .post(
            &d,
            "coordinator/turn",
            serde_json::json!({"message": "Draft the notes."}),
        )
        .await;
    let turn = v["turnId"].as_str().unwrap().to_string();
    it.settle(&d).await;
    let prompt = it.argvs().join("\n");
    assert!(
        prompt.contains("<untrusted-data name=\"note-"),
        "notes are fenced as data"
    );

    for i in 0..3 {
        let (code, v) = it
            .post(
                &d,
                &format!("coordinator/proposals/{turn}/{i}/apply"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(code, 200, "{v}");
    }
    let (code, _) = it
        .post(
            &d,
            &format!("coordinator/proposals/{turn}/0/apply"),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(code, 409, "applied once");
    let (notes, _) = d.state.inbox.notes(&it.id).unwrap();
    let types: Vec<&str> = notes.iter().map(|n| n.note_type.as_str()).collect();
    assert!(types.contains(&"constraints") && types.contains(&"acceptance_criteria"));
    let state = d.state.solution.fold(&it.id).unwrap();
    assert_eq!(state.coordinator_notes.len(), 3);
    for (nid, hash) in &state.coordinator_notes {
        let note = notes.iter().find(|n| &n.id == nid).unwrap();
        assert_eq!(&note.hash(), hash, "the badge binds to the applied text");
    }
    assert!(
        d.comments(&it.id)
            .iter()
            .any(|(c, b)| c.as_deref() == Some("operator_session")
                && b.contains("coordinator.proposal.applied"))
    );
}

// TS-07: after an agent switch the next coordinator receives the transcript digest.
#[tokio::test]
async fn ts07_an_agent_switch_keeps_the_conversation() {
    let d = daemon().await;
    let it = Item::new(&d, &[("solution-coordinator", COORD.into())], "reply").await;
    it.post(
        &d,
        "coordinator/turn",
        serde_json::json!({"message": "Remember: euros only."}),
    )
    .await;
    it.settle(&d).await;
    let mut c = d.spa(
        "PUT",
        &format!("/api/inbox/{}/factory/agents", it.id),
        &it.op,
    );
    c.body = Some(serde_json::json!({"coordinator": {"agent": "codex"}}));
    assert_eq!(d.send(c).await.0, 200);
    it.post(
        &d,
        "coordinator/turn",
        serde_json::json!({"message": "Next?"}),
    )
    .await;
    it.settle(&d).await;
    let codex = it
        .argvs()
        .into_iter()
        .find(|a| a.starts_with("exec"))
        .expect("codex ran");
    assert!(codex.contains("transcript-digest"));
    assert!(
        codex.contains("Remember: euros only."),
        "the digest carries the earlier turn"
    );
    let t = it.transcript(&d).await;
    assert_eq!(t.last().unwrap()["agent"], "codex");
}

// TS-09 + TS-10 + TS-12 + TS-17: the operator's start runs analyst then
/// The (cwd file list, prompt) of each launch whose prompt names `role`.
fn launches(it: &Item, role: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(&it.log).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(pid) = name.strip_prefix("prompt.") else {
            continue;
        };
        let argv = std::fs::read_to_string(e.path()).unwrap();
        if argv.contains(&format!("ROLE: {role}\n")) {
            let files =
                std::fs::read_to_string(it.log.join(format!("files.{pid}"))).unwrap_or_default();
            out.push((files, argv));
        }
    }
    out
}

// The coordinator and the analyst read a read-only copy of every registered
// project; the architect and the solution reviewer still see none.
#[tokio::test]
async fn the_coordinator_and_analyst_read_the_registered_projects() {
    let d = daemon().await;
    let proj = d.base.join("ledger");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::write(proj.join("src/ledger.rs"), "pub struct Ledger;").unwrap();
    std::fs::write(proj.join(".env"), "TOKEN=1").unwrap();
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "t@example.invalid"],
        &["config", "user.name", "t"],
        &["add", "-A"],
        &["commit", "-qm", "init"],
    ] {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(&proj)
                .status()
                .unwrap()
                .success()
        );
    }
    ProjectsRegistry::with_file(d.base.join("projects.json")).add(ProjectEntry {
        path: proj.to_string_lossy().to_string(),
        name: "ledger".into(),
        added_at: 0,
    });
    let it = Item::new(
        &d,
        &[
            ("system-analyst", ANALYST.into()),
            ("solutions-architect", architect(&["ledger"])),
            ("solution-reviewer-1", reviewer("agreed", &[])),
            ("solution-coordinator", COORD.into()),
        ],
        "reply",
    )
    .await;
    // A designer independent of the (claude) solution reviewer.
    let mut c = d.spa(
        "PUT",
        &format!("/api/inbox/{}/factory/agents", it.id),
        &it.op,
    );
    c.body = Some(serde_json::json!({
        "designer": {"agent": "codex"},
        "reviewer": {"solution": {"agent": "claude", "model": "claude-fable-5-2"}},
    }));
    assert_eq!(d.send(c).await.0, 200);

    let (code, v) = it
        .post(
            &d,
            "coordinator/turn",
            serde_json::json!({"message": "What does ledger do today?"}),
        )
        .await;
    assert_eq!(code, 202, "{v}");
    it.settle(&d).await;
    let (code, v) = it
        .post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    assert_eq!(code, 202, "{v}");
    it.settle(&d).await;

    for role in ["solution-coordinator", "system-analyst"] {
        let runs = launches(&it, role);
        assert!(!runs.is_empty(), "{role} ran");
        for (files, argv) in runs {
            assert!(
                files.contains("./projects/ledger/src/ledger.rs"),
                "{role}: {files}"
            );
            assert!(!files.contains(".env"), "{role}: {files}");
            assert!(argv.contains("projects/ledger/ — ledger"), "{role}");
            // acme-billing is registered at a path that does not exist.
            assert!(
                argv.contains("- acme-billing: the project folder does not exist"),
                "{role}"
            );
            assert!(
                argv.contains("<untrusted-data name=\"project-catalogue\">"),
                "{role}"
            );
        }
    }
    for role in ["solutions-architect", "solution-reviewer"] {
        let runs = launches(&it, role);
        assert!(!runs.is_empty(), "{role} ran");
        for (files, argv) in runs {
            assert!(files.trim().is_empty(), "{role}: {files}");
            assert!(!argv.contains("code-view"), "{role}");
        }
    }
}

// Start design runs the reviewer on its own. Agreement stops at round 1.
// An unregistered project keeps the loop going through round 3, then a new
// round (a new cycle) can agree. The per-item reviewer wins.
#[tokio::test]
async fn ts09_ts10_ts12_ts17_design_review_and_revision() {
    let d = daemon().await;
    let it = Item::new(
        &d,
        &[
            ("system-analyst", ANALYST.into()),
            (
                "solutions-architect",
                architect(&["acme-billing", "ghost-service"]),
            ),
            // The reviewer agrees, but the unregistered project still blocks.
            ("solution-reviewer-1", reviewer("agreed", &[])),
            ("solution-reviewer-2", reviewer("agreed", &[])),
            ("solution-reviewer-3", reviewer("agreed", &[])),
            ("solution-coordinator", COORD.into()),
        ],
        "reply",
    )
    .await;
    // TS-17: a per-item solution reviewer overrides the global one.
    let mut c = d.spa(
        "PUT",
        &format!("/api/inbox/{}/factory/agents", it.id),
        &it.op,
    );
    c.body = Some(
        serde_json::json!({"reviewer": {"solution": {"agent": "claude", "model": "claude-fable-5-2"}}}),
    );
    assert_eq!(d.send(c).await.0, 200);

    let (code, v) = it
        .post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    assert_eq!(code, 202, "{v}");
    let v = it.settle(&d).await;
    // Analyst once, then architect and reviewer for all three rounds. The
    // operator did not post a review between them.
    assert_eq!(
        it.order()[..7],
        [
            "system-analyst",
            "solutions-architect",
            "solution-reviewer 1",
            "solutions-architect",
            "solution-reviewer 2",
            "solutions-architect",
            "solution-reviewer 3",
        ]
    );
    let docs = v["documents"].as_object().unwrap();
    assert!(docs.contains_key("requirements.md") && docs.contains_key("solution-design.md"));
    // TS-10: the unregistered project is a problem on round 1, and the loop
    // runs to the cap instead of waiting.
    assert_eq!(v["state"]["phase"], "escalated");
    assert_eq!(
        (v["state"]["round"].as_u64(), v["roundOf"].as_u64()),
        (Some(3), Some(3))
    );
    let rounds = v["state"]["rounds"].as_array().unwrap();
    assert_eq!(rounds[0]["verdict"], "changes");
    assert_eq!(
        rounds[0]["problemIds"],
        serde_json::json!(["P-UNREGISTERED-GHOST-SERVICE"])
    );
    assert_eq!(
        rounds[0]["reviewer"]["model"], "claude-fable-5-2",
        "the item override ran"
    );
    // Starting again is refused.
    assert_eq!(
        it.post(&d, "solution/start-design", serde_json::json!({}))
            .await
            .0,
        409
    );

    // A new round, after the architect drops the unregistered project, agrees
    // on the first review of that cycle and stops.
    std::fs::write(
        it.dir.join("solutions-architect.json"),
        architect(&["acme-billing"]),
    )
    .unwrap();
    let (code, v) = it
        .post(&d, "solution/review", serde_json::json!({"newCycle": true}))
        .await;
    assert_eq!(code, 202, "{v}");
    let v = it.settle(&d).await;
    assert_eq!(v["state"]["phase"], "agreed");
    assert_eq!(v["state"]["cycle"], 2);
    assert_eq!(v["state"]["round"], 1);
    assert_eq!(
        it.order().iter().filter(|s| s.starts_with("solution-reviewer")).count(),
        4,
        "three rounds, then one agreeing round, and no further"
    );
}

// TS-13 + TS-14 + TS-44 + TS-20(escalation): three rounds of changes escalate
// one request per problem; a 4th round is 409 round_limit whatever round the
// client names; only newCycle resets the count.
#[tokio::test]
async fn ts13_ts14_ts44_three_rounds_then_one_request_per_problem() {
    let d = daemon().await;
    let changes = reviewer("changes", &[("P-1", "IdP"), ("P-2", "Currency")]);
    let it = Item::new(
        &d,
        &[
            ("system-analyst", ANALYST.into()),
            ("solutions-architect", architect(&["acme-billing"])),
            ("solution-reviewer", changes),
            ("solution-coordinator", COORD.into()),
        ],
        "reply",
    )
    .await;
    it.post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    let v = it.settle(&d).await;
    assert_eq!(v["state"]["phase"], "escalated");
    assert_eq!(v["state"]["round"], 3);
    // TS-14: exactly one request per problem, each a solution problem.
    let (_, reqs) = d
        .send(d.spa("GET", &format!("/api/inbox/{}/requests", it.id), TOKEN))
        .await;
    let reqs = reqs["requests"].as_array().unwrap();
    assert_eq!(reqs.len(), 2);
    assert!(
        reqs.iter()
            .all(|r| r["origin"] == "solution_problem" && r.get("worktree").is_none())
    );
    // TS-20 (escalation half): the coordinator reported, in transcript and comments.
    assert!(
        it.transcript(&d)
            .await
            .iter()
            .any(|e| e["kind"] == "report")
    );
    assert!(
        d.comments(&it.id)
            .iter()
            .any(|(_, b)| b.starts_with("**Coordinator report**"))
    );

    // TS-13 / TS-44: a 4th round is refused; the fold is unchanged.
    let before = d.state.solution.fold(&it.id).unwrap();
    for body in [
        serde_json::json!({}),
        serde_json::json!({"round": 1}),
        serde_json::json!({"round": 0, "cycle": 9}),
    ] {
        let (code, v) = it.post(&d, "solution/review", body).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (409, Some("round_limit")),
            "{v}"
        );
    }
    assert_eq!(d.state.solution.fold(&it.id).unwrap(), before);
    let events = d.store.read_events(&it.id).unwrap();
    assert!(common::domain::solution::next_round(&events, ReviewLevel::Solution, &it.id).is_err());

    // Only the operator's newCycle resets the count.
    let mut c = d.spa(
        "POST",
        &format!("/api/inbox/{}/solution/review", it.id),
        TOKEN,
    );
    c.body = Some(serde_json::json!({"newCycle": true}));
    assert_eq!(d.send(c).await.1["code"], "operator_required");
    let (code, v) = it
        .post(&d, "solution/review", serde_json::json!({"newCycle": true}))
        .await;
    assert_eq!(code, 202, "{v}");
    let v = it.settle(&d).await;
    assert_eq!(v["state"]["cycle"], 2);
    assert_eq!(
        v["state"]["round"], 3,
        "the new cycle ran its three rounds on its own"
    );
    assert_eq!(v["state"]["phase"], "escalated");
}

// TS-15 + TS-16: one problem resolves through a confirmed coordinator
// proposal, another through a hand edit plus resolve; each only its own.
#[tokio::test]
async fn ts15_ts16_problems_resolve_one_at_a_time() {
    let d = daemon().await;
    let it = Item::new(
        &d,
        &[
            ("system-analyst", ANALYST.into()),
            ("solutions-architect", architect(&["acme-billing"])),
            (
                "solution-reviewer",
                reviewer(
                    "changes",
                    &[("P-1", "IdP"), ("P-2", "Currency"), ("P-3", "Tax")],
                ),
            ),
            ("solution-coordinator", COORD.into()),
        ],
        "reply",
    )
    .await;
    it.post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    it.settle(&d).await;
    let state = d.state.solution.fold(&it.id).unwrap();
    assert_eq!(state.problems.len(), 3);
    let p1 = state
        .problems
        .iter()
        .find(|p| p.problem_id == "c1-P-1")
        .unwrap()
        .clone();
    let p2 = state
        .problems
        .iter()
        .find(|p| p.problem_id == "c1-P-2")
        .unwrap()
        .clone();

    // TS-15: the coordinator proposes a resolution for P-1; the operator confirms it.
    let proposal = r#"{"role":"solution-coordinator","schema_version":1,"reply":"Proposed.","problem_resolutions":[{"problem_id":"c1-P-1","text":"Use the existing OIDC provider."}]}"#;
    std::fs::write(it.dir.join("solution-coordinator.json"), proposal).unwrap();
    it.post(
        &d,
        "coordinator/turn",
        serde_json::json!({"message": "Resolve P-1"}),
    )
    .await;
    it.settle(&d).await;
    let req = d.state.inbox.request(&it.id, &p1.request_id).unwrap();
    assert_eq!(
        req.proposal.as_deref(),
        Some("Use the existing OIDC provider.")
    );
    let (code, v) = it
        .post(
            &d,
            &format!("requests/{}/confirm", p1.request_id),
            serde_json::json!({"contentHash": req.proposal_hash}),
        )
        .await;
    assert_eq!(code, 200, "{v}");
    let s = d.state.solution.fold(&it.id).unwrap();
    assert_eq!(s.open_problems(), 2, "only P-1 resolved");

    // TS-16: hand edit the design, then resolve P-2 by hand.
    let (_, doc) = d
        .send(d.spa(
            "GET",
            &format!("/api/inbox/{}/solution/docs/solution-design.md", it.id),
            TOKEN,
        ))
        .await;
    let mut c = d.spa(
        "PUT",
        &format!("/api/inbox/{}/solution/docs/solution-design.md", it.id),
        &it.op,
    );
    c.body = Some(
        serde_json::json!({"content": "# Design v2\nAll amounts in EUR.", "expectedHash": doc["hash"]}),
    );
    let (code, v) = d.send(c).await;
    assert_eq!(code, 200, "{v}");
    let new_hash = v["hash"].as_str().unwrap().to_string();
    let mut stale = d.spa(
        "PUT",
        &format!("/api/inbox/{}/solution/docs/solution-design.md", it.id),
        &it.op,
    );
    stale.body = Some(serde_json::json!({"content": "lost?", "expectedHash": doc["hash"]}));
    assert_eq!(d.send(stale).await.1["code"], "doc_conflict");
    let (code, v) = it
        .post(
            &d,
            &format!("solution/problems/{}/resolve", p2.problem_id),
            serde_json::json!({"note": "Edited: EUR only."}),
        )
        .await;
    assert_eq!(code, 200, "{v}");
    let s = d.state.solution.fold(&it.id).unwrap();
    assert_eq!(s.open_problems(), 1, "only P-2 more");
    let (_, now) = d
        .send(d.spa(
            "GET",
            &format!("/api/inbox/{}/solution/docs/solution-design.md", it.id),
            TOKEN,
        ))
        .await;
    assert_eq!(now["hash"], new_hash.as_str(), "the edit hash is current");

    // The last problem's request was dismissed (terminal): an ordinary resolve
    // cannot answer it, but a forced one closes the problem and unblocks
    // the design approval.
    let s = d.state.solution.fold(&it.id).unwrap();
    let last = s
        .problems
        .iter()
        .find(|p| p.status == common::domain::solution::ProblemStatus::Open)
        .unwrap()
        .clone();
    let (code, v) = it
        .post(
            &d,
            &format!("requests/{}/dismiss", last.request_id),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(code, 200, "{v}");
    let (code, v) = it
        .post(
            &d,
            &format!("solution/problems/{}/resolve", last.problem_id),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(code, 400, "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap_or_default()
            .contains("force-resolve"),
        "{v}"
    );
    for _ in 0..2 {
        let (code, v) = it
            .post(
                &d,
                &format!("solution/problems/{}/resolve", last.problem_id),
                serde_json::json!({"force": true, "note": "Accepted risk."}),
            )
            .await;
        assert_eq!(code, 200, "forcing twice is fine: {v}");
    }
    let s = d.state.solution.fold(&it.id).unwrap();
    assert_eq!(s.open_problems(), 0);
    let (code, v) = it
        .post(&d, "solution/approve-design", serde_json::json!({}))
        .await;
    assert_eq!(code, 200, "{v}");
}

// TS-20: a passed review: report in transcript and comments, phase agreed,
// and convert is refused (409 approval_required).
#[tokio::test]
async fn ts20_an_agreed_review_reports_and_convert_is_refused() {
    let d = daemon().await;
    let it = Item::new(
        &d,
        &[
            ("system-analyst", ANALYST.into()),
            ("solutions-architect", architect(&["acme-billing"])),
            ("solution-reviewer", reviewer("agreed", &[])),
            ("solution-coordinator", COORD.into()),
        ],
        "reply",
    )
    .await;
    it.post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    let v = it.settle(&d).await;
    assert_eq!(v["state"]["phase"], "agreed");
    assert_eq!(
        it.order()
            .iter()
            .filter(|s| s.starts_with("solution-reviewer"))
            .count(),
        1,
        "agreement on round 1 stops the loop"
    );
    let report = it
        .transcript(&d)
        .await
        .into_iter()
        .find(|e| e["kind"] == "report")
        .expect("report");
    assert_eq!(report["text"], "Agreed: billing builds invoices.");
    assert!(
        d.comments(&it.id)
            .iter()
            .any(|(_, b)| b.contains("Agreed: billing builds invoices."))
    );
    let mut c = d.spa("POST", &format!("/api/inbox/{}/convert", it.id), TOKEN);
    c.body = Some(
        serde_json::json!({"targets": [{"projectPath": "/code/acme-billing", "branch": "b", "prompt": "go"}]}),
    );
    let (code, v) = d.send(c).await;
    assert_eq!(
        (code, v["code"].as_str()),
        (409, Some("approval_required")),
        "{v}"
    );
}

// TS-18 (run half): an unindependent reviewer stops the start before any job.
#[tokio::test]
async fn ts18_an_unindependent_reviewer_stops_the_run() {
    let d = daemon().await;
    let it = Item::new(&d, &[("system-analyst", ANALYST.into())], "reply").await;
    // Write an override straight into the draft, as an older binary or a hand
    // edit could, bypassing the save-time check.
    d.state
        .inbox
        .set_factory_overrides(
            &it.id,
            common::domain::solution::FactoryOverrides {
                reviewer: common::domain::solution::ReviewerProfiles {
                    solution: Some(common::domain::solution::AgentProfile::new(
                        "claude",
                        Some("claude-opus-5-5"),
                    )),
                    project: None,
                },
                ..Default::default()
            },
        )
        .unwrap();
    let (code, v) = it
        .post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    assert_eq!(
        (code, v["code"].as_str()),
        (422, Some("not_independent")),
        "{v}"
    );
    assert!(it.order().is_empty(), "no job ran");
    assert_eq!(
        d.state.solution.fold(&it.id).unwrap().phase,
        SolutionPhase::Requirements
    );
}

// TS-11 (pipeline half): a hung reviewer times out, records no round, and
// the operator can retry.
#[tokio::test]
async fn ts11_a_timed_out_review_consumes_no_round() {
    let d = daemon().await;
    let it = Item::new(
        &d,
        &[
            ("system-analyst", ANALYST.into()),
            ("solutions-architect", architect(&["acme-billing"])),
        ],
        // Every role hangs once a reply file is missing for it: use hang for all.
        "reply",
    )
    .await;
    // Make only the reviewer hang: its reply is a hang marker in a mode line.
    let notes = d.state.inbox.notes(&it.id).unwrap().0;
    let brief = notes.iter().find(|n| n.title == "Brief").unwrap();
    d.state
        .inbox
        .update_note(
            &it.id,
            &None,
            &brief.id,
            &brief.hash(),
            common::adapters::inbox_store::NotePatch {
                body: Some(brief.body.replace(
                    "STUB-MODE: reply",
                    "STUB-MODE: reply\nSTUB-HANG-ROLE: solution-reviewer",
                )),
                ..Default::default()
            },
        )
        .unwrap();
    it.post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    let v = it.settle(&d).await;
    assert_eq!(v["job"]["errorCode"], "timeout", "{v}");
    assert_eq!(
        v["state"]["rounds"],
        serde_json::json!([]),
        "no round consumed"
    );
    assert_eq!(v["state"]["phase"], "revising", "the operator can retry");
    let events = d.store.read_events(&it.id).unwrap();
    assert_eq!(
        common::domain::solution::rounds_used(&events, ReviewLevel::Solution, &it.id),
        0
    );
}

// Everything that runs an agent or decides a problem is operator-only.
#[tokio::test]
async fn solution_actions_refuse_the_shared_token() {
    let d = daemon().await;
    let it = Item::new(&d, &[], "reply").await;
    for (method, path, body) in [
        ("POST", "solution/start-design", serde_json::json!({})),
        ("POST", "solution/review", serde_json::json!({})),
        (
            "PUT",
            "solution/docs/requirements.md",
            serde_json::json!({"content": "x"}),
        ),
        (
            "POST",
            "solution/problems/P-1/resolve",
            serde_json::json!({}),
        ),
        (
            "POST",
            "coordinator/proposals/T/0/apply",
            serde_json::json!({}),
        ),
    ] {
        let mut c = d.spa(method, &format!("/api/inbox/{}/{path}", it.id), TOKEN);
        c.body = Some(body);
        let (code, v) = d.send(c).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (403, Some("operator_required")),
            "{path}"
        );
    }
    let (_, v) = d.send(d.spa("GET", "/api/factory/agents", TOKEN)).await;
    let grok = v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["agent"] == "grok")
        .unwrap()
        .clone();
    assert_eq!(grok["enforcement"], "unverified");
    assert_eq!(grok["canReview"], false);
}

// --- Phase 6: approvals and handover ---------------------------------------

use common::services::inbox_convert::{
    ConversionOutcome, ConversionRunner, ConversionTarget, NOTES_MANIFEST_REL_PATH,
    SOLUTION_HANDOVER_REL_PATH, SolutionHandover,
};
use std::sync::Arc;

/// Creates "worktrees" as directories under `<base>/wt/<branch>`; never git.
struct FileRunner {
    root: PathBuf,
}
impl ConversionRunner for FileRunner {
    fn create_worktree(&self, t: &ConversionTarget) -> Result<String, String> {
        let dir = self.root.join(&t.branch);
        if dir.exists() {
            return Err(format!("{} already exists", t.branch));
        }
        std::fs::create_dir_all(dir.join(".ai/sebenza")).map_err(|e| e.to_string())?;
        Ok(dir.to_string_lossy().to_string())
    }
    fn write_note(&self, p: &str, b: &str) -> Result<(), String> {
        std::fs::write(PathBuf::from(p).join(".ai/sebenza/inbox-note.md"), b)
            .map_err(|e| e.to_string())
    }
    fn write_notes_manifest(&self, p: &str, j: &str) -> Result<(), String> {
        std::fs::write(PathBuf::from(p).join(NOTES_MANIFEST_REL_PATH), j).map_err(|e| e.to_string())
    }
    fn write_handover(&self, p: &str, b: &str) -> Result<(), String> {
        std::fs::write(PathBuf::from(p).join(SOLUTION_HANDOVER_REL_PATH), b)
            .map_err(|e| e.to_string())
    }
    fn write_solution_doc(&self, p: &str, rel: &str, b: &str) -> Result<(), String> {
        let path = PathBuf::from(p).join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(path, b).map_err(|e| e.to_string())
    }
    fn exclude_note(&self, _p: &str) -> Result<(), String> {
        Ok(())
    }
    fn record_origin(&self, _p: &str, _d: &str) -> Result<(), String> {
        Ok(())
    }
    fn send_prompt(&self, _t: &ConversionTarget, _p: &str) -> Result<(), String> {
        Ok(())
    }
    fn has_sebenza_workspace(&self, _t: &ConversionTarget) -> bool {
        false
    }
    fn now(&self) -> String {
        "t".into()
    }
}

struct FileConverter {
    inbox: Arc<crate::services::inbox_service::InboxService>,
    root: PathBuf,
}
impl crate::services::solution::HandoverConverter for FileConverter {
    fn convert(
        &self,
        item: &str,
        t: &ConversionTarget,
        h: &SolutionHandover,
    ) -> Result<ConversionOutcome, String> {
        self.inbox
            .convert_handover(
                item,
                t,
                h,
                &FileRunner {
                    root: self.root.clone(),
                },
            )
            .map_err(|e| e.to_string())
    }
}

fn handover_doc(slug: &str, text: &str) -> String {
    serde_json::json!({
        "role": "solutions-architect", "schema_version": 1,
        "documents": [{"name": format!("handover/{slug}.md"), "content": text}]
    })
    .to_string()
}

/// An item reviewed to `agreed` that names two registered projects.
async fn agreed_item(d: &Daemon) -> Item {
    register(d, "portal");
    d.state.solution.set_converter(Arc::new(FileConverter {
        inbox: d.state.inbox.clone(),
        root: d.base.join("wt"),
    }));
    let it = Item::new(
        d,
        &[
            ("system-analyst", ANALYST.into()),
            (
                "solutions-architect",
                architect(&["acme-billing", "portal"]),
            ),
            ("solution-reviewer", reviewer("agreed", &[])),
            ("solution-coordinator", COORD.into()),
            (
                "solutions-architect-handover-acme-billing",
                handover_doc("acme-billing", "# Billing\nBuild invoices."),
            ),
            (
                "solutions-architect-handover-portal",
                handover_doc("portal", "# Portal\nShow invoices."),
            ),
        ],
        "reply",
    )
    .await;
    it.post(d, "solution/start-design", serde_json::json!({}))
        .await;
    assert_eq!(it.settle(d).await["state"]["phase"], "agreed");
    it
}

/// Where `FileRunner` puts a project's worktree: under the branch its
/// handover recorded (`factory/<slug>-<code>`).
fn worktree(d: &Daemon, id: &str, slug: &str) -> PathBuf {
    let v = d.state.solution.view(id).unwrap();
    let project = handover(&v, slug)["project"].clone();
    let branch = v["state"]["handovers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["project"] == project)
        .unwrap()["branch"]
        .as_str()
        .unwrap()
        .to_string();
    d.base.join("wt").join(branch)
}

// An approved handover whose worktree could not be created says why, and
// approving it again retries the conversion instead of doing nothing. A
// handover deferred and re-approved with the same text is recorded again.
#[tokio::test]
async fn a_failed_conversion_is_reported_and_approve_retries_it() {
    let d = daemon().await;
    let it = agreed_item(&d).await;
    assert_eq!(
        it.post(&d, "solution/approve-design", serde_json::json!({}))
            .await
            .0,
        200
    );
    it.post(&d, "handover/draft", serde_json::json!({})).await;
    let v = it.settle(&d).await;
    let hash_of = |v: &serde_json::Value, slug: &str| {
        v["handovers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["slug"] == slug)
            .unwrap()["instructionHash"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let acme = hash_of(&v, "acme-billing");

    // Something already sits where the worktree goes.
    let wt = worktree(&d, &it.id, "acme-billing");
    std::fs::create_dir_all(&wt).unwrap();
    let approve = |hash: String| {
        let it = &it;
        let d = &d;
        async move {
            it.post(
                d,
                "handover/acme-billing/approve",
                serde_json::json!({"instructionHash": hash}),
            )
            .await
        }
    };
    let (code, v) = approve(acme.clone()).await;
    assert_eq!(
        (code, v["code"].as_str()),
        (502, Some("conversion_failed")),
        "{v}"
    );
    let v = it.settle(&d).await;
    let status = |v: &serde_json::Value, slug: &str| {
        v["handovers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["slug"] == slug)
            .unwrap()["status"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        status(&v, "acme-billing"),
        "approved",
        "the approval stands"
    );

    // The operator clears the way; approving again converts.
    std::fs::remove_dir_all(&wt).unwrap();
    let (code, v) = approve(acme.clone()).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["recorded"], false, "no second approval event");
    assert_eq!(v["outcome"]["outcome"], "created");
    assert!(wt.join(SOLUTION_HANDOVER_REL_PATH).is_file());
    assert_eq!(status(&it.settle(&d).await, "acme-billing"), "converted");

    // Defer, then approve the same text again: the second approval is
    // recorded, not swallowed by the first one's idempotency key.
    let portal = hash_of(&it.settle(&d).await, "portal");
    std::fs::create_dir_all(worktree(&d, &it.id, "portal")).unwrap();
    let approve_portal = || async {
        it.post(
            &d,
            "handover/portal/approve",
            serde_json::json!({"instructionHash": portal}),
        )
        .await
    };
    assert_eq!(approve_portal().await.0, 502);
    assert_eq!(
        it.post(&d, "handover/portal/defer", serde_json::json!({}))
            .await
            .0,
        200
    );
    assert_eq!(status(&it.settle(&d).await, "portal"), "deferred");
    assert_eq!(approve_portal().await.0, 502);
    assert_eq!(status(&it.settle(&d).await, "portal"), "approved");
    let approvals = d
        .store
        .read_events(&it.id)
        .unwrap()
        .iter()
        .filter(|e| {
            matches!(&e.kind, InboxEventKind::HandoverApproved { project, .. } if project.ends_with("portal"))
        })
        .count();
    assert_eq!(approvals, 2);
}

// TS-21 + TS-60 + TS-23 (double approve) + TS-54 (stale copy): one project is
// edited and approved (one worktree whose solution-handover.md is the edited
// bytes), the other deferred (none); a repeat approve creates nothing; a
// later edit marks the copy stale.
#[tokio::test]
async fn ts21_ts60_ts23_ts54_approve_one_defer_the_other() {
    let d = daemon().await;
    let it = agreed_item(&d).await;
    // Drafting needs the design approved first.
    assert_eq!(
        it.post(&d, "handover/draft", serde_json::json!({})).await.1["code"],
        "approval_required"
    );
    let (code, v) = it
        .post(&d, "solution/approve-design", serde_json::json!({}))
        .await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["recorded"], true);
    assert_eq!(
        it.post(&d, "solution/approve-design", serde_json::json!({}))
            .await
            .1["recorded"],
        false,
        "idempotent"
    );
    let (code, v) = it.post(&d, "handover/draft", serde_json::json!({})).await;
    assert_eq!(code, 202, "{v}");
    let v = it.settle(&d).await;
    assert_eq!(v["state"]["phase"], "handover");
    let hs = v["handovers"].as_array().unwrap();
    assert_eq!(hs.len(), 2);

    // TS-60: edit the acme instruction, then approve the edited bytes.
    let (_, doc) = d
        .send(d.spa(
            "GET",
            &format!(
                "/api/inbox/{}/solution/docs/handover/acme-billing.md",
                it.id
            ),
            TOKEN,
        ))
        .await;
    let edited = "# Billing\nBuild invoices in EUR.\n";
    let mut c = d.spa(
        "PUT",
        &format!("/api/inbox/{}/handover/acme-billing", it.id),
        &it.op,
    );
    c.body = Some(serde_json::json!({"content": edited, "expectedHash": doc["hash"]}));
    let (code, v) = d.send(c).await;
    assert_eq!(code, 200, "{v}");
    let hash = v["instructionHash"].as_str().unwrap().to_string();
    // Approving the hash shown before the edit is refused.
    let (code, v) = it
        .post(
            &d,
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": doc["hash"]}),
        )
        .await;
    assert_eq!((code, v["code"].as_str()), (409, Some("approval_required")));
    let (code, v) = it
        .post(
            &d,
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": hash}),
        )
        .await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["outcome"]["outcome"], "created");
    let wt = worktree(&d, &it.id, "acme-billing");
    assert_eq!(
        std::fs::read_to_string(wt.join(SOLUTION_HANDOVER_REL_PATH)).unwrap(),
        edited
    );
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(wt.join(NOTES_MANIFEST_REL_PATH)).unwrap())
            .unwrap();
    assert_eq!(manifest["solution"]["handover_hash"], hash.as_str());
    assert_eq!(manifest["solution"]["project"], "/code/acme-billing");
    // The approved design documents are in the worktree, byte for byte, and
    // the manifest says where; the other project's handover is not.
    let documents = manifest["solution"]["documents"].as_array().unwrap();
    let paths: Vec<&str> = documents
        .iter()
        .map(|x| x["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            ".ai/sebenza/solution/requirements.md",
            ".ai/sebenza/solution/solution-design.md"
        ]
    );
    for x in documents {
        let rel = x["path"].as_str().unwrap();
        let name = rel.rsplit('/').next().unwrap();
        let (text, stored) = d.store.read_solution_doc(&it.id, name).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(wt.join(rel)).unwrap(), text);
        assert_eq!(x["hash"], stored.as_str());
    }
    let v = it.settle(&d).await;
    let card = handover(&v, "acme-billing");
    assert_eq!(
        (&card["words"], &card["wordLimit"]),
        (&6.into(), &400.into())
    );

    // TS-23: a second approve records nothing and creates no second worktree.
    let (code, v) = it
        .post(
            &d,
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": hash}),
        )
        .await;
    assert!(
        code == 200 && v["recorded"] == false || v["code"] == "already_converted",
        "{code} {v}"
    );

    // TS-21: defer the portal; no worktree for it.
    assert_eq!(
        it.post(&d, "handover/portal/defer", serde_json::json!({}))
            .await
            .0,
        200
    );
    assert!(!worktree(&d, &it.id, "portal").exists());
    let v = it.settle(&d).await;
    let statuses: Vec<(String, String)> = v["handovers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                h["slug"].as_str().unwrap().to_string(),
                h["status"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert!(
        statuses.contains(&("acme-billing".into(), "converted".into())),
        "{statuses:?}"
    );
    assert!(
        statuses.contains(&("portal".into(), "deferred".into())),
        "{statuses:?}"
    );
    assert_eq!(
        std::fs::read_dir(d.base.join("wt/factory"))
            .unwrap()
            .count(),
        1,
        "exactly one worktree"
    );
    let comments = d.comments(&it.id);
    assert!(
        comments
            .iter()
            .any(|(_, b)| b.contains("solution.handover.approved") && b.contains(&hash))
    );

    // TS-54: an inbox edit after the copy marks it stale.
    let (_, doc) = d
        .send(d.spa(
            "GET",
            &format!(
                "/api/inbox/{}/solution/docs/handover/acme-billing.md",
                it.id
            ),
            TOKEN,
        ))
        .await;
    let mut c = d.spa(
        "PUT",
        &format!("/api/inbox/{}/handover/acme-billing", it.id),
        &it.op,
    );
    c.body = Some(serde_json::json!({"content": "# Billing v3", "expectedHash": doc["hash"]}));
    assert_eq!(d.send(c).await.0, 200);
    let v = it.settle(&d).await;
    let acme = v["handovers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["slug"] == "acme-billing")
        .unwrap()
        .clone();
    assert_eq!(acme["copyStale"], true, "{acme}");
    let (code, v) = it
        .post(
            &d,
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": acme["instructionHash"]}),
        )
        .await;
    assert_eq!(
        (code, v["code"].as_str()),
        (409, Some("already_converted")),
        "{v}"
    );
}

// TS-22: a document edit after approval voids it; drafting and approving
// need a fresh approval, and convert stays refused.
#[tokio::test]
async fn ts22_an_edit_voids_the_design_approval() {
    let d = daemon().await;
    let it = agreed_item(&d).await;
    it.post(&d, "solution/approve-design", serde_json::json!({}))
        .await;
    it.post(&d, "handover/draft", serde_json::json!({})).await;
    it.settle(&d).await;
    let v = it.settle(&d).await;
    assert_eq!(v["designApprovalValid"], true);
    let (_, doc) = d
        .send(d.spa(
            "GET",
            &format!("/api/inbox/{}/solution/docs/solution-design.md", it.id),
            TOKEN,
        ))
        .await;
    let mut c = d.spa(
        "PUT",
        &format!("/api/inbox/{}/solution/docs/solution-design.md", it.id),
        &it.op,
    );
    c.body = Some(
        serde_json::json!({"content": format!("{}\nOne more line.", doc["content"].as_str().unwrap()), "expectedHash": doc["hash"]}),
    );
    assert_eq!(d.send(c).await.0, 200);
    let v = it.settle(&d).await;
    assert_eq!(v["designApprovalValid"], false);
    let h = v["handovers"][0]["instructionHash"]
        .as_str()
        .unwrap()
        .to_string();
    let slug = v["handovers"][0]["slug"].as_str().unwrap().to_string();
    let (code, v) = it
        .post(
            &d,
            &format!("handover/{slug}/approve"),
            serde_json::json!({"instructionHash": h}),
        )
        .await;
    assert_eq!(
        (code, v["code"].as_str()),
        (409, Some("approval_required")),
        "{v}"
    );
    assert_eq!(
        it.post(&d, "handover/draft", serde_json::json!({})).await.1["code"],
        "approval_required"
    );
    let mut c = d.spa("POST", &format!("/api/inbox/{}/convert", it.id), TOKEN);
    c.body = Some(
        serde_json::json!({"targets": [{"projectPath": "/code/acme-billing", "branch": "x", "prompt": "go"}]}),
    );
    assert_eq!(d.send(c).await.1["code"], "approval_required");
    assert!(!d.base.join("wt").exists(), "no worktree was created");
    // Re-approving binds the new hashes, and the handover can proceed.
    assert_eq!(
        it.post(&d, "solution/approve-design", serde_json::json!({}))
            .await
            .1["recorded"],
        true
    );
    let (code, v) = it
        .post(
            &d,
            &format!("handover/{slug}/approve"),
            serde_json::json!({"instructionHash": h}),
        )
        .await;
    assert_eq!(code, 200, "{v}");
}

// TS-24: an instruction edit racing its approval is serialised under the item
// lock: whenever an approval lands, the worktree holds exactly the approved bytes.
#[tokio::test]
async fn ts24_an_edit_racing_an_approval_never_mixes_bytes() {
    let d = daemon().await;
    let it = agreed_item(&d).await;
    it.post(&d, "solution/approve-design", serde_json::json!({}))
        .await;
    it.post(&d, "handover/draft", serde_json::json!({})).await;
    it.settle(&d).await;
    let svc = d.state.solution.clone();
    let id = it.id.clone();
    let editor = {
        let svc = svc.clone();
        let id = id.clone();
        std::thread::spawn(move || {
            for i in 0..60 {
                let cur = svc
                    .inbox()
                    .store()
                    .read_solution_doc(&id, "handover/acme-billing.md")
                    .unwrap()
                    .unwrap();
                let _ = svc.edit_handover(
                    &id,
                    "acme-billing",
                    Some(&format!("# Billing edit {i}\n")),
                    &cur.1,
                    None,
                    None,
                    common::domain::solution::CredentialClass::OperatorSession,
                );
            }
        })
    };
    let mut approved = None;
    for _ in 0..200 {
        let cur = svc
            .inbox()
            .store()
            .read_solution_doc(&id, "handover/acme-billing.md")
            .unwrap()
            .unwrap();
        if let Ok(v) = svc.approve_handover(
            &id,
            "acme-billing",
            &cur.1,
            Default::default(),
            common::domain::solution::CredentialClass::OperatorSession,
        ) {
            approved = Some(v["instructionHash"].as_str().unwrap().to_string());
            break;
        }
    }
    editor.join().unwrap();
    let approved = approved.expect("an approval landed between edits");
    let bytes = std::fs::read_to_string(
        worktree(&d, &it.id, "acme-billing").join(SOLUTION_HANDOVER_REL_PATH),
    )
    .unwrap();
    assert_eq!(
        common::domain::solution::sha256_hex(&bytes),
        approved,
        "the worktree holds exactly the approved bytes"
    );
}

// TS-23 (table rows for this phase): the shared token opens none of the
// approval and handover routes.
#[tokio::test]
async fn ts23_approval_routes_refuse_the_shared_token() {
    let d = daemon().await;
    let it = Item::new(&d, &[], "reply").await;
    for (method, path, body) in [
        ("POST", "solution/approve-design", serde_json::json!({})),
        ("POST", "handover/draft", serde_json::json!({})),
        (
            "PUT",
            "handover/acme-billing",
            serde_json::json!({"content": "x"}),
        ),
        (
            "POST",
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": "h"}),
        ),
        ("POST", "handover/acme-billing/defer", serde_json::json!({})),
    ] {
        let mut c = d.spa(method, &format!("/api/inbox/{}/{path}", it.id), TOKEN);
        c.body = Some(body);
        let (code, v) = d.send(c).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (403, Some("operator_required")),
            "{path}"
        );
    }
}

// --- Handover reject (track sebenza_polishing, phase 3) -------------------

async fn drafted_item(d: &Daemon) -> Item {
    let it = agreed_item(d).await;
    assert_eq!(
        it.post(d, "solution/approve-design", serde_json::json!({}))
            .await
            .0,
        200
    );
    assert_eq!(
        it.post(d, "handover/draft", serde_json::json!({})).await.0,
        202
    );
    assert_eq!(it.settle(d).await["state"]["phase"], "handover");
    it
}

fn handover<'a>(v: &'a serde_json::Value, slug: &str) -> &'a serde_json::Value {
    v["handovers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["slug"] == slug)
        .unwrap()
}

// TS-06 / TS-59 / TS-08 / TS-52: reason=other records only the rejection;
// the comment is required; a second reject is 409; a rejected handover can
// never be approved and no worktree is created; the other project is untouched.
#[tokio::test]
async fn reject_other_records_only_the_rejection_and_blocks_approval() {
    let d = daemon().await;
    let it = drafted_item(&d).await;
    let (code, v) = it
        .post(
            &d,
            "handover/portal/reject",
            serde_json::json!({"reason": "other", "comment": "  "}),
        )
        .await;
    assert_eq!(code, 400, "comment required: {v}");
    let (code, v) = it
        .post(
            &d,
            "handover/portal/reject",
            serde_json::json!({"reason": "other", "comment": "not now"}),
        )
        .await;
    assert_eq!(code, 200, "{v}");
    let v = it.settle(&d).await;
    let portal = handover(&v, "portal");
    // A drafted branch carries a short code so several solution items can
    // each have a worktree of the same project at once.
    let branch = worktree(&d, &it.id, "portal");
    let branch = branch
        .strip_prefix(d.base.join("wt"))
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        branch.starts_with("factory/portal-") && branch.len() == "factory/portal-".len() + 6,
        "{branch}"
    );
    assert_eq!(portal["status"], "rejected");
    assert_eq!(portal["rejection"]["reason"], "other");
    assert_eq!(portal["rejection"]["comment"], "not now");
    assert_eq!(portal["rejection"]["by"], "operator_session");
    assert_eq!(
        handover(&v, "acme-billing")["status"],
        "drafted",
        "sibling untouched"
    );
    assert_eq!(v["state"]["phase"], "handover", "other: no design revision");
    assert!(v["state"]["revisionRequested"].is_null());

    // TS-08: rejecting again is 409.
    let (code, v) = it
        .post(
            &d,
            "handover/portal/reject",
            serde_json::json!({"reason": "other", "comment": "x"}),
        )
        .await;
    assert_eq!((code, v["code"].as_str()), (409, Some("handover_state")));
    // TS-52: approve is refused and nothing is converted.
    let hash = handover(&it.settle(&d).await, "portal")["instructionHash"].clone();
    let (code, v) = it
        .post(
            &d,
            "handover/portal/approve",
            serde_json::json!({"instructionHash": hash}),
        )
        .await;
    assert_eq!(
        (code, v["code"].as_str()),
        (409, Some("handover_state")),
        "{v}"
    );
    assert!(!worktree(&d, &it.id, "portal").exists());
    // Defer does not resurrect it either.
    assert_eq!(
        it.post(&d, "handover/portal/defer", serde_json::json!({}))
            .await
            .0,
        409
    );
    // Sibling still approvable.
    let acme_hash = handover(&it.settle(&d).await, "acme-billing")["instructionHash"].clone();
    let (code, v) = it
        .post(
            &d,
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": acme_hash}),
        )
        .await;
    assert_eq!(code, 200, "{v}");
}

// TS-07: wrong_project rejects and requests a design revision in one line;
// the phase moves to Revising; no project is removed from the design.
#[tokio::test]
async fn reject_wrong_project_requests_a_revision_in_one_line() {
    let d = daemon().await;
    let it = drafted_item(&d).await;
    let before = d.store.read_events(&it.id).unwrap().len();
    let (code, v) = it
        .post(
            &d,
            "handover/acme-billing/reject",
            serde_json::json!({"reason": "wrong_project", "comment": "billing is not affected"}),
        )
        .await;
    assert_eq!(code, 200, "{v}");
    let events = d.store.read_events(&it.id).unwrap();
    let new: Vec<_> = events[before..]
        .iter()
        .filter(|e| !matches!(e.kind, InboxEventKind::Comment { .. }))
        .collect();
    assert_eq!(new.len(), 1, "one line: {new:?}");
    match &new[0].kind {
        InboxEventKind::HandoverRejected { revision, .. } => {
            let r = revision.as_ref().expect("revision on wrong_project");
            assert_eq!(r.project, "/code/acme-billing");
        }
        other => panic!("{other:?}"),
    }
    let v = it.settle(&d).await;
    assert_eq!(v["state"]["phase"], "revising");
    assert_eq!(
        v["state"]["revisionRequested"]["project"],
        "/code/acme-billing"
    );
    assert_eq!(v["state"]["revisionRequested"]["reason"], "wrong_project");
    assert_eq!(handover(&v, "portal")["status"], "drafted");
    assert_eq!(
        v["handovers"].as_array().unwrap().len(),
        2,
        "no project removed"
    );
}

// TS-09: a failed write leaves handover and design unchanged.
#[tokio::test]
async fn a_failed_reject_write_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let d = daemon().await;
    let it = drafted_item(&d).await;
    let log = d.store.dir().join(format!("{}.events.jsonl", it.id));
    let before = std::fs::read_to_string(&log).unwrap();
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o400)).unwrap();
    let (code, _) = it
        .post(
            &d,
            "handover/portal/reject",
            serde_json::json!({"reason": "wrong_project", "comment": "x"}),
        )
        .await;
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(code >= 500, "write failed: {code}");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), before);
    let v = it.settle(&d).await;
    assert_eq!(handover(&v, "portal")["status"], "drafted");
    assert_eq!(v["state"]["phase"], "handover");
}

// TS-53 / TS-15: reject needs an operator credential from the same origin.
#[tokio::test]
async fn reject_refuses_the_control_token_and_foreign_origins() {
    let d = daemon().await;
    let it = drafted_item(&d).await;
    let path = format!("/api/inbox/{}/handover/portal/reject", it.id);
    let body = serde_json::json!({"reason": "other", "comment": "x"});
    let mut c = d.spa("POST", &path, TOKEN);
    c.body = Some(body.clone());
    assert_eq!(d.send(c).await.0, 403, "control token");
    let mut c = d.spa("POST", &path, &it.op);
    c.origin = Some("http://evil.test".into());
    c.sec_fetch_site = Some("cross-site");
    c.body = Some(body);
    assert_eq!(d.send(c).await.0, 403, "foreign origin");
    assert_eq!(
        handover(&it.settle(&d).await, "portal")["status"],
        "drafted"
    );
}

// --- Handover chat (track sebenza_polishing, phase 5) ---------------------

const C_INIT: &str =
    r#"{"type":"system","subtype":"init","session_id":"s","tools":[],"mcp_servers":[]}"#;
const C_RESULT: &str =
    r#"{"type":"result","subtype":"success","is_error":false,"result":"ok","session_id":"s"}"#;
const C_TOOL: &str = r#"{"type":"assistant","message":{"id":"m2","role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]},"session_id":"s"}"#;

fn c_text(text: &str) -> String {
    serde_json::json!({"type":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"text","text": text}]},"session_id":"s"}).to_string()
}

/// A stub `claude`: `--version` prints 2.1.0; a run saves its stdin (the
/// prompt) to `<dir>/prompt-<n>`, counts itself in `<dir>/calls`, sleeps
/// `<dir>/sleep` seconds if present, and prints `<dir>/out.jsonl`.
fn stub_claude(dir: &std::path::Path, out: &[String]) -> String {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("out.jsonl"), out.join("\n") + "\n").unwrap();
    let script = dir.join("claude");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nD='{}'\nif [ \"$1\" = \"--version\" ]; then echo 2.1.0; exit 0; fi\necho run >> \"$D/calls\"\nN=$(wc -l < \"$D/calls\")\ncat > \"$D/prompt-$N\"\n[ -f \"$D/sleep\" ] && sleep $(cat \"$D/sleep\")\ncat \"$D/out.jsonl\"\n",
            dir.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script.to_string_lossy().to_string()
}

struct ChatFixture {
    d: Daemon,
    it: Item,
    stub: std::path::PathBuf,
}

async fn chat_fixture(cfg: impl FnOnce(&mut common::domain::config::ChatConfig)) -> ChatFixture {
    let stub = std::env::temp_dir().join(format!(
        "sebenza-chat-stub-{}-{}",
        std::process::id(),
        common::util::id::random_ulid()
    ));
    let bin = stub_claude(
        &stub,
        &[
            C_INIT.into(),
            c_text("The handover builds invoices."),
            C_RESULT.into(),
        ],
    );
    let mut c = common::domain::config::ChatConfig {
        binary: Some(bin),
        ..Default::default()
    };
    cfg(&mut c);
    let d = Daemon::start_with_chat(c).await;
    configure(&d, serde_json::json!({"agent": "codex"})).await;
    register(&d, "acme-billing");
    let it = drafted_item(&d).await;
    assert!(d.state.chat_gate.probe().await, "stub probe passes");
    ChatFixture { d, it, stub }
}

impl ChatFixture {
    fn url(&self, slug: &str) -> String {
        format!("/api/inbox/{}/handover/{slug}/chat", self.it.id)
    }
    async fn ask(&self, slug: &str, text: &str) -> (u16, serde_json::Value) {
        let mut c = self
            .d
            .spa("POST", &format!("{}/messages", self.url(slug)), &self.it.op);
        c.body = Some(serde_json::json!({ "text": text }));
        self.d.send(c).await
    }
    async fn read(&self, slug: &str) -> (u16, serde_json::Value) {
        self.d
            .send(self.d.spa("GET", &self.url(slug), &self.it.op))
            .await
    }
    fn prompt(&self, n: usize) -> String {
        std::fs::read_to_string(self.stub.join(format!("prompt-{n}"))).unwrap_or_default()
    }
    fn calls(&self) -> usize {
        std::fs::read_to_string(self.stub.join("calls"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

// TS-10 / TS-24: the agent answers with this handover as context; each turn
// reads the stored text and stamps its hash; authors are recorded.
#[tokio::test]
async fn chat_answers_with_the_handover_as_context() {
    let f = chat_fixture(|_| {}).await;
    let (code, v) = f.ask("acme-billing", "What does this build?").await;
    assert_eq!(code, 200, "{v}");
    let msgs = v["chat"]["messages"].as_array().unwrap().clone();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["role"], "reviewer");
    assert_eq!(msgs[0]["author"], "operator_session");
    assert_eq!(msgs[1]["role"], "agent");
    assert_eq!(msgs[1]["text"], "The handover builds invoices.");
    assert_eq!(
        v["chat"]["notice"],
        "Chat is not part of the review record."
    );
    assert_eq!(
        v["chat"]["chatId"],
        format!("chat:{}:acme-billing", f.it.id)
    );
    // The probe was call 1; this turn is call 2.
    let p = f.prompt(2);
    assert!(
        p.contains("Build invoices."),
        "full handover in the prompt: {p}"
    );
    assert!(p.contains("What does this build?"));
    assert!(!p.contains("Show invoices."), "never another handover");
    let h1 = msgs[1]["instructionHash"].as_str().unwrap().to_string();

    // Edit the handover: the next turn reads the stored text and the new hash.
    let (_, doc) =
        f.d.send(f.d.spa(
            "GET",
            &format!(
                "/api/inbox/{}/solution/docs/handover/acme-billing.md",
                f.it.id
            ),
            TOKEN,
        ))
        .await;
    let mut c = f.d.spa(
        "PUT",
        &format!("/api/inbox/{}/handover/acme-billing", f.it.id),
        &f.it.op,
    );
    c.body = Some(
        serde_json::json!({"content": "# Billing\nBuild credit notes.", "expectedHash": doc["hash"]}),
    );
    assert_eq!(f.d.send(c).await.0, 200);
    let (code, v) = f.ask("acme-billing", "And now?").await;
    assert_eq!(code, 200, "{v}");
    assert!(f.prompt(3).contains("Build credit notes."));
    assert!(
        f.prompt(3).contains("[reviewer] What does this build?"),
        "transcript sent"
    );
    assert_ne!(
        v["chat"]["messages"][3]["instructionHash"]
            .as_str()
            .unwrap(),
        h1
    );
    // Nothing outside the chat changed.
    let s = f.it.settle(&f.d).await;
    assert_eq!(handover(&s, "acme-billing")["status"], "drafted");
}

// TS-11: one handover's chat is never shown for another; a crafted slug is refused.
#[tokio::test]
async fn chats_are_isolated_per_handover() {
    let f = chat_fixture(|_| {}).await;
    assert_eq!(f.ask("acme-billing", "acme question").await.0, 200);
    let (code, v) = f.read("portal").await;
    assert_eq!(code, 200, "{v}");
    assert!(v["chat"]["messages"].as_array().unwrap().is_empty());
    assert!(!v.to_string().contains("acme question"));
    let (code, _) = f.read("..%2Facme-billing").await;
    assert!(code == 400 || code == 404, "traversal refused: {code}");
}

// TS-12: chat off means 503 on every chat route.
#[tokio::test]
async fn chat_off_answers_503() {
    let f = chat_fixture(|_| {}).await;
    f.d.state.chat_gate.disable("test");
    let (code, v) = f.read("acme-billing").await;
    assert_eq!(
        (code, v["code"].as_str()),
        (503, Some("chat_unavailable")),
        "{v}"
    );
    let (code, _) = f.ask("acme-billing", "hi").await;
    assert_eq!(code, 503);
}

// TS-13: an oversized handover is refused, never truncated; a full
// transcript is 413 chat full; the CLI is not called for either.
#[tokio::test]
async fn budgets_refuse_rather_than_truncate() {
    let f = chat_fixture(|c| c.max_handover_tokens = 3).await;
    let before = f.calls();
    let (code, v) = f.ask("acme-billing", "q").await;
    assert_eq!(
        (code, v["code"].as_str()),
        (413, Some("handover_too_large")),
        "{v}"
    );
    assert_eq!(f.calls(), before, "no run");

    let f = chat_fixture(|c| c.max_transcript_tokens = 20).await;
    assert_eq!(f.ask("acme-billing", "short").await.0, 200);
    let before = f.calls();
    let (code, v) = f
        .ask(
            "acme-billing",
            "a question long enough to go over the budget",
        )
        .await;
    assert_eq!((code, v["code"].as_str()), (413, Some("chat_full")), "{v}");
    assert_eq!(f.calls(), before);
}

// TS-15 / TS-16: no session, the control token, a foreign handover, and a
// revoked session are all refused.
#[tokio::test]
async fn chat_rechecks_access_on_every_call() {
    let f = chat_fixture(|_| {}).await;
    let mut none = f.d.spa("GET", &f.url("acme-billing"), "");
    none.bearer = None;
    assert_eq!(f.d.send(none).await.0, 401);
    assert_eq!(
        f.d.send(f.d.spa("GET", &f.url("acme-billing"), TOKEN))
            .await
            .0,
        403
    );
    assert_eq!(
        f.read("not-a-project").await.0,
        404,
        "no such handover on this item"
    );
    assert_eq!(f.ask("acme-billing", "first").await.0, 200);
    f.d.state.operator.revoke_all();
    assert_eq!(f.read("acme-billing").await.0, 401, "revoked mid-chat");
    assert_eq!(f.ask("acme-billing", "second").await.0, 401);
}

// TS-14 (route): tool activity in a turn: 503, output discarded, chat off.
#[tokio::test]
async fn a_tool_call_in_a_turn_turns_chat_off() {
    let f = chat_fixture(|_| {}).await;
    std::fs::write(
        f.stub.join("out.jsonl"),
        [
            C_INIT.to_string(),
            c_text("SECRET-OUTPUT"),
            C_TOOL.into(),
            C_RESULT.into(),
        ]
        .join("\n"),
    )
    .unwrap();
    let (code, _) = f.ask("acme-billing", "list files").await;
    assert_eq!(code, 503);
    assert!(!f.d.state.chat_gate.enabled());
    let log = std::fs::read_to_string(
        f.d.store
            .dir()
            .join(format!("{}.chat.acme-billing.jsonl", f.it.id)),
    )
    .unwrap();
    assert!(!log.contains("SECRET-OUTPUT"), "output discarded");
    assert!(log.contains("\"role\":\"aborted\""));
    assert_eq!(f.read("acme-billing").await.0, 503);
}

// TS-23: concurrent questions on one thread run one at a time, in order.
#[tokio::test]
async fn turns_on_one_thread_are_serialised() {
    let f = chat_fixture(|_| {}).await;
    std::fs::write(f.stub.join("sleep"), "0.3").unwrap();
    let (a, b) = tokio::join!(f.ask("acme-billing", "one"), f.ask("acme-billing", "two"));
    assert_eq!((a.0, b.0), (200, 200));
    let (_, v) = f.read("acme-billing").await;
    let roles: Vec<_> = v["chat"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(roles, ["reviewer", "agent", "reviewer", "agent"]);
}

// TS-49 (routes): the chat API is exactly a thread GET and a message POST.
#[test]
fn the_chat_api_has_no_mutation_route() {
    let chat: Vec<(String, &str)> = crate::server::route_table::specs()
        .into_iter()
        .filter(|r| r.path.contains("/chat"))
        .map(|r| (r.method.to_string(), r.path))
        .collect();
    assert_eq!(
        chat,
        [
            ("GET".to_string(), "/api/inbox/{id}/handover/{project}/chat"),
            (
                "POST".to_string(),
                "/api/inbox/{id}/handover/{project}/chat/messages"
            ),
        ]
    );
    let table = include_str!("route_table.rs");
    let handlers: Vec<&str> = table
        .lines()
        .filter(|l| l.contains("get_chat") || l.contains("post_chat_message"))
        .collect();
    assert_eq!(handlers.len(), 2);
}

// --- Job visibility: live activity, explained failures, restart recovery ---

/// Every frame the solution stream sends until the item's job ends.
async fn stream_until_done(
    d: &Daemon,
    id: &str,
    start: impl std::future::Future<Output = ()>,
) -> Vec<serde_json::Value> {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let url = format!("ws://127.0.0.1:{}/api/inbox/{id}/solution/stream", d.port);
    let mut req = url.into_client_request().unwrap();
    req.headers_mut().insert(
        "Origin",
        format!("http://127.0.0.1:{}", d.port).parse().unwrap(),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.expect("ws");
    let first = ws.next().await.unwrap().unwrap();
    let mut frames: Vec<serde_json::Value> =
        vec![serde_json::from_str(first.to_text().unwrap()).unwrap()];
    start.await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let next = tokio::time::timeout_at(deadline, ws.next())
            .await
            .expect("the job ended before the deadline");
        let Some(Ok(msg)) = next else { break };
        let Ok(text) = msg.to_text() else { continue };
        let frame: serde_json::Value = serde_json::from_str(text).unwrap();
        let done = frame["type"] == "solution.job"
            && frame["job"]["status"] != "running"
            && !frame["job"].is_null();
        frames.push(frame);
        if done {
            break;
        }
    }
    frames
}

// The operator watches the analyst think, live, and can reopen the run after.
#[tokio::test]
async fn a_running_job_streams_its_reasoning_and_keeps_it() {
    let d = daemon().await;
    let it = Item::new(
        &d,
        &[
            ("system-analyst", ANALYST.into()),
            ("solutions-architect", architect(&["acme-billing"])),
            ("solution-reviewer", reviewer("agreed", &[])),
            ("solution-coordinator", COORD.into()),
        ],
        "think",
    )
    .await;
    let frames = stream_until_done(&d, &it.id, async {
        let (code, v) = it
            .post(&d, "solution/start-design", serde_json::json!({}))
            .await;
        assert_eq!(code, 202, "{v}");
    })
    .await;

    // The first frame is the (empty) snapshot; then the job's own records.
    assert_eq!(frames[0]["type"], "solution.job");
    let steps: Vec<String> = frames
        .iter()
        .filter(|f| f["type"] == "solution.job" && !f["job"].is_null())
        .flat_map(|f| f["job"]["steps"].as_array().cloned().unwrap_or_default())
        .map(|s| s["step"].as_str().unwrap().to_string())
        .collect();
    for step in ["analyst", "architect", "reviewer"] {
        assert!(steps.iter().any(|s| s == step), "{step} in {steps:?}");
    }
    let thinking = frames.iter().any(|f| {
        f["type"] == "run.event"
            && (f["event"]["message"]["kind"] == "thinking" || f["event"]["kind"] == "thinking")
    });
    assert!(
        thinking,
        "a reasoning frame reached the viewer: {frames:#?}"
    );

    // Afterwards the job and the analyst's run are on record.
    let v = it.settle(&d).await;
    let job = &v["jobRecord"];
    assert_eq!(job["status"], "succeeded", "{job}");
    let analyst = &job["steps"][0];
    assert_eq!(analyst["step"], "analyst");
    let run_id = analyst["runs"][0]["runId"].as_str().unwrap();
    let path = format!(
        "/api/inbox/{}/solution/jobs/{}/runs/{}",
        it.id,
        job["jobId"].as_str().unwrap(),
        run_id
    );
    let (code, log) = d.send(d.spa("GET", &path, TOKEN)).await;
    assert_eq!(code, 200, "{log}");
    let kinds: Vec<&str> = log["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"thinking"), "{kinds:?}");
    let (code, jobs) = d
        .send(d.spa("GET", &format!("/api/inbox/{}/solution/jobs", it.id), TOKEN))
        .await;
    assert_eq!(code, 200);
    assert_eq!(jobs["jobs"][0]["jobId"], job["jobId"]);
}

// A CLI that fails says which step, why, and what it printed.
#[tokio::test]
async fn a_failed_job_explains_itself() {
    let d = daemon().await;
    let it = Item::new(&d, &[("system-analyst", ANALYST.into())], "exit").await;
    it.post(&d, "solution/start-design", serde_json::json!({}))
        .await;
    let v = it.settle(&d).await;
    let failure = &v["jobRecord"]["failure"];
    assert_eq!(failure["code"], "agent_failed", "{v}");
    assert_eq!(failure["step"], "analyst");
    assert_eq!(
        failure["summary"],
        "The system analyst failed: the CLI exited with status 3; stderr: stub failing on purpose."
    );
    assert_eq!(failure["detail"]["exitCode"], 3);
    assert_eq!(failure["detail"]["stderrTail"], "stub failing on purpose");
    // The old summary fields carry the explanation too.
    assert_eq!(v["job"]["errorCode"], "agent_failed");
    assert_eq!(v["job"]["error"], failure["summary"]);

    let errors: Vec<serde_json::Value> = it
        .transcript(&d)
        .await
        .into_iter()
        .filter(|e| e["kind"] == "error")
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["jobId"], v["jobRecord"]["jobId"]);
    let finished = d
        .store
        .read_events(&it.id)
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.kind {
            InboxEventKind::SolutionJobFinished {
                status,
                failure_code,
                ..
            } => Some((status, failure_code)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        finished,
        [("failed".to_string(), Some("agent_failed".to_string()))]
    );
}

// A daemon that died mid-review leaves nothing stuck: the job reads as
// interrupted and the operator's next review is accepted.
#[tokio::test]
async fn a_review_interrupted_by_a_restart_can_be_retried() {
    use crate::services::solution_jobs::SolutionJobStore;
    let d = daemon().await;
    let it = Item::new(
        &d,
        &[
            ("solutions-architect", architect(&["acme-billing"])),
            ("solution-reviewer", reviewer("agreed", &[])),
            ("solution-coordinator", COORD.into()),
        ],
        "reply",
    )
    .await;
    for phase in [
        SolutionPhase::Designing,
        SolutionPhase::Reviewing,
        SolutionPhase::Revising,
        SolutionPhase::Reviewing,
    ] {
        d.store
            .append_event(
                &it.id,
                common::adapters::inbox_store::EventAuthor::system_agent(),
                None,
                InboxEventKind::SolutionPhaseChanged { phase },
            )
            .unwrap();
    }
    // What the previous daemon left on disk: a reviewer step still running.
    let old = SolutionJobStore::new(d.store.dir());
    old.begin(&it.id, "next_round", "architect").unwrap();
    old.step(&it.id, "reviewer");

    assert_eq!(d.state.solution.recover_interrupted(), 1);
    let v = it.settle(&d).await;
    assert_eq!(v["state"]["phase"], "revising", "{v}");
    assert_eq!(v["job"]["errorCode"], "interrupted");
    assert_eq!(v["jobRecord"]["failure"]["step"], "reviewer");

    let (code, v) = it.post(&d, "solution/review", serde_json::json!({})).await;
    assert_eq!(code, 202, "{v}");
    let v = it.settle(&d).await;
    assert_eq!(v["jobRecord"]["status"], "succeeded", "{v}");
}

// --- Solution workspaces (track solution_workspaces_20261222) ---------------

async fn list(d: &Daemon, state: &str) -> serde_json::Value {
    let (code, v) = d
        .send(d.spa("GET", &format!("/api/inbox/solutions?state={state}"), TOKEN))
        .await;
    assert_eq!(code, 200, "{v}");
    v["solutions"].clone()
}

fn listed(v: &serde_json::Value, id: &str) -> Option<serde_json::Value> {
    v.as_array()?.iter().find(|s| s["id"] == id).cloned()
}

async fn workspace(d: &Daemon, id: &str) -> serde_json::Value {
    let (code, v) = d
        .send(d.spa("GET", &format!("/api/inbox/{id}/solution/workspace"), TOKEN))
        .await;
    assert_eq!(code, 200, "{v}");
    v
}

// TS-05, TS-07, TS-18, TS-36..TS-38, TS-40, TS-44, TS-48, TS-53, TS-57,
// TS-58, TS-65, TS-68: accepted solutions list, project into a workspace,
// close (freezing the record) and reopen with phase intact.
#[tokio::test]
async fn solution_workspace_lists_closes_freezes_and_reopens() {
    let d = daemon().await;
    let it = agreed_item(&d).await;

    // Not accepted yet: never listed, cannot be closed (TS-07, TS-37).
    assert!(listed(&list(&d, "active").await, &it.id).is_none());
    let (code, v) = it.post(&d, "solution/close", serde_json::json!({})).await;
    assert_eq!(
        (code, v["code"].as_str()),
        (409, Some("not_accepted")),
        "{v}"
    );

    assert_eq!(
        it.post(&d, "solution/approve-design", serde_json::json!({}))
            .await
            .0,
        200
    );
    // TS-05 + TS-57: listed with project names, never paths.
    let active = list(&d, "active").await;
    let row = listed(&active, &it.id).expect("accepted solution listed");
    assert_eq!(row["phase"], "approved");
    assert!(!active.to_string().contains("/code/"), "{active}");
    assert!(row["closedAt"].is_null());

    // Handovers become pending entries; a converted one on a project the
    // daemon has not loaded is unavailable, never missing (TS-18, TS-65).
    it.post(&d, "handover/draft", serde_json::json!({})).await;
    let v = it.settle(&d).await;
    let ws = workspace(&d, &it.id).await;
    let states: Vec<&str> = ws["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, vec!["pending", "pending"], "{ws}");
    let hash = handover(&v, "acme-billing")["instructionHash"].clone();
    let (code, a) = it
        .post(
            &d,
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": hash}),
        )
        .await;
    assert_eq!(code, 200, "{a}");
    let ws = workspace(&d, &it.id).await;
    let acme = ws["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["projectName"] == "acme-billing")
        .unwrap()
        .clone();
    assert_eq!(acme["state"], "unavailable", "{ws}");
    // The conversion ran as a persisted `convert` job (TS-70).
    let job = d.state.solution.jobs().latest(&it.id).unwrap();
    assert_eq!((job.action.as_str(), job.running()), ("convert", false));

    // UC-01c / TS-68: an accepted solution is closed, never dropped.
    let mut drop = d.spa("PATCH", &format!("/api/inbox/{}", it.id), TOKEN);
    drop.body = Some(serde_json::json!({"status": "Dropped"}));
    let (code, v) = d.send(drop).await;
    assert_eq!((code, v["code"].as_str()), (409, Some("use_close")), "{v}");

    // TS-40: the control token cannot check, close or reopen.
    for (method, path) in [
        ("GET", "solution/closure-check"),
        ("POST", "solution/close"),
        ("POST", "solution/reopen"),
    ] {
        let (code, v) = d
            .send(d.spa(method, &format!("/api/inbox/{}/{path}", it.id), TOKEN))
            .await;
        assert_eq!(code, 403, "{path}: {v}");
    }
    let (code, v) = d
        .send(d.spa(
            "GET",
            &format!("/api/inbox/{}/solution/closure-check", it.id),
            &it.op,
        ))
        .await;
    assert_eq!(code, 200, "{v}");
    let codes: Vec<&str> = v["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"pending_handover"), "{v}");
    assert!(codes.contains(&"unknown"), "unloaded project: {v}");

    // TS-36 + TS-38: close records once; a repeat succeeds without an event.
    let (code, v) = it
        .post(
            &d,
            "solution/close",
            serde_json::json!({"note": "Shipped v1"}),
        )
        .await;
    assert_eq!((code, v["recorded"].as_bool()), (200, Some(true)), "{v}");
    assert_eq!(v["closure"]["note"], "Shipped v1");
    let (code, v) = it.post(&d, "solution/close", serde_json::json!({})).await;
    assert_eq!((code, v["recorded"].as_bool()), (200, Some(false)), "{v}");
    let closed = d
        .state
        .inbox
        .store()
        .read_events(&it.id)
        .unwrap()
        .iter()
        .filter(|e| matches!(e.kind, InboxEventKind::SolutionClosed { .. }))
        .count();
    assert_eq!(closed, 1);

    // TS-53: it leaves the rail and is listed as archived.
    assert!(listed(&list(&d, "active").await, &it.id).is_none());
    let row = listed(&list(&d, "closed").await, &it.id).expect("archived");
    assert!(row["closedAt"].is_string());
    assert_eq!(workspace(&d, &it.id).await["closure"]["note"], "Shipped v1");

    // TS-44 + TS-48: the record is frozen against writes.
    let (code, v) = it
        .post(
            &d,
            "coordinator/turn",
            serde_json::json!({"message": "one more thing"}),
        )
        .await;
    assert_eq!(
        (code, v["code"].as_str()),
        (409, Some("solution_closed")),
        "{v}"
    );
    let (_, doc) = d
        .send(d.spa(
            "GET",
            &format!("/api/inbox/{}/solution/docs/solution-design.md", it.id),
            TOKEN,
        ))
        .await;
    let mut put = d.spa(
        "PUT",
        &format!("/api/inbox/{}/solution/docs/solution-design.md", it.id),
        &it.op,
    );
    put.body = Some(serde_json::json!({"content": "# late edit", "expectedHash": doc["hash"]}));
    let (code, v) = d.send(put).await;
    assert_eq!(
        (code, v["code"].as_str()),
        (409, Some("solution_closed")),
        "{v}"
    );

    // TS-58: reopen restores it to the rail, phase intact.
    let (code, v) = it.post(&d, "solution/reopen", serde_json::json!({})).await;
    assert_eq!((code, v["recorded"].as_bool()), (200, Some(true)), "{v}");
    let row = listed(&list(&d, "active").await, &it.id).expect("back on the rail");
    assert_ne!(row["phase"], "requirements");
    assert!(workspace(&d, &it.id).await["closure"].is_null());
}

// TS-42 + TS-43 + TS-67: close and handover approval share the item's job slot.
#[tokio::test]
async fn close_and_conversion_share_the_job_slot() {
    let d = daemon().await;
    let it = agreed_item(&d).await;
    it.post(&d, "solution/approve-design", serde_json::json!({}))
        .await;
    it.post(&d, "handover/draft", serde_json::json!({})).await;
    let v = it.settle(&d).await;

    // A running job (design, review, coordinator, drafting) blocks close.
    d.state
        .solution
        .jobs()
        .begin(&it.id, "coordinator", "coordinator")
        .unwrap();
    let (code, v2) = it.post(&d, "solution/close", serde_json::json!({})).await;
    assert_eq!((code, v2["code"].as_str()), (409, Some("busy")), "{v2}");
    // ...and handover approval too, appending nothing (behaviour change).
    let hash = handover(&v, "acme-billing")["instructionHash"].clone();
    let (code, v2) = it
        .post(
            &d,
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": hash}),
        )
        .await;
    assert_eq!((code, v2["code"].as_str()), (409, Some("busy")), "{v2}");
    let approvals = d
        .state
        .inbox
        .store()
        .read_events(&it.id)
        .unwrap()
        .iter()
        .filter(|e| matches!(e.kind, InboxEventKind::HandoverApproved { .. }))
        .count();
    assert_eq!(approvals, 0);
    d.state.solution.jobs().end(&it.id, None);

    // A close in progress blocks a conversion.
    let hold = d.state.solution.jobs().reserve(&it.id).unwrap();
    let (code, _) = it
        .post(
            &d,
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": hash}),
        )
        .await;
    assert_eq!(code, 409);
    drop(hold);

    // An approval that fails ends its conversion job: the slot is free.
    let (code, _) = it
        .post(
            &d,
            "handover/acme-billing/approve",
            serde_json::json!({"instructionHash": "stale"}),
        )
        .await;
    assert!(code >= 400);
    assert!(!d.state.solution.jobs().is_running(&it.id));
    // A running conversion holds close off just as the other jobs do.
    d.state
        .solution
        .jobs()
        .begin_with(&it.id, "convert", "convert", None)
        .unwrap();
    let (code, v2) = it.post(&d, "solution/close", serde_json::json!({})).await;
    assert_eq!((code, v2["code"].as_str()), (409, Some("busy")), "{v2}");
    d.state.solution.jobs().end(&it.id, None);
    assert_eq!(
        it.post(&d, "solution/close", serde_json::json!({})).await.0,
        200
    );
}
