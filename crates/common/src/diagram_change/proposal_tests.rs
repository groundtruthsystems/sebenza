//! TS-05 (whole proposals), TS-11 (layout on a change) and component writing.

use super::*;
use crate::bpmn::Positions;
use crate::domain::diagram_component::{Component, ComponentFields};
use std::collections::{BTreeMap, HashMap};

const POOLED: &str = include_str!("../../tests/fixtures/bpmn/fr02_complete.bpmn");
const ACTIVITY: &str = "flowchart TB\n  %% sebenza:kind activity\n  a1(\"«action» Assess\")\n  a2(\"«action» Treat\")\n  a1 --> a2\n  %% sebenza:element a2 {\"properties\":[\"who: nurse\"]}\n";
const ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

fn component(uml_type: &str, name: &str) -> Component {
    Component {
        id: ID.into(),
        fields: ComponentFields {
            uml_type: uml_type.into(),
            name: name.into(),
            stereotype: "shared".into(),
            properties: BTreeMap::from([("who".into(), "100% «team»".into())]),
            ..ComponentFields::default()
        },
        created_at: String::new(),
        updated_at: String::new(),
        duplicate_name: false,
    }
}

fn library(uml_type: &str) -> HashMap<String, Component> {
    HashMap::from([(ID.to_string(), component(uml_type, "Triage \"now\""))])
}

fn wanted(element_id: &str) -> ComponentUse {
    ComponentUse {
        element_id: element_id.into(),
        component_id: ID.into(),
    }
}

fn edits(changes: &[(&str, &str)]) -> Vec<Edit> {
    let edit = |(find, replace): &(&str, &str)| Edit {
        find: find.to_string(),
        replace: replace.to_string(),
    };
    changes.iter().map(edit).collect()
}

fn change(diagram_type: &str, before: &str, changes: &[(&str, &str)]) -> Result<Checked, String> {
    check_change(
        diagram_type,
        before,
        &edits(changes),
        "<~1~>",
        &[],
        &HashMap::new(),
    )
}

fn check_whole(before: &str, after: &str) -> Result<Checked, String> {
    check_body("diagram", Some(before), after, Vec::new())
}

#[track_caller]
fn refused(result: Result<Checked, String>, reason: &str) {
    let found = result.map(|c| c.body).unwrap_err();
    assert!(found.contains(reason), "{found:?} should say {reason:?}");
}

#[test]
fn ts05_a_bad_change_is_refused_with_its_reason() {
    refused(change("diagram", POOLED, &[("</bpmn:process>", "")]), "XML");
    refused(
        change("diagram", POOLED, &[("targetRef=\"Task_A\"", "")]),
        "targetRef",
    );
    refused(
        change("uml", ACTIVITY, &[("kind activity", "kind deployment")]),
        "what kind",
    );
    refused(
        change("uml", ACTIVITY, &[("flowchart TB", "sequenceDiagram")]),
        "what kind",
    );
    refused(
        change("uml", ACTIVITY, &[("a1 --> a2", "a1 ==> a2")]),
        "cannot be opened",
    );
    refused(
        change("uml", ACTIVITY, &[("a1 --> a2", "%% hidden\n  a1 --> a2")]),
        "cannot be opened",
    );
    refused(
        change("uml", ACTIVITY, &[("a1 --> a2", "a1 --> a2\u{7}")]),
        "control character",
    );
    refused(
        change("uml", ACTIVITY, &[("missing", "x")]),
        "not in the diagram",
    );
    refused(
        change(
            "uml",
            "flowchart TB\n  a --> b",
            &[("  a", "  %% sebenza:kind usecase\n  a")],
        ),
        "what kind",
    );
}

#[test]
fn ts05_a_bad_new_diagram_is_refused_with_its_reason() {
    let new =
        |diagram_type: &str, body: &str| check_new(diagram_type, "New", body, &[], &HashMap::new());
    refused(new("uml", "gantt\n  title x"), "not a kind");
    refused(
        new(
            "uml",
            "sequenceDiagram\n  %% sebenza:kind activity\n  A->>B: hi",
        ),
        "marked as",
    );
    refused(
        new(
            "uml",
            "flowchart TB\n  %% sebenza:kind usecase\n  %% sebenza:kind activity\n  a --> b",
        ),
        "marked as",
    );
    refused(new("spreadsheet", "a"), "type must be uml or diagram");
    refused(new("uml", " "), "body is required");
    refused(
        check_new("uml", " ", ACTIVITY, &[], &HashMap::new()),
        "title is required",
    );
    let fine = new("uml", "sequenceDiagram\r\n  A->>B: hi").unwrap();
    assert_eq!(fine.body, "sequenceDiagram\n  A->>B: hi");
    assert!(fine.parts.is_empty() && !fine.needs_layout);
}

#[test]
fn an_element_cannot_be_inside_itself() {
    let body = "flowchart TB\n  %% sebenza:kind deployment\n  subgraph a [\"«node» A\"]\n    subgraph b [\"«node» B\"]\n    end\n  end\n  subgraph b [\"«node» B\"]\n    a\n  end";
    let found = check_new("uml", "New", body, &[], &HashMap::new());
    assert!(found.is_err(), "{found:?}");
}

#[test]
fn sensitive_text_is_reported_not_refused() {
    let checked = change("uml", ACTIVITY, &[("Assess", "AKIAABCDEFGHIJKLMNOP")]).unwrap();
    assert!(!checked.findings.is_empty());
}

#[test]
fn ts11_a_change_answers_only_for_the_layout_problems_it_adds() {
    let away = |body: &str, task: &str| {
        let shape = body.find(&format!("id=\"{task}_di\"")).unwrap();
        let x = shape + body[shape..].find(" x=\"").unwrap();
        format!("{} x=\"9{}", &body[..x], &body[x + 4..])
    };
    refused(check_whole(POOLED, &away(POOLED, "Task_A")), "Task_A");
    // Already outside its lane before the change.
    let old = away(POOLED, "Task_A");
    let fine = change("diagram", &old, &[("Assess cost", "Check cost")]);
    assert!(fine.is_ok(), "{fine:?}");
    refused(check_whole(&old, &away(&old, "Task_B")), "Task_B");
    refused(
        check_new("diagram", "New", &old, &[], &HashMap::new()),
        "Task_A",
    );
    let start = POOLED.find("  <bpmndi:BPMNDiagram").unwrap();
    let layout = &POOLED[start..POOLED.find("</bpmn:definitions>").unwrap()];
    refused(
        change("diagram", POOLED, &[(layout, "")]),
        "removes the diagram's layout",
    );
}

#[test]
fn ts12_a_new_diagram_without_layout_takes_positions() {
    let body = "<?xml version=\"1.0\"?>\n<definitions xmlns=\"http://www.omg.org/spec/BPMN/20100524/MODEL\" id=\"D\" targetNamespace=\"urn:t\">\n  <process id=\"P\">\n    <task id=\"T\" />\n  </process>\n</definitions>";
    let checked = check_new("diagram", "New", body, &[], &HashMap::new()).unwrap();
    assert!(checked.needs_layout);
    let positions = |id: &str| -> Positions {
        serde_json::from_value(serde_json::json!({
            "shapes": [{"elementId": id, "x": 1, "y": 1, "width": 100, "height": 80, "expanded": false}],
            "edges": [],
        }))
        .unwrap()
    };
    let drawn = check_laid_out(&checked.body, &positions("T")).unwrap();
    assert!(!drawn.needs_layout && drawn.body.contains("BPMNShape"));
    assert!(check_laid_out(&checked.body, &positions("X")).is_err());
}

/// The text of each element of the model, without its layout.
fn model_text(body: &str) -> String {
    let start = body.find("<bpmndi:BPMNDiagram").unwrap_or(body.len());
    let end = body
        .find("</bpmndi:BPMNDiagram>")
        .map_or(start, |i| i + "</bpmndi:BPMNDiagram>".len());
    let rest = format!("{}{}", &body[..start], &body[end..]);
    rest.split_whitespace().collect::<Vec<_>>().join(" ")
}

// The payloads are what the page's own layout makes of each file, which
// `layoutPositions.test.ts` proves.
#[test]
fn ts13_the_pages_own_layouts_draw_every_element() {
    let files = [
        (
            include_str!("../../tests/fixtures/bpmn/layout/flat.bpmn"),
            include_str!("../../tests/fixtures/bpmn/layout/flat.json"),
        ),
        (
            include_str!("../../tests/fixtures/bpmn/layout/subprocess.bpmn"),
            include_str!("../../tests/fixtures/bpmn/layout/subprocess.json"),
        ),
        (
            include_str!("../../tests/fixtures/bpmn/layout/nested.bpmn"),
            include_str!("../../tests/fixtures/bpmn/layout/nested.json"),
        ),
    ];
    for (bare, payload) in files {
        let checked = check_new("diagram", "New", bare, &[], &HashMap::new()).unwrap();
        assert!(checked.needs_layout);
        let positions: Positions = serde_json::from_str(payload).unwrap();
        let drawn = check_laid_out(&checked.body, &positions).unwrap().body;
        assert_eq!(crate::bpmn::layout_problems(&drawn).unwrap().len(), 0);
        assert_eq!(model_text(&drawn), model_text(bare));
        for id in positions.shapes.iter().map(|s| &s.element_id) {
            assert!(drawn.contains(&format!("bpmnElement=\"{id}\"")), "{id}");
        }
    }
}

#[test]
fn a_component_is_written_only_on_its_element() {
    let checked = check_change(
        "uml",
        ACTIVITY,
        &edits(&[("  a1 --> a2", "  a3(\"«action» New\")\n  a1 --> a2")]),
        "~",
        &[wanted("a2"), wanted("a3")],
        &library("action"),
    )
    .unwrap();
    let revision = library("action")[ID].values_revision();
    let details = format!(
        "{{\"properties\":[\"who: 100\\u0025 «team»\"],\"component\":{{\"id\":\"{ID}\",\"valuesRevision\":\"{revision}\"}}}}"
    );
    let label = "«action, shared» Triage #quot;now#quot;";
    let expected = ACTIVITY
        .replace("«action» Treat", label)
        .replace("{\"properties\":[\"who: nurse\"]}", &details)
        .replace("  a1 -->", &format!("  a3(\"{label}\")\n  a1 -->"))
        + &format!("  %% sebenza:element a3 {details}\n");
    assert_eq!(checked.body, expected);
    let ids: Vec<&str> = checked.parts.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "element:a2",
            "property:a2:who",
            "component:a2",
            "element:a3",
            "component:a3"
        ]
    );
    let needing = |attached: &[&str], changes: bool| -> Vec<&str> {
        let components = attached.iter().map(|s| s.to_string()).collect();
        let agreed = Agreed {
            components,
            changes,
        };
        let needs = |p: &&Part| needs_approval(p, &checked.components, &agreed);
        let needed = checked.parts.iter().filter(needs);
        needed.map(|p| p.id.as_str()).collect()
    };
    let changed = ["element:a2", "property:a2:who"];
    let placed = ["component:a2", "component:a3"];
    assert_eq!(needing(&[ID], false), changed);
    assert_eq!(needing(&[], false), [changed, placed].concat());
    assert_eq!(needing(&[], true), placed);
    assert!(needing(&[ID], true).is_empty());
}

#[test]
fn allowing_changes_never_covers_a_removal_or_an_unexplained_difference() {
    let agreed = Agreed {
        changes: true,
        ..Agreed::default()
    };
    let needing = |changes: &[(&str, &str)]| {
        let checked = change("uml", ACTIVITY, changes).unwrap();
        let parts = checked.parts.iter();
        parts.filter(|p| needs_approval(p, &[], &agreed)).count()
    };
    assert_eq!(needing(&[("Assess", "Check")]), 0);
    assert_eq!(needing(&[("  a1 --> a2\n", "")]), 1);
    assert_eq!(needing(&[("  a1 --> a2", "  a1  --> a2")]), 1);
}

#[test]
fn a_component_that_does_not_fit_is_refused() {
    let using = |uses: &[ComponentUse], library: &HashMap<String, Component>| {
        check_new("uml", "New", ACTIVITY, uses, library)
    };
    refused(
        using(&[wanted("a1")], &library("database")),
        "type database",
    );
    refused(
        using(&[wanted("zz")], &library("action")),
        "not in the diagram",
    );
    refused(using(&[wanted("a1")], &HashMap::new()), "not sent");
    refused(
        using(&[wanted("a1"), wanted("a1")], &library("action")),
        "two shared components",
    );
    let uses = [wanted("Task_A")];
    refused(
        check_new("diagram", "New", POOLED, &uses, &library("action")),
        "cannot use",
    );
    let new = using(&[wanted("a1")], &library("action")).unwrap();
    assert_eq!(new.parts.len(), 1);
    assert_eq!(new.parts[0].id, "component:a1");
    // A node becomes a swimlane, as on the canvas.
    let lane = "flowchart TB\n  %% sebenza:kind activity\n  subgraph l1 [\"«swimlane» A\"]\n  end";
    assert!(check_new("uml", "New", lane, &[wanted("l1")], &library("node")).is_ok());
}

#[test]
fn the_helper_cannot_write_or_move_a_link() {
    let revision = "0".repeat(40);
    let line = format!(
        "  %% sebenza:element a1 {{\"component\":{{\"id\":\"{ID}\",\"valuesRevision\":\"{revision}\"}}}}\n"
    );
    let linked = format!("{ACTIVITY}{line}");
    refused(
        change(
            "uml",
            ACTIVITY,
            &[("  a1 --> a2\n", &format!("  a1 --> a2\n{line}"))],
        ),
        "link itself",
    );
    refused(
        check_new("uml", "New", &linked, &[], &HashMap::new()),
        "link itself",
    );
    refused(
        change("uml", &linked, &[(&revision, &"1".repeat(40))]),
        "link itself",
    );
    // Keeping one, or taking it away, is an ordinary change.
    assert!(change("uml", &linked, &[("Assess", "Check")]).is_ok());
    let removed = change("uml", &linked, &[(&line, "")]).unwrap();
    assert_eq!(removed.parts[0].id, "component:a1");
}

#[test]
fn a_component_can_be_used_without_other_edits() {
    let using = |uses: &[ComponentUse]| {
        check_change("uml", ACTIVITY, &[], "<~1~>", uses, &library("action"))
    };
    assert_eq!(using(&[wanted("a1")]).unwrap().components.len(), 1);
    refused(using(&[]), "no edits");
}
