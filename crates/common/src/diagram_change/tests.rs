//! TS-05 (edits), TS-07, TS-08 and TS-09.

use super::*;
use crate::bpmn::{BpmnValidator, ScanMode};

const POOLED: &str = include_str!("../../tests/fixtures/bpmn/fr02_complete.bpmn");

const ACTIVITY: &str = r#"flowchart TB
  %% sebenza:kind activity
  %% sebenza:format 1
  subgraph l1 ["«swimlane» Nurse"]
    a1("«action» Assess")
    a2("«action, urgent» Treat")
  end
  f1(("«final»"))
  a1 -->|"[ok]"| a2
  a2 --> f1
  %% sebenza:layout {"l1":[0,0,300,200],"a1":[10,10],"a2":[10,90],"f1":[400,10]}
  %% sebenza:element a1 {"properties":["who: nurse","where: ward"],"component":{"id":"01ARZ3NDEKTSV4RRFFQ69G5FAV","valuesRevision":"0123456789abcdef0123456789abcdef01234567"}}"#;

fn edit(find: &str, replace: &str) -> Edit {
    Edit {
        find: find.into(),
        replace: replace.into(),
    }
}

/// `source` with each `(from, to)` made once.
fn with(source: &str, changes: &[(&str, &str)]) -> String {
    let edits: Vec<Edit> = changes.iter().map(|(a, b)| edit(a, b)).collect();
    apply_edits(source, &edits, "\u{1}none").unwrap()
}

/// Each part as `action id: before => after`.
fn brief(before: &str, after: &str) -> Vec<String> {
    let is_bpmn = before.starts_with('<') || before.starts_with('\u{feff}');
    let text = |t: &Option<String>| t.clone().unwrap_or_else(|| "-".into()).replace('\n', " / ");
    list_parts(before, after, is_bpmn)
        .iter()
        .map(|p| {
            let action = format!("{:?}", p.action).to_lowercase();
            format!(
                "{action} {}: {} => {}",
                p.id,
                text(&p.before),
                text(&p.after)
            )
        })
        .collect()
}

#[track_caller]
fn uml(changes: &[(&str, &str)], expected: &[&str]) {
    assert_eq!(brief(ACTIVITY, &with(ACTIVITY, changes)), expected);
}

#[track_caller]
fn bpmn(changes: &[(&str, &str)], expected: &[&str]) {
    let after = with(POOLED, changes);
    let checked = BpmnValidator::shared()
        .unwrap()
        .validate(&after, ScanMode::Report);
    assert!(checked.is_ok(), "{checked:?}");
    assert_eq!(brief(POOLED, &after), expected);
}

const OTHER: &str = "changed other: - => -";

#[test]
fn ts05_edits_are_exact_and_all_at_once() {
    let body = "one two\r\nthree two\n";
    let run = |edits: &[Edit]| apply_edits(body, edits, "<~7~>");
    assert_eq!(
        run(&[edit("three", "3"), edit("one two\n", "two\n")]).unwrap(),
        "two\n3 two\n"
    );
    let refused = |edits: &[Edit]| run(edits).unwrap_err();
    assert_eq!(refused(&[]), "it has no edits");
    assert_eq!(refused(&[edit("", "x")]), "edit 1 has nothing to find");
    assert_eq!(
        refused(&[edit("one", "1"), edit("four", "4")]),
        "the text edit 2 looks for is not in the diagram"
    );
    assert_eq!(
        refused(&[edit("two", "2")]),
        "the text edit 1 looks for is in the diagram more than once"
    );
    assert_eq!(
        refused(&[edit("one t", "x"), edit("two\nt", "y")]),
        "two edits change the same text"
    );
    assert_eq!(refused(&[edit("one", "one")]), "it changes nothing");
    assert!(refused(&[edit("one", &"é".repeat(70_000))]).contains("131072"));
    // Touching edits do not overlap; a text found over itself is found twice.
    assert_eq!(
        run(&[edit("one", "1"), edit(" two\nth", "-")]).unwrap(),
        "1-ree two\n"
    );
    assert!(apply_edits("aaa", &[edit("aa", "b")], "~").is_err());
}

// TS-02 (part): a match across a split long line, in a one-line body.
#[test]
fn ts02_split_markers_are_not_part_of_an_edit() {
    let body = "abcdefghij";
    let split = "<~7~>";
    for find in ["cd<~7~>\nef", "cd<~7~>ef", "cdef"] {
        assert_eq!(
            apply_edits(body, &[edit(find, "CD<~7~>\nEF")], split).unwrap(),
            "abCDEFghij"
        );
    }
}

#[test]
fn ts07_each_uml_difference_is_its_own_part() {
    uml(
        &[("Assess", "Triage")],
        &["changed element:a1: name: Assess => name: Triage"],
    );
    uml(
        &[("«action, urgent» Treat", "«action» Treat")],
        &["changed element:a2: stereotype: urgent => "],
    );
    uml(
        &[("who: nurse", "who: doctor")],
        &["changed property:a1:who: nurse => doctor"],
    );
    uml(
        &[("\"where: ward\"", "\"when: now\"")],
        &[
            "added property:a1:when: - => now",
            "removed property:a1:where: ward => -",
        ],
    );
    uml(
        &[(
            ",\"component\":{\"id\":\"01ARZ3NDEKTSV4RRFFQ69G5FAV\",\"valuesRevision\":\"0123456789abcdef0123456789abcdef01234567\"}",
            "",
        )],
        &[
            "removed component:a1: 01ARZ3NDEKTSV4RRFFQ69G5FAV at 0123456789abcdef0123456789abcdef01234567 => -",
        ],
    );
    uml(
        &[("[ok]", "[yes]")],
        &["changed connection:a1:control:a2:1: [ok] => [yes]"],
    );
    uml(
        &[("a2 --> f1", "a1 --> f1")],
        &[
            "removed connection:a2:control:f1:1:  => -",
            "added connection:a1:control:f1:1: - => ",
        ],
    );
    uml(
        &[("flowchart TB", "flowchart LR")],
        &["changed direction: TB => LR"],
    );
    uml(
        &[("[10,10]", "[20,10]"), ("[10,90]", "[10,95]")],
        &["changed moves: - => action \"Assess\" / action \"Treat\""],
    );
}

#[test]
fn ts07_added_and_removed_elements() {
    uml(
        &[
            (
                "    a2(\"«action, urgent» Treat\")",
                "    a2(\"«action, urgent» Treat\")\n    a3(\"«action» Review\")",
            ),
            ("  a2 --> f1", "  a2 --> a3\n  a3 --> f1"),
        ],
        &[
            "added element:a3: - => in: swimlane \"Nurse\" (l1) / name: Review / type: action",
            "removed connection:a2:control:f1:1:  => -",
            "added connection:a2:control:a3:1: - => ",
            "added connection:a3:control:f1:1: - => ",
        ],
    );
    uml(
        &[
            ("  f1((\"«final»\"))\n", ""),
            ("\n  a2 --> f1", ""),
            (",\"f1\":[400,10]", ""),
        ],
        &[
            "removed element:f1: name:  / type: final => -",
            "removed connection:a2:control:f1:1:  => -",
        ],
    );
    // Moved out of its lane; the lane itself is unchanged.
    uml(
        &[(
            "    a2(\"«action, urgent» Treat\")\n  end",
            "  end\n  a2(\"«action, urgent» Treat\")",
        )],
        &["changed element:a2: in: swimlane \"Nurse\" (l1) => "],
    );
}

#[test]
fn ts07_a_link_on_a_new_element_is_a_part_of_its_own() {
    let line = "\n  a9(\"«action» X\")\n  a2 --> f1\n  %% sebenza:element a9 {\"component\":{\"id\":\"01ARZ3NDEKTSV4RRFFQ69G5FAV\",\"valuesRevision\":\"0123456789abcdef0123456789abcdef01234567\"}}";
    let after = with(ACTIVITY, &[("\n  a2 --> f1", line)]);
    let parts = brief(ACTIVITY, &after);
    assert_eq!(parts.len(), 2, "{parts:?}");
    assert!(parts[1].starts_with("added component:a9: - => 01ARZ"));
}

#[test]
fn ts07_other_mermaid_is_compared_line_by_line() {
    let before = "sequenceDiagram\n  A->>B: hi\n  B->>A: yes\n  A->>B: bye";
    assert_eq!(
        brief(
            before,
            "sequenceDiagram\n  A->>B: hello\n  B->>A: yes\n  Note over A: x\n  A->>B: bye"
        ),
        [
            "changed line:2-2:   A->>B: hi =>   A->>B: hello",
            "added line:-4: - =>   Note over A: x",
        ]
    );
    assert_eq!(
        brief(before, "sequenceDiagram\n  A->>B: hi\n  A->>B: bye\n"),
        ["removed line:3-:   B->>A: yes => -", "added line:-4: - => "]
    );
    let long: String = (0..3000).map(|i| format!("line {i}\n")).collect();
    let other: String = (0..3000).map(|i| format!("row {i}\n")).collect();
    assert_eq!(
        brief(&format!("a\n{long}"), &format!("a\n{other}")).len(),
        3000
    );
}

#[test]
fn ts08_each_bpmn_difference_is_its_own_part() {
    bpmn(
        &[("name=\"Assess cost\"", "name=\"Check cost\"")],
        &["changed element:Task_B: name: Assess cost => name: Check cost"],
    );
    bpmn(
        &[("name=\"yes\"", "name=\"complete\"")],
        &["changed element:F3: name: yes => name: complete"],
    );
    bpmn(
        &[("isExecutable=\"false\"", "isExecutable=\"true\"")],
        &["changed element:Process_1: isExecutable: false => isExecutable: true"],
    );
    bpmn(
        &[
            ("x=\"260\" y=\"120\"", "x=\"265\" y=\"125\""),
            (
                "<di:waypoint x=\"218\" y=\"160\" />",
                "<di:waypoint x=\"218\" y=\"161\" />",
            ),
        ],
        &["changed moves: - => task \"Check completeness\" / sequenceFlow \"F1\""],
    );
    bpmn(
        &[("isMarkerVisible=\"true\"", "isMarkerVisible=\"false\"")],
        &["changed appearance:Gw_X: isMarkerVisible: true => isMarkerVisible: false"],
    );
    bpmn(
        &[
            ("        <bpmn:flowNodeRef>Task_A</bpmn:flowNodeRef>\n", ""),
            (
                "<bpmn:flowNodeRef>Task_B</bpmn:flowNodeRef>\n",
                "<bpmn:flowNodeRef>Task_B</bpmn:flowNodeRef>\n        <bpmn:flowNodeRef>Task_A</bpmn:flowNodeRef>\n",
            ),
        ],
        &["changed element:Task_A: in lane: Lane_A => in lane: Lane_B"],
    );
}

// Agreeing lists of flows say nothing new; disagreeing ones are shown.
#[test]
fn ts08_flow_lists_are_shown_only_when_they_disagree() {
    bpmn(
        &[
            (
                "sourceRef=\"Catch_1\" targetRef=\"End_2\"",
                "sourceRef=\"Catch_1\" targetRef=\"End_1\"",
            ),
            ("      <bpmn:incoming>F5</bpmn:incoming>\n", ""),
            (
                "<bpmn:incoming>F11</bpmn:incoming>\n",
                "<bpmn:incoming>F11</bpmn:incoming>\n      <bpmn:incoming>F5</bpmn:incoming>\n",
            ),
        ],
        &["changed element:F5: targetRef: End_2 => targetRef: End_1"],
    );
    bpmn(
        &[("      <bpmn:incoming>F8</bpmn:incoming>\n", "")],
        &["changed element:Gw_J:  => incoming list disagrees, has: F9"],
    );
}

#[test]
fn ts08_an_added_step_lists_only_what_is_new() {
    bpmn(
        &[
            (
                "        <bpmn:flowNodeRef>Task_A</bpmn:flowNodeRef>\n",
                "        <bpmn:flowNodeRef>Task_A</bpmn:flowNodeRef>\n        <bpmn:flowNodeRef>Task_N</bpmn:flowNodeRef>\n",
            ),
            (
                "    <bpmn:exclusiveGateway id=\"Gw_X\"",
                "    <bpmn:task id=\"Task_N\" name=\"Review\">\n      <bpmn:incoming>F2</bpmn:incoming>\n      <bpmn:outgoing>F12</bpmn:outgoing>\n    </bpmn:task>\n    <bpmn:exclusiveGateway id=\"Gw_X\"",
            ),
            (
                "      <bpmn:incoming>F2</bpmn:incoming>\n",
                "      <bpmn:incoming>F12</bpmn:incoming>\n",
            ),
            (
                "sourceRef=\"Task_A\" targetRef=\"Gw_X\" />\n",
                "sourceRef=\"Task_A\" targetRef=\"Task_N\" />\n    <bpmn:sequenceFlow id=\"F12\" sourceRef=\"Task_N\" targetRef=\"Gw_X\" />\n",
            ),
            (
                "      <bpmndi:BPMNShape id=\"Gw_X_di\"",
                "      <bpmndi:BPMNShape id=\"Task_N_di\" bpmnElement=\"Task_N\">\n        <dc:Bounds x=\"270\" y=\"170\" width=\"90\" height=\"70\" />\n      </bpmndi:BPMNShape>\n      <bpmndi:BPMNShape id=\"Gw_X_di\"",
            ),
            (
                "      <bpmndi:BPMNEdge id=\"F3_di\"",
                "      <bpmndi:BPMNEdge id=\"F12_di\" bpmnElement=\"F12\">\n        <di:waypoint x=\"1\" y=\"1\" />\n        <di:waypoint x=\"2\" y=\"2\" />\n      </bpmndi:BPMNEdge>\n      <bpmndi:BPMNEdge id=\"F3_di\"",
            ),
        ],
        &[
            "changed element:F2: targetRef: Gw_X => targetRef: Task_N",
            "added element:Task_N: - => element type: task / in lane: Lane_A / is in: Process_1 / name: Review",
            "added element:F12: - => element type: sequenceFlow / is in: Process_1 / sourceRef: Task_N / targetRef: Gw_X",
        ],
    );
}

#[test]
fn ts08_content_without_an_id_belongs_to_its_element() {
    bpmn(
        &[(
            "name=\"Assess cost\">\n",
            "name=\"Assess cost\">\n      <bpmn:documentation>Ask twice</bpmn:documentation>\n",
        )],
        &["changed element:Task_B:  => content inside: <documentation>Ask twice</>"],
    );
}

// TS-09: what no rule explains needs approval, alone or beside a real change.
#[test]
fn ts09_an_unexplained_uml_difference_is_other_text() {
    for change in [
        ("flowchart TB", "graph TB"),
        ("  %% sebenza:format 1\n", ""),
        ("    a1(\"", "     a1(\""),
        ("  a2 --> f1", "  a2 -->  f1"),
        ("  a2 --> f1", "  a2 --> f1;"),
        ("  a2 --> f1\n", "  a2 --> f1\n\n"),
        ("  a2 --> f1", "  a2\n  a2 --> f1"),
        (
            "\"who: nurse\",\"where: ward\"",
            "\"where: ward\",\"who: nurse\"",
        ),
        ("  a2 --> f1", "  a2 --> f1\n  %% sebenza:element zz {}"),
        ("\"f1\":[400,10]", "\"f1\":[400,10],\"zz\":[1,2]"),
        ("Assess", "As#115;ess"),
    ] {
        let after = with(ACTIVITY, &[change]);
        let parts = brief(ACTIVITY, &after);
        if change.0 == "Assess" {
            assert!(parts[0].starts_with("changed element:a1"), "{parts:?}");
            continue;
        }
        assert_eq!(parts, [OTHER], "{change:?}");
        if !change.0.contains("a1(") {
            let both = with(&after, &[("Assess", "Triage")]);
            assert_eq!(brief(ACTIVITY, &both).len(), 2, "{change:?}");
        }
    }
    let swapped = with(
        ACTIVITY,
        &[(
            "  a1 -->|\"[ok]\"| a2\n  a2 --> f1",
            "  a2 --> f1\n  a1 -->|\"[ok]\"| a2",
        )],
    );
    assert_eq!(brief(ACTIVITY, &swapped), [OTHER], "order");
    let grouped = with(
        ACTIVITY,
        &[
            ("  end\n", "    a1 -->|\"[ok]\"| a2\n  end\n"),
            ("  a1 -->|\"[ok]\"| a2\n", ""),
        ],
    );
    assert_eq!(
        brief(ACTIVITY, &grouped),
        [OTHER],
        "a connection moved into a lane"
    );
}

#[test]
fn ts09_an_unexplained_bpmn_difference_is_other_text() {
    for change in [
        (
            "  <bpmn:collaboration",
            "  <!-- hello -->\n  <bpmn:collaboration",
        ),
        (
            "<bpmn:definitions ",
            "<bpmn:definitions xmlns:evil=\"urn:x\" ",
        ),
        (
            "targetNamespace=\"http://bpmn.io/schema/bpmn\"",
            "targetNamespace=\"urn:x\"",
        ),
        ("id=\"Definitions_2\"", "id=\"Definitions_3\""),
        ("id=\"Diagram_2\"", "id=\"Diagram_3\""),
        (
            "<bpmndi:BPMNDiagram id=\"Diagram_2\">",
            "<bpmndi:BPMNDiagram id=\"Diagram_2\" name=\"x\">",
        ),
        (
            "    <bpmn:task id=\"Task_B\"",
            "      <bpmn:task id=\"Task_B\"",
        ),
        (
            "<bpmn:task id=\"Task_B\" name",
            "<bpmn:task  id=\"Task_B\" name",
        ),
        (
            "id=\"Task_B\" name=\"Assess cost\"",
            "name=\"Assess cost\" id=\"Task_B\"",
        ),
        ("name=\"Assess cost\"", "name='Assess cost'"),
        ("name=\"Assess cost\"", "name=\"Assess&#32;cost\""),
        (
            "<bpmn:timerEventDefinition id=\"TimerDef_1\" />",
            "<bpmn:timerEventDefinition id=\"TimerDef_1\"></bpmn:timerEventDefinition>",
        ),
        ("</bpmn:definitions>\n", "</bpmn:definitions>\n<!-- x -->\n"),
        ("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n", ""),
        (
            "<bpmn:incoming>F8</bpmn:incoming>",
            "<bpmn:incoming> F8</bpmn:incoming>",
        ),
        (
            "        <di:waypoint x=\"600\" y=\"320\" />",
            "\n        <di:waypoint x=\"600\" y=\"320\" />",
        ),
    ] {
        let after = with(POOLED, &[change]);
        assert_eq!(brief(POOLED, &after), [OTHER], "{change:?}");
        let both = with(&after, &[("Assess policy", "Check policy")]);
        assert_eq!(brief(POOLED, &both).len(), 2, "{change:?}");
    }
    let id = with(POOLED, &[("id=\"Task_B_di\"", "id=\"Task_Z_di\"")]);
    assert_eq!(
        brief(POOLED, &id),
        ["changed appearance:Task_B: id: Task_B_di => id: Task_Z_di"]
    );
}

/// A small repeatable random source.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % sides
    }
}

/// `source` with one random small change.
fn mutated(source: &str, bits: &[&str], dice: &mut Dice) -> String {
    let mut lines: Vec<String> = source.split('\n').map(str::to_string).collect();
    let (i, j) = (dice.roll(lines.len()), dice.roll(lines.len()));
    match dice.roll(5) {
        0 => lines.swap(i, j),
        1 => {
            lines.remove(i);
        }
        2 => {
            let copy = lines[j].clone();
            lines.insert(i, copy);
        }
        _ => {
            let line = &mut lines[i];
            let places: Vec<usize> = line
                .char_indices()
                .map(|(at, _)| at)
                .chain([line.len()])
                .collect();
            let at = places[dice.roll(places.len())];
            let to = places.iter().copied().find(|p| *p > at).unwrap_or(at);
            let new = bits[dice.roll(bits.len())];
            line.replace_range(at..if dice.roll(2) == 0 { to } else { at }, new);
        }
    }
    lines.join("\n")
}

/// The lines of `after` that `before` has, in order, and its new lines without
/// their spacing outside quotes, sorted. A line that is new has no earlier
/// spelling or place to differ from.
fn kept_and_new(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let old: Vec<&str> = before.split('\n').collect();
    let (kept, new): (Vec<&str>, Vec<&str>) = after.split('\n').partition(|l| old.contains(l));
    let unspaced = |line: &&str| -> String {
        let pieces = line.split('"').enumerate().map(|(i, piece)| match i % 2 {
            0 => piece.replace(';', " ").split_whitespace().collect(),
            _ => piece.to_string(),
        });
        pieces.collect::<Vec<_>>().join("\"")
    };
    let mut new: Vec<String> = new.iter().map(unspaced).collect();
    new.sort();
    (kept.iter().map(|l| l.to_string()).collect(), new)
}

/// Beside a real change, any further difference must change the list of parts.
fn nothing_is_left_out(before: &str, changed: &str, bits: &[&str], valid: impl Fn(&str) -> bool) {
    let is_bpmn = before.starts_with('<');
    let expected = list_parts(before, changed, is_bpmn);
    let mut dice = Dice(11);
    let mut tried = 0;
    let mut missed = Vec::new();
    for _ in 0..6000 {
        let after = mutated(changed, bits, &mut dice);
        let is_same = || kept_and_new(before, &after) == kept_and_new(before, changed);
        if after == changed || !valid(&after) || is_same() {
            continue;
        }
        tried += 1;
        if list_parts(before, &after, is_bpmn) == expected {
            missed.push(line_parts::compare(changed, &after));
        }
    }
    assert!(tried > 500, "only {tried} usable changes");
    assert!(
        missed.is_empty(),
        "{} of {tried}: {:#?}",
        missed.len(),
        &missed[..missed.len().min(3)]
    );
}

#[test]
fn ts09_no_uml_difference_is_left_out() {
    let changed = with(
        ACTIVITY,
        &[
            ("«final»", "«flow-final»"),
            ("  a2 --> f1", "  a2 --> f1\n  a2 --> a1"),
        ],
    );
    let bits = [" ", ";", "x", "1", "", "\t", "#", "a1", "%", "\"", "-"];
    nothing_is_left_out(
        ACTIVITY,
        &changed,
        &bits,
        |s| matches!(detect_kind(s), Some(MermaidKind::Uml(kind)) if read_uml(kind, s).is_some()),
    );
}

#[test]
fn ts09_no_bpmn_difference_is_left_out() {
    let changed = with(POOLED, &[("Assess policy", "Check policy")]);
    let bits = [
        " ",
        "x",
        "1",
        "",
        "\t",
        "<!-- c -->",
        "'",
        "&#32;",
        "<bpmn:documentation/>",
        " name=\"n\"",
        "/",
    ];
    let validator = BpmnValidator::shared().unwrap();
    nothing_is_left_out(POOLED, &changed, &bits, |s| {
        validator.validate(s, ScanMode::Report).is_ok()
    });
}
