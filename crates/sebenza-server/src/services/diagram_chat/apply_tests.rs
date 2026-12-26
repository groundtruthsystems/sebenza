//! Apply and Ignore: TS-02 to TS-04, TS-12, TS-14 to TS-19, TS-22 and TS-23.

use super::apply::{Applied, Point};
use super::chat_tests::{ACTIVITY, FLAGGED, Rig, about, answer, files, say};
use super::store::{Proposal, ProposalState};
use super::view::ProposalView;
use super::*;
use common::diagram_change::Action;
use common::domain::diagram_component::{Component, ComponentFields};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

const BPMN: &str = include_str!("../../../../common/tests/fixtures/bpmn/minimal.bpmn");
const CALLER: CredentialClass = CredentialClass::OperatorSession;

fn edit(find: &str, replace: &str) -> Value {
    json!({"find": find, "replace": replace})
}

fn change(diagram: &SharedDiagram, edits: Vec<Value>) -> Value {
    json!({"diagramId": diagram.id, "edits": edits})
}

fn new(diagram_type: &str, title: &str, body: &str) -> Value {
    json!({"new": {"type": diagram_type, "title": title, "body": body}})
}

fn proposing(proposals: Vec<Value>) -> Value {
    json!({"reply": "Here", "proposals": proposals})
}

/// [`BPMN`] without its layout, and the layout the page would send.
fn undrawn() -> (String, Value) {
    let start = BPMN.find("  <bpmndi:BPMNDiagram").unwrap();
    let body = format!("{}</bpmn:definitions>\n", &BPMN[..start]);
    let shape = |id: &str, x: i32, size: i32| json!({"elementId": id, "x": x, "y": 80, "width": size, "height": size});
    let edge = |id: &str, from: i32, to: i32| json!({"elementId": id, "points": [{"x": from, "y": 100}, {"x": to, "y": 100}]});
    let positions = json!({
        "shapes": [shape("Start_1", 0, 36), shape("Task_1", 100, 80), shape("End_1", 300, 36)],
        "edges": [edge("Flow_1", 36, 100), edge("Flow_2", 180, 300)],
    });
    (body, positions)
}

impl Rig {
    fn shown(&self, id: &str) -> ProposalView {
        let view = self.chat.view().unwrap();
        view.proposals.into_iter().find(|p| p.id == id).unwrap()
    }

    /// An Apply that ticks everything the page would ask to tick.
    fn ticked(&self, id: &str) -> ApplyRequest {
        let shown = self.shown(id);
        let ticks = shown.parts.iter().filter(|p| p.needs_approval);
        ApplyRequest {
            body_hash: shown.body_hash,
            approved: ticks.map(|p| p.part.id.clone()).collect(),
            ..ApplyRequest::default()
        }
    }

    fn apply(&self, id: &str, request: &ApplyRequest) -> Result<Applied, ApplyError> {
        self.chat.apply(id, request, CALLER)
    }

    /// The code of a refused Apply, which must have changed no diagram.
    fn refusal(&self, id: &str, request: &ApplyRequest) -> &'static str {
        let before = self.diagram_files();
        let code = self.apply(id, request).unwrap_err().code();
        assert_eq!(self.diagram_files(), before, "{code}");
        code
    }

    fn diagram_files(&self) -> BTreeMap<String, String> {
        let dir = self.machine.dir.join("diagrams");
        let mut all = match dir.exists() {
            true => files(&dir),
            false => BTreeMap::new(),
        };
        all.retain(|name, _| name.ends_with(".json"));
        all
    }

    fn body(&self, id: &str) -> String {
        self.chat.diagrams.get(id).unwrap().fields.body
    }

    fn state(&self, id: &str) -> ProposalState {
        self.read().proposal(id).unwrap().state
    }

    async fn propose(&self, message: Say, proposals: Vec<Value>) -> Vec<Proposal> {
        self.ask(message, proposing(proposals)).await;
        self.proposals()
    }

    /// One pending change to `diagram`, which the operator selected.
    async fn pending(&self, diagram: &SharedDiagram, find: &str, replace: &str) -> Proposal {
        let edits = vec![edit(find, replace)];
        let made = self.propose(about("Do it", diagram), vec![change(diagram, edits)]);
        let made = made.await.remove(0);
        assert_eq!(made.state, ProposalState::Pending, "{:?}", made.reason);
        made
    }

    fn stop_at(&self, point: Option<Point>) {
        *self.chat.stop_at.lock().unwrap() = point;
    }
}

fn update(rig: &Rig, component: &Component, value: &str) {
    let fields = ComponentFields {
        properties: BTreeMap::from([("os".into(), value.into())]),
        ..component.fields.clone()
    };
    let library = &rig.chat.library;
    let saved = library.update(&component.id, &component.revision(), fields, true);
    saved.unwrap();
}

#[tokio::test]
async fn ts02_an_edit_in_a_single_long_line_changes_only_its_bytes() {
    let rig = Rig::new();
    let one_line: String = BPMN.lines().map(str::trim).collect::<Vec<_>>().join(" ");
    let filler = "word ".repeat((120 * 1024 - one_line.len()) / 5);
    let long = one_line.replace(
        "<bpmn:process ",
        &format!("<!-- {filler}--> <bpmn:process "),
    );
    let d = rig.typed("diagram", "Long", &long);
    rig.ask(about("Look", &d), answer("ok")).await;
    let prompt = rig.last_prompt();
    let marker = prompt.split("not part of the file: ").nth(1).unwrap();
    assert!(!long.contains(marker.lines().next().unwrap()));

    // The helper copies what it reads, so its text holds this turn's marker.
    let at = long.find("name=\"Review request\"").unwrap();
    let find = &long[at - 1600..at + 21];
    let replace = find.replace("Review request", "Assess request");
    let p = rig.pending(&d, find, &replace).await;
    rig.apply(&p.id, &rig.ticked(&p.id)).unwrap();
    let expected = long.replace("Review request", "Assess request");
    assert_eq!(rig.body(&d.id), expected);
}

#[tokio::test]
async fn ts03_a_change_to_the_selection_lists_its_exact_parts() {
    let rig = Rig::new();
    let activity = rig.diagram("Intake", ACTIVITY);
    let bpmn = rig.typed("diagram", "Process", BPMN);
    let before = rig.diagram_files();
    let cases = [
        (&activity, "Assess", "Review", "element:a1"),
        (&bpmn, "Review request", "Assess request", "element:Task_1"),
    ];
    for (d, find, replace, part) in cases {
        let p = rig.pending(d, find, replace).await;
        assert_eq!(
            (p.diagram_id.as_ref(), p.is_unrequested),
            (Some(&d.id), false)
        );
        let shown = rig.shown(&p.id);
        let parts: Vec<_> = shown
            .parts
            .iter()
            .map(|p| (p.part.id.as_str(), p.part.action))
            .collect();
        assert_eq!(parts, [(part, Action::Changed)]);
        assert_eq!(shown.body, Some(d.fields.body.replace(find, replace)));
    }
    assert_eq!(rig.diagram_files(), before);
}

#[tokio::test]
async fn ts04_proposals_are_decided_apart() {
    let rig = Rig::new();
    let one = rig.diagram("One", ACTIVITY);
    let two = rig.diagram("Two", ACTIVITY);
    let process = rig.typed("diagram", "Process", BPMN);
    let message = Say {
        target_ids: vec![one.id.clone(), two.id.clone(), process.id.clone()],
        ..say("Change all")
    };
    let made = rig.propose(
        message,
        vec![
            change(&one, vec![edit("Assess", "Review")]),
            change(&two, vec![edit("Assess", "Review")]),
            change(
                &process,
                vec![edit("targetRef=\"End_1\"", "targetRef=\"Nowhere\"")],
            ),
        ],
    );
    let made = made.await;
    let bad = &made[2];
    assert_eq!(bad.state, ProposalState::Refused);
    assert!(
        bad.reason
            .as_ref()
            .unwrap()
            .starts_with("It cannot be used")
    );

    let applied = rig.apply(&made[0].id, &rig.ticked(&made[0].id)).unwrap();
    assert_eq!(applied.diagram_id, one.id);
    rig.chat.ignore(&made[1].id, CALLER).unwrap();
    assert_eq!(
        rig.refusal(&bad.id, &ApplyRequest::default()),
        "not_pending"
    );
    assert_eq!(
        rig.refusal(
            &made[1].id,
            &ApplyRequest {
                body_hash: made[1].body_hash.clone(),
                ..ApplyRequest::default()
            }
        ),
        "not_pending"
    );
    assert_eq!(
        rig.chat.ignore(&made[0].id, CALLER).unwrap_err().code(),
        "not_pending"
    );
    assert_eq!(
        rig.chat.ignore("none", CALLER).unwrap_err().code(),
        "not_found"
    );
    assert_eq!(rig.body(&one.id), ACTIVITY.replace("Assess", "Review"));
    assert_eq!(rig.body(&two.id), ACTIVITY);
    assert_eq!(rig.body(&process.id), BPMN);
}

#[tokio::test]
async fn ts12_a_new_diagram_is_saved_once_under_its_own_id() {
    let rig = Rig::new();
    let (bare, positions) = undrawn();
    let message = say("Make them");
    let made = rig.propose(
        message,
        vec![
            new("uml", " Triage ", ACTIVITY),
            new("bpmn", "Review", &bare),
        ],
    );
    let made = made.await;
    assert!(
        made.iter()
            .all(|p| p.is_new && p.state == ProposalState::Pending)
    );

    let request = rig.ticked(&made[0].id);
    let first = rig.apply(&made[0].id, &request).unwrap();
    assert_eq!(rig.apply(&made[0].id, &request).unwrap(), first);
    let saved = rig.chat.diagrams.get(&first.diagram_id).unwrap();
    assert_eq!(
        (saved.fields.title.as_str(), saved.revision()),
        ("Triage", first.revision)
    );

    let mut request = rig.ticked(&made[1].id);
    assert_eq!(rig.refusal(&made[1].id, &request), "needs_layout");
    let mut partial = positions.clone();
    partial["shapes"].as_array_mut().unwrap().pop();
    request.positions = Some(serde_json::from_value(partial).unwrap());
    assert_eq!(rig.refusal(&made[1].id, &request), "invalid");
    request.positions = Some(serde_json::from_value(positions).unwrap());
    let second = rig.apply(&made[1].id, &request).unwrap();
    assert_eq!(rig.apply(&made[1].id, &request).unwrap(), second);
    let saved = rig.chat.diagrams.get(&second.diagram_id).unwrap();
    assert_eq!(saved.fields.diagram_type, "diagram");
    assert!(saved.fields.body.contains("BPMNShape"));
    assert_eq!(rig.diagram_files().len(), 2);
}

#[tokio::test]
async fn ts12_positions_are_only_taken_for_a_diagram_without_layout() {
    let rig = Rig::new();
    let d = rig.typed("diagram", "Process", BPMN);
    let p = rig.pending(&d, "Review request", "Assess request").await;
    let request = ApplyRequest {
        positions: Some(serde_json::from_value(undrawn().1).unwrap()),
        ..rig.ticked(&p.id)
    };
    assert_eq!(rig.refusal(&p.id, &request), "invalid");
}

#[tokio::test]
async fn ts14_every_changed_or_removed_part_must_be_ticked() {
    let rig = Rig::new();
    let fields = common::domain::shared_diagram::DiagramFields {
        diagram_type: "uml".into(),
        title: "Intake".into(),
        description: "How claims come in".into(),
        tags: vec!["claims".into()],
        body: ACTIVITY.into(),
    };
    let d = rig.chat.diagrams.create(fields, true).unwrap().diagram;
    let rewrite = ACTIVITY
        .replace("Assess", "Review")
        .replace("  a1 --> a2\n", "  a3(\"«action» Close\")\n  a2 --> a3\n");
    let p = rig.pending(&d, ACTIVITY, &rewrite).await;
    let shown = rig.shown(&p.id);
    let of = |needed: bool| -> Vec<&str> {
        let parts = shown.parts.iter().filter(|p| p.needs_approval == needed);
        parts.map(|p| p.part.id.as_str()).collect()
    };
    assert_eq!(of(true).len(), 2, "{:?}", shown.parts);
    assert_eq!(
        of(false).len(),
        2,
        "additions are listed: {:?}",
        shown.parts
    );

    let all = rig.ticked(&p.id);
    for id in of(true) {
        let mut request = all.clone();
        request.approved.remove(id);
        match rig.apply(&p.id, &request).unwrap_err() {
            ApplyError::ApprovalRequired(missing) => assert_eq!(missing, [id]),
            other => panic!("{other}"),
        }
    }
    assert_eq!(rig.body(&d.id), ACTIVITY);
    rig.apply(&p.id, &all).unwrap();
    let saved = rig.chat.diagrams.get(&d.id).unwrap().fields;
    assert_eq!(saved.body, rewrite);
    assert_eq!(DiagramFieldsLess(&saved), DiagramFieldsLess(&d.fields));
    let line = &rig.audit.of("diagram_chat.apply")[0];
    assert_eq!(
        (line.approvals, line.caller.as_str()),
        (2, "operator_session")
    );
}

/// A diagram's fields but for its body.
#[derive(Debug)]
struct DiagramFieldsLess<'a>(&'a common::domain::shared_diagram::DiagramFields);

impl PartialEq for DiagramFieldsLess<'_> {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0, other.0);
        (&a.title, &a.description, &a.tags) == (&b.title, &b.description, &b.tags)
    }
}

#[tokio::test]
async fn ts14_allowed_changes_cover_one_diagram_and_no_removal() {
    let rig = Rig::new();
    let one = rig.diagram("One", ACTIVITY);
    let two = rig.diagram("Two", ACTIVITY);
    let message = Say {
        target_ids: vec![two.id.clone()],
        allow_changes: Some(one.id.clone()),
        ..about("Change both", &one)
    };
    let edits = || vec![edit("Assess", "Review"), edit("  a1 --> a2\n", "")];
    let made = rig
        .propose(message, vec![change(&one, edits()), change(&two, edits())])
        .await;
    let needed = |p: &Proposal| -> Vec<Action> {
        let shown = rig.shown(&p.id);
        let parts = shown.parts.into_iter().filter(|p| p.needs_approval);
        parts.map(|p| p.part.action).collect()
    };
    assert_eq!(needed(&made[0]), [Action::Removed]);
    assert_eq!(needed(&made[1]).len(), 2);
    // It was for that message only.
    let later = rig.pending(&one, "Assess", "Review").await;
    assert_eq!(needed(&later), [Action::Changed]);
}

#[tokio::test]
async fn ts15_other_diagrams_and_components_need_their_own_approval() {
    let rig = Rig::new();
    let picked = rig.diagram("Picked", ACTIVITY);
    let other = rig.diagram("Other", "flowchart TB\n  %% sebenza:kind activity\n");
    let part = rig.component("action", "Page the nurse");
    let grown = "flowchart TB\n  %% sebenza:kind activity\n  a9(\"«action» x\")\n";
    let proposal = json!({
        "diagramId": other.id,
        "edits": [edit("  %% sebenza:kind activity\n", &grown[13..])],
        "components": [{"elementId": "a9", "componentId": part.id}],
    });
    let p = rig
        .propose(about("Do it", &picked), vec![proposal.clone()])
        .await
        .remove(0);
    assert!(p.is_unrequested, "{:?}", p.reason);
    let shown = rig.shown(&p.id);
    let ticks: Vec<_> = shown.parts.iter().filter(|p| p.needs_approval).collect();
    assert_eq!(ticks.len(), 1, "{:?}", shown.parts);
    assert!(
        ticks[0].part.name.contains("Page the nurse"),
        "{}",
        ticks[0].part.name
    );

    let mut request = ApplyRequest {
        body_hash: p.body_hash.clone(),
        confirm_unrequested: true,
        ..ApplyRequest::default()
    };
    assert_eq!(rig.refusal(&p.id, &request), "approval_required");
    request = ApplyRequest {
        confirm_unrequested: false,
        ..rig.ticked(&p.id)
    };
    assert_eq!(rig.refusal(&p.id, &request), "unrequested_target");
    request.confirm_unrequested = true;
    rig.apply(&p.id, &request).unwrap();
    assert!(rig.audit.of("diagram_chat.apply")[0].confirmed_unrequested);

    // Picked and attached, it needs neither.
    let blank = rig.edit(&other, "flowchart TB\n  %% sebenza:kind activity\n");
    let message = Say {
        component_ids: vec![part.id.clone()],
        ..about("Do it", &blank)
    };
    let p = rig.propose(message, vec![proposal]).await.remove(0);
    assert!(!p.is_unrequested && rig.ticked(&p.id).approved.is_empty());
}

/// Ids in it differ on every run, so they are replaced to compare it with the
/// file the page's test reads.
#[tokio::test]
async fn ts22_an_attached_component_is_saved_with_the_daemons_values_and_link() {
    let rig = Rig::new();
    let start = ACTIVITY.replace("  a1 --> a2", "  a3(\"«action» Bill\")\n  a1 --> a2")
        + "  %% sebenza:element a3 {\"component\":{\"id\":\"01ARZ3NDEKTSV4RRFFQ69G5FAV\",\"valuesRevision\":\"0123456789abcdef0123456789abcdef01234567\"}}\n";
    let d = rig.diagram("Intake", &start);
    let part = rig.component("action", "Page \"the\" nurse");
    update(&rig, &part, "linux «1»");
    let part = rig.chat.library.get(&part.id).unwrap();
    let message = Say {
        component_ids: vec![part.id.clone()],
        ..about("Use it", &d)
    };
    let proposal = json!({
        "diagramId": d.id,
        "edits": [],
        "components": [{"elementId": "a2", "componentId": part.id}],
    });
    let p = rig.propose(message, vec![proposal]).await.remove(0);
    assert_eq!(p.state, ProposalState::Pending, "{:?}", p.reason);
    rig.apply(&p.id, &rig.ticked(&p.id)).unwrap();
    let saved = rig.body(&d.id);
    assert!(saved.contains(&part.values_revision()));
    let fixed = saved
        .replace(&part.id, "01JFAKE0000000000000000C01")
        .replace(&part.values_revision(), &"a".repeat(40));
    let expected =
        include_str!("../../../../common/tests/fixtures/mermaid/accept/placed-component.mmd");
    assert_eq!(fixed, expected);
}

#[tokio::test]
async fn ts16_a_diagram_saved_in_between_is_not_overwritten() {
    let rig = Rig::new();
    let d = rig.diagram("Intake", ACTIVITY);
    let p = rig.pending(&d, "Assess", "Review").await;
    let request = rig.ticked(&p.id);
    let mine = ACTIVITY.replace("Treat", "Refer");
    rig.edit(&d, &mine);
    let shown = rig.shown(&p.id);
    assert_eq!(shown.state, ProposalState::Stale);
    assert!(shown.parts.is_empty() && shown.body.is_none() && shown.reason.is_some());
    assert_eq!(
        rig.state(&p.id),
        ProposalState::Pending,
        "showing writes nothing"
    );
    assert_eq!(rig.refusal(&p.id, &request), "stale_revision");
    assert_eq!(rig.state(&p.id), ProposalState::Stale);
    assert_eq!(rig.body(&d.id), mine);
    // Stale is final, even when the old text is back.
    rig.edit(&d, ACTIVITY);
    assert_eq!(rig.refusal(&p.id, &request), "not_pending");
}

#[tokio::test]
async fn ts17_sensitive_text_is_saved_only_once_confirmed() {
    let rig = Rig::new();
    let d = rig.diagram("Intake", ACTIVITY);
    let p = rig.pending(&d, "Assess", FLAGGED).await;
    assert!(!rig.shown(&p.id).sensitive.is_empty());
    let mut request = rig.ticked(&p.id);
    assert_eq!(rig.refusal(&p.id, &request), "sensitive_content");
    assert_eq!(rig.state(&p.id), ProposalState::Pending);
    request.confirm_sensitive = true;
    rig.apply(&p.id, &request).unwrap();
    assert_eq!(rig.body(&d.id), ACTIVITY.replace("Assess", FLAGGED));
    let line = &rig.audit.of("diagram_chat.apply")[0];
    assert!(!line.confirmed.is_empty() && !line.confirmed.contains("1234567"));
    rig.ask(say("Next"), answer("x")).await;
    assert_eq!(rig.read().withheld.len(), 1);
}

#[tokio::test]
async fn ts18_each_refusal_has_its_code() {
    let rig = Rig::new();
    let d = rig.diagram("Intake", ACTIVITY);
    let p = rig.pending(&d, "Assess", "Review").await;
    let good = rig.ticked(&p.id);
    let wrong = ApplyRequest {
        body_hash: "0".repeat(64),
        ..good.clone()
    };
    assert_eq!(rig.refusal(&p.id, &wrong), "hash_mismatch");
    assert_eq!(rig.refusal("none", &good), "not_found");
    // A stored body that was tampered with is not what was shown.
    let stored = files(&rig.machine.dir.join("diagram-chat"));
    let name = stored.keys().find(|k| k.contains(&p.id)).unwrap();
    let path = rig.machine.dir.join("diagram-chat").join(name);
    let kept = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, kept.replace("Review", "Remove")).unwrap();
    let code = rig.refusal(&p.id, &good);
    assert!(
        ["hash_mismatch", "damaged_conversation"].contains(&code),
        "{code}"
    );
    std::fs::write(&path, kept).unwrap();
    rig.apply(&p.id, &good).unwrap();
}

#[tokio::test]
async fn ts18_a_changed_or_deleted_component_is_not_applied() {
    let rig = Rig::new();
    let d = rig.diagram("Intake", ACTIVITY);
    for delete in [false, true] {
        let part = rig.component("action", if delete { "Two" } else { "One" });
        let proposal = json!({
            "diagramId": d.id, "edits": [],
            "components": [{"elementId": "a1", "componentId": part.id}],
        });
        let p = rig
            .propose(about("Do it", &d), vec![proposal])
            .await
            .remove(0);
        let request = rig.ticked(&p.id);
        match delete {
            true => rig.chat.library.delete(&part.id, &part.revision()).unwrap(),
            false => update(&rig, &part, "Windows"),
        }
        assert_eq!(p.reason, None);
        assert_eq!(rig.refusal(&p.id, &request), "component_changed");
        assert_eq!(rig.state(&p.id), ProposalState::Pending);
    }
}

#[tokio::test]
async fn ts18_a_full_space_leaves_the_proposal_pending() {
    let rig = Rig::new();
    let p = rig
        .propose(say("Make it"), vec![new("uml", "New", ACTIVITY)])
        .await
        .remove(0);
    let dir = rig.machine.dir.join("diagrams");
    std::fs::create_dir_all(&dir).unwrap();
    for _ in 0..common::adapters::diagram_space_store::MAX_DIAGRAMS {
        std::fs::write(dir.join(format!("{}.json", random_ulid())), "").unwrap();
    }
    assert_eq!(rig.refusal(&p.id, &rig.ticked(&p.id)), "space_full");
    assert_eq!(rig.state(&p.id), ProposalState::Pending);
}

/// Run both at once, and return what the first gave.
fn race<T: Send>(first: impl FnOnce() -> T + Send, second: impl FnOnce() + Send) -> T {
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        let first = s.spawn(|| {
            barrier.wait();
            first()
        });
        barrier.wait();
        second();
        first.join().unwrap()
    })
}

#[tokio::test]
async fn ts18_races_save_at_most_once_and_lose_nothing() {
    let rig = Rig::new();
    let ours = ACTIVITY.replace("Assess", "Review");
    let theirs = ACTIVITY.replace("Treat", "Refer");
    for round in 0..4 {
        let d = rig.diagram(&format!("Race {round}"), ACTIVITY);
        let applied = |r: &Result<Applied, ApplyError>, codes: &[&str]| match r {
            Ok(_) => assert_eq!(rig.state_or_none(), Some(ProposalState::Applied)),
            Err(e) => assert!(codes.contains(&e.code()), "{e}"),
        };

        let p = rig.pending(&d, "Assess", "Review").await;
        let request = rig.ticked(&p.id);
        let other = std::sync::Mutex::new(None);
        let first = race(
            || rig.apply(&p.id, &request).unwrap(),
            || *other.lock().unwrap() = Some(rig.apply(&p.id, &request).unwrap()),
        );
        assert_eq!(other.into_inner().unwrap(), Some(first), "a double Apply");

        let d = rig.edit(&d, ACTIVITY);
        let p = rig.pending(&d, "Assess", "Review").await;
        let request = rig.ticked(&p.id);
        let result = race(
            || rig.apply(&p.id, &request),
            || drop(rig.chat.ignore(&p.id, CALLER)),
        );
        applied(&result, &["not_pending"]);
        assert_eq!(rig.body(&d.id) == ours, result.is_ok(), "Ignore");

        let d = rig.edit(&d, &format!("{ACTIVITY}\n"));
        let d = rig.edit(&d, ACTIVITY);
        let p = rig.pending(&d, "Assess", "Review").await;
        let request = rig.ticked(&p.id);
        let fields = common::domain::shared_diagram::DiagramFields {
            body: theirs.clone(),
            ..d.fields.clone()
        };
        let saved = std::sync::atomic::AtomicBool::new(false);
        let save = || {
            let result = rig.chat.diagrams.update(&d.id, &d.revision(), fields, true);
            saved.store(result.is_ok(), Ordering::SeqCst);
        };
        let result = race(|| rig.apply(&p.id, &request), save);
        applied(&result, &["stale_revision"]);
        assert_ne!(
            saved.load(Ordering::SeqCst),
            result.is_ok(),
            "exactly one saved"
        );
        let kept = if result.is_ok() { &ours } else { &theirs };
        assert_eq!(&rig.body(&d.id), kept, "a manual save");

        let d = rig.edit(&d, &format!("{ACTIVITY}\n"));
        let d = rig.edit(&d, ACTIVITY);
        let p = rig.pending(&d, "Assess", "Review").await;
        let request = rig.ticked(&p.id);
        let result = race(
            || rig.apply(&p.id, &request),
            || rig.chat.clear(CALLER).unwrap(),
        );
        assert!(
            result
                .as_ref()
                .map_or_else(|e| e.code() == "not_found", |_| true)
        );
        assert_eq!(rig.body(&d.id) == ours, result.is_ok(), "Clear");

        let part = rig.component("action", &format!("Part {round}"));
        let d = rig.edit(&d, &format!("{ACTIVITY}\n"));
        let proposal = json!({
            "diagramId": d.id, "edits": [],
            "components": [{"elementId": "a1", "componentId": part.id}],
        });
        let p = rig
            .propose(about("Do it", &d), vec![proposal])
            .await
            .remove(0);
        let request = rig.ticked(&p.id);
        let result = race(
            || rig.apply(&p.id, &request),
            || update(&rig, &part, "Windows"),
        );
        applied(&result, &["component_changed"]);
        assert_eq!(
            rig.body(&d.id).contains(&part.id),
            result.is_ok(),
            "a library write"
        );
    }
}

impl Rig {
    /// The state of the last proposal, unless the conversation was cleared.
    fn state_or_none(&self) -> Option<ProposalState> {
        self.read().proposals.last().map(|p| p.state)
    }
}

/// What is there before a stop, and what an operator does before the restart.
struct Stopped {
    rig: Rig,
    proposal: Proposal,
    request: ApplyRequest,
}

const KINDS: [&str; 4] = ["changed", "windows lines", "new", "layout added"];

async fn stopped(kind: &str, point: Point) -> Stopped {
    let mut rig = Rig::new();
    let (bare, positions) = undrawn();
    let proposal = match kind {
        "changed" => {
            let d = rig.diagram("Intake", ACTIVITY);
            rig.pending(&d, "Assess", "Review").await
        }
        "windows lines" => {
            let d = rig.typed("diagram", "Process", &BPMN.replace('\n', "\r\n"));
            rig.pending(&d, "Review request", "Assess request").await
        }
        "new" => rig
            .propose(say("Make it"), vec![new("uml", "New", ACTIVITY)])
            .await
            .remove(0),
        _ => rig
            .propose(say("Make it"), vec![new("bpmn", "New", &bare)])
            .await
            .remove(0),
    };
    let mut request = rig.ticked(&proposal.id);
    request.positions =
        (kind == "layout added").then(|| serde_json::from_value(positions).unwrap());
    rig.stop_at(Some(point));
    assert!(rig.apply(&proposal.id, &request).is_err());
    rig.restart();
    Stopped {
        rig,
        proposal,
        request,
    }
}

#[tokio::test]
async fn ts19_a_stopped_apply_is_settled_without_a_second_save() {
    for kind in KINDS {
        for point in [Point::Applying, Point::Saved, Point::Applied] {
            let Stopped {
                rig,
                proposal: p,
                request,
            } = stopped(kind, point).await;
            let left = rig.diagram_files();
            rig.chat.settle().unwrap();
            assert_eq!(rig.diagram_files(), left, "settling saves nothing");
            let expected = match point {
                Point::Applying => ProposalState::Pending,
                _ => ProposalState::Applied,
            };
            assert_eq!(rig.state(&p.id), expected, "{kind} {point:?}");
            let again = rig.apply(&p.id, &request).unwrap();
            if point != Point::Applying {
                assert_eq!(rig.diagram_files(), left, "{kind} {point:?}");
            }
            let saved = rig.chat.diagrams.get(&again.diagram_id).unwrap();
            assert_eq!(saved.revision(), again.revision);
            assert_eq!(rig.diagram_files().len(), 1);
            let lines = rig.audit.of("diagram_chat.apply");
            assert_eq!(lines.len(), 1, "{kind} {point:?}");
            assert_eq!(lines[0].revision, again.revision);
        }
    }
}

#[tokio::test]
async fn ts19_a_settled_apply_still_names_what_was_confirmed() {
    for point in [Point::Saved, Point::Applied] {
        let mut rig = Rig::new();
        let d = rig.diagram("Intake", ACTIVITY);
        let p = rig.pending(&d, "Assess", FLAGGED).await;
        let mut request = rig.ticked(&p.id);
        request.confirm_sensitive = true;
        rig.stop_at(Some(point));
        assert!(rig.apply(&p.id, &request).is_err());
        rig.restart();
        let left = rig.diagram_files();
        rig.chat.settle().unwrap();
        assert_eq!(rig.diagram_files(), left, "{point:?}");
        assert_eq!(rig.state(&p.id), ProposalState::Applied);
        let lines = rig.audit.of("diagram_chat.apply");
        assert_eq!(lines.len(), 1, "{point:?}");
        let confirmed = &lines[0].confirmed;
        assert!(!confirmed.is_empty(), "{point:?}");
        assert!(!confirmed.contains("1234567"));
    }
}

#[tokio::test]
async fn ts19_what_the_operator_did_after_a_stop_is_kept() {
    for kind in KINDS {
        for point in [Point::Applying, Point::Saved] {
            let Stopped {
                rig,
                proposal: p,
                request,
            } = stopped(kind, point).await;
            let id = p.diagram_id.clone().unwrap();
            let is_bpmn = p.diagram_type == "diagram";
            let mine = match is_bpmn {
                true => BPMN.replace("Request received", "Mine"),
                false => ACTIVITY.replace("Treat", "Mine"),
            };
            match rig.chat.diagrams.get(&id) {
                Ok(d) => drop(rig.edit(&d, &mine)),
                Err(_) => {
                    let fields = common::domain::shared_diagram::DiagramFields {
                        diagram_type: p.diagram_type.clone(),
                        title: "Mine".into(),
                        body: mine.clone(),
                        ..Default::default()
                    };
                    rig.chat.diagrams.create_with_id(&id, fields, true).unwrap();
                }
            }
            let left = rig.diagram_files();
            rig.chat.settle().unwrap();
            assert_eq!(rig.state(&p.id), ProposalState::Stale, "{kind} {point:?}");
            assert_eq!(rig.refusal(&p.id, &request), "not_pending");
            assert_eq!(rig.diagram_files(), left);
            assert_eq!(rig.body(&id), mine);
        }
    }
}

#[tokio::test]
async fn ts23_the_helper_cannot_link_components_itself() {
    let rig = Rig::new();
    let d = rig.diagram("Intake", ACTIVITY);
    let node = rig.component("node", "Server");
    let hidden = rig.component("action", FLAGGED);
    let using = |id: &str| {
        json!({
            "diagramId": d.id, "edits": [],
            "components": [{"elementId": "a1", "componentId": id}],
        })
    };
    let link = format!(
        "  a1 --> a2\n  %% sebenza:element a1 {{\"component\":{{\"id\":\"{}\",\"valuesRevision\":\"{}\"}}}}\n",
        node.id,
        node.values_revision()
    );
    let cases = [
        change(&d, vec![edit("  a1 --> a2\n", &link)]),
        using(&random_ulid()),
        using(&hidden.id),
        json!({"new": {"type": "uml", "title": "D", "body": "sequenceDiagram\n  A->>B: x"},
            "components": [{"elementId": "A", "componentId": node.id}]}),
    ];
    let mut reasons = HashSet::new();
    for case in cases {
        let p = rig.propose(about("Use it", &d), vec![case]).await.remove(0);
        assert_eq!(p.state, ProposalState::Refused);
        reasons.insert(p.reason.unwrap());
    }
    assert!(reasons.iter().all(|r| !r.contains(FLAGGED)));
    assert!(reasons.len() >= 3, "{reasons:?}");
    rig.ask(
        about("Use the printer", &d),
        answer("No component is like that."),
    )
    .await;
    assert!(rig.proposals().is_empty());
    assert_eq!(rig.body(&d.id), ACTIVITY);
}
