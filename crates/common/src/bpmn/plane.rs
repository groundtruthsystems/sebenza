//! Step 3: the single-plane DI rules (handover §2.2, step 3).
//!
//! v1 draws a diagram on exactly one `BPMNDiagram` with one `BPMNPlane`,
//! bound to the collaboration if there is one, else to the single process.
//! The plane's *scope* is what it can draw: the collaboration's
//! participants, message flows and artifacts, every referenced process's
//! lanes, flow elements and artifacts, and the contents of sub-processes
//! drawn expanded. Collapsed sub-process contents would need a drill-down
//! plane, which v1 does not support, so they are out of scope.
//!
//! Every shape must reference a flow node, participant, lane, data object
//! or artifact in scope, and every edge a sequence flow, message flow or
//! association in scope (`di_wrong_type`). Every FR-02 element and every
//! sequence flow in scope has exactly one shape or edge (`di_missing`).
//! References must resolve, ids must be unique, edges need two waypoints
//! and shapes need `Bounds` (`di_dangling`). The XSD already enforces the
//! last three, so here they are a backstop; it does not check that flow
//! references (`sourceRef`, `incoming`, ...) resolve, so this step does.

use std::collections::{HashMap, HashSet};

use roxmltree::{Document, Node};

use super::Rejection;

pub(super) const MODEL: &str = "http://www.omg.org/spec/BPMN/20100524/MODEL";
pub(super) const BPMNDI: &str = "http://www.omg.org/spec/BPMN/20100524/DI";
pub(super) const DC: &str = "http://www.omg.org/spec/DD/20100524/DC";
pub(super) const DI: &str = "http://www.omg.org/spec/DD/20100524/DI";

/// Model elements a `BPMNShape` may draw.
pub(super) const SHAPE_KINDS: &[&str] = &[
    // events
    "startEvent",
    "endEvent",
    "intermediateCatchEvent",
    "intermediateThrowEvent",
    "boundaryEvent",
    // activities
    "task",
    "userTask",
    "serviceTask",
    "sendTask",
    "receiveTask",
    "manualTask",
    "businessRuleTask",
    "scriptTask",
    "subProcess",
    "adHocSubProcess",
    "transaction",
    "callActivity",
    // gateways
    "exclusiveGateway",
    "parallelGateway",
    "inclusiveGateway",
    "eventBasedGateway",
    "complexGateway",
    // pools and lanes
    "participant",
    "lane",
    // data
    "dataObject",
    "dataObjectReference",
    "dataStoreReference",
    "dataInput",
    "dataOutput",
    // artifacts
    "textAnnotation",
    "group",
];

/// Model elements a `BPMNEdge` may draw.
pub(super) const EDGE_KINDS: &[&str] = &[
    "sequenceFlow",
    "messageFlow",
    "association",
    "dataInputAssociation",
    "dataOutputAssociation",
];

/// FR-02 elements (plus sequence flows) that must be drawn exactly once.
const REQUIRED_KINDS: &[&str] = &[
    "startEvent",
    "endEvent",
    "intermediateCatchEvent",
    "intermediateThrowEvent",
    "boundaryEvent",
    "task",
    "userTask",
    "serviceTask",
    "sendTask",
    "receiveTask",
    "manualTask",
    "businessRuleTask",
    "scriptTask",
    "exclusiveGateway",
    "parallelGateway",
    "sequenceFlow",
    "participant",
    "lane",
];

/// Model attributes that hold an id reference.
const REF_ATTRIBUTES: &[&str] = &[
    "sourceRef",
    "targetRef",
    "processRef",
    "attachedToRef",
    "default",
];
/// Model elements whose text is an id reference.
const REF_ELEMENTS: &[&str] = &["incoming", "outgoing", "flowNodeRef"];

/// Sub-process kinds whose contents may sit on the plane when expanded.
pub(super) const CONTAINER_KINDS: &[&str] = &["subProcess", "adHocSubProcess", "transaction"];

pub(super) fn is(node: &Node<'_, '_>, ns: &str, name: &str) -> bool {
    node.is_element() && node.tag_name().namespace() == Some(ns) && node.tag_name().name() == name
}

pub(super) fn model_kind<'a>(node: &Node<'a, '_>) -> Option<&'a str> {
    (node.is_element() && node.tag_name().namespace() == Some(MODEL))
        .then(|| node.tag_name().name())
}

/// The local part of a QName attribute value (`bpmn:Task_1` → `Task_1`).
pub(super) fn local(qname: &str) -> &str {
    qname.rsplit_once(':').map_or(qname, |(_, l)| l)
}

/// Every element by its id. Ids must be unique and model references resolve.
fn checked_ids<'a, 'i>(doc: &'a Document<'i>) -> Result<HashMap<&'a str, Node<'a, 'i>>, Rejection> {
    let mut ids: HashMap<&str, Node<'_, '_>> = HashMap::new();
    for node in doc.descendants().filter(Node::is_element) {
        if let Some(id) = node.attribute("id")
            && ids.insert(id, node).is_some()
        {
            return Err(Rejection::DiDangling(format!(
                "the id {id:?} is used twice"
            )));
        }
    }
    dangling_model_refs(doc, &ids)?;
    Ok(ids)
}

/// Checks a document without a layout that one can be made for: one process,
/// without pools or lanes.
pub(super) fn check_model(doc: &Document<'_>) -> Result<(), Rejection> {
    checked_ids(doc)?;
    let root = doc.root_element();
    let any = |ns, name| doc.descendants().any(|n| is(&n, ns, name));
    if any(BPMNDI, "BPMNDiagram") {
        return Err(Rejection::DiUnsupportedPlane(
            "the diagram already has a layout".to_string(),
        ));
    }
    if any(MODEL, "collaboration") || any(MODEL, "lane") {
        return Err(Rejection::DiMissing(
            "a diagram with pools or lanes needs its layout (BPMNDiagram)".to_string(),
        ));
    }
    expected_plane_target(root).map(|_| ())
}

/// Checks the plane rules on a document that already passed the XSD.
pub(super) fn check(doc: &Document<'_>) -> Result<(), Rejection> {
    let root = doc.root_element();
    let ids = checked_ids(doc)?;

    let diagrams: Vec<Node<'_, '_>> = root
        .children()
        .filter(|n| is(n, BPMNDI, "BPMNDiagram"))
        .collect();
    let diagram = match diagrams.as_slice() {
        [] => {
            return Err(Rejection::DiMissing(
                "the diagram has no layout (BPMNDiagram)".to_string(),
            ));
        }
        [one] => *one,
        _ => {
            return Err(Rejection::DiUnsupportedPlane(format!(
                "the layout is split across {} diagrams; only one plane is supported",
                diagrams.len()
            )));
        }
    };
    let planes: Vec<Node<'_, '_>> = diagram
        .children()
        .filter(|n| is(n, BPMNDI, "BPMNPlane"))
        .collect();
    let [plane] = planes.as_slice() else {
        return Err(Rejection::DiUnsupportedPlane(
            "the diagram must have exactly one plane".to_string(),
        ));
    };

    let target = expected_plane_target(root)?;
    let bound = plane
        .attribute("bpmnElement")
        .map(local)
        .ok_or_else(|| Rejection::DiDangling("the plane references no element".to_string()))?;
    let bound_node = ids.get(bound).ok_or_else(|| {
        Rejection::DiDangling(format!(
            "the plane references {bound:?}, which does not exist"
        ))
    })?;
    if bound_node.id() != target.id() {
        let kind = model_kind(bound_node).unwrap_or("element");
        return Err(Rejection::DiUnsupportedPlane(format!(
            "the plane is bound to the {kind} {bound:?}; it must be bound to the {}",
            if model_kind(&target) == Some("collaboration") {
                "collaboration"
            } else {
                "single process"
            }
        )));
    }

    // Shapes and edges: resolve, kind, Bounds and waypoints.
    let mut drawn: HashMap<&str, usize> = HashMap::new();
    let mut expanded: HashSet<&str> = HashSet::new();
    let mut references: Vec<(&str, Node<'_, '_>)> = Vec::new();
    for di in plane.children().filter(Node::is_element) {
        let shape = is(&di, BPMNDI, "BPMNShape");
        let edge = is(&di, BPMNDI, "BPMNEdge");
        if !shape && !edge {
            continue;
        }
        let what = if shape { "shape" } else { "edge" };
        let di_id = di.attribute("id").unwrap_or("?");
        let target = di.attribute("bpmnElement").map(local).ok_or_else(|| {
            Rejection::DiDangling(format!("the {what} {di_id:?} references no element"))
        })?;
        let node = *ids.get(target).ok_or_else(|| {
            Rejection::DiDangling(format!(
                "the {what} {di_id:?} references {target:?}, which does not exist"
            ))
        })?;
        let kind = model_kind(&node).unwrap_or("");
        let allowed = if shape { SHAPE_KINDS } else { EDGE_KINDS };
        if !allowed.contains(&kind) {
            return Err(Rejection::DiWrongType(format!(
                "the {what} {di_id:?} draws {target:?}, a {}, which a {what} cannot draw",
                if kind.is_empty() {
                    "non-model element"
                } else {
                    kind
                }
            )));
        }
        if shape {
            if !di.children().any(|c| is(&c, DC, "Bounds")) {
                return Err(Rejection::DiDangling(format!(
                    "the shape {di_id:?} has no Bounds"
                )));
            }
            if CONTAINER_KINDS.contains(&kind) && di.attribute("isExpanded") == Some("true") {
                expanded.insert(target);
            }
        } else if di.children().filter(|c| is(c, DI, "waypoint")).count() < 2 {
            return Err(Rejection::DiDangling(format!(
                "the edge {di_id:?} has fewer than two waypoints"
            )));
        }
        *drawn.entry(target).or_default() += 1;
        references.push((target, node));
    }

    let scope = scope_of(&target, &ids, &expanded);
    for (target, node) in &references {
        if !scope.contains(&node.id()) {
            return Err(Rejection::DiWrongType(format!(
                "{target:?} is outside the plane's scope; only one plane is supported"
            )));
        }
    }
    for node in doc.descendants().filter(|n| scope.contains(&n.id())) {
        let Some(kind) = model_kind(&node) else {
            continue;
        };
        if !REQUIRED_KINDS.contains(&kind) {
            continue;
        }
        let id = node.attribute("id").unwrap_or("?");
        match drawn.get(id).copied().unwrap_or(0) {
            1 => {}
            0 => {
                return Err(Rejection::DiMissing(format!(
                    "the {kind} {id:?} has no {}",
                    if kind == "sequenceFlow" {
                        "edge"
                    } else {
                        "shape"
                    }
                )));
            }
            n => {
                return Err(Rejection::DiMissing(format!(
                    "the {kind} {id:?} is drawn {n} times; it must be drawn exactly once"
                )));
            }
        }
    }
    Ok(())
}

/// Flow and lane references that name no element. libxml2 does not check
/// `xsd:IDREF` targets, so they are checked here.
fn dangling_model_refs(
    doc: &Document<'_>,
    ids: &HashMap<&str, Node<'_, '_>>,
) -> Result<(), Rejection> {
    for node in doc.descendants().filter(|n| model_kind(n).is_some()) {
        let owner = node.attribute("id").unwrap_or("?");
        for attr in REF_ATTRIBUTES {
            if let Some(target) = node.attribute(*attr).map(local)
                && !ids.contains_key(target)
            {
                return Err(Rejection::DiDangling(format!(
                    "{owner:?} {attr} references {target:?}, which does not exist"
                )));
            }
        }
        if let Some(kind) = model_kind(&node)
            && REF_ELEMENTS.contains(&kind)
        {
            let target = local(node.text().unwrap_or("").trim());
            if !ids.contains_key(target) {
                return Err(Rejection::DiDangling(format!(
                    "a {kind} reference names {target:?}, which does not exist"
                )));
            }
        }
    }
    Ok(())
}

/// The element the plane must be bound to: the collaboration, else the
/// single process.
fn expected_plane_target<'a, 'i>(root: Node<'a, 'i>) -> Result<Node<'a, 'i>, Rejection> {
    let collaborations: Vec<Node<'_, '_>> = root
        .children()
        .filter(|n| is(n, MODEL, "collaboration"))
        .collect();
    match collaborations.as_slice() {
        [one] => return Ok(*one),
        [] => {}
        _ => {
            return Err(Rejection::DiUnsupportedPlane(
                "the diagram has more than one collaboration; only one plane is supported"
                    .to_string(),
            ));
        }
    }
    let processes: Vec<Node<'_, '_>> = root
        .children()
        .filter(|n| is(n, MODEL, "process"))
        .collect();
    match processes.as_slice() {
        [one] => Ok(*one),
        [] => Err(Rejection::DiUnsupportedPlane(
            "the diagram has neither a collaboration nor a process to draw".to_string(),
        )),
        _ => Err(Rejection::DiUnsupportedPlane(
            "several processes need a collaboration; only one plane is supported".to_string(),
        )),
    }
}

/// Node ids (roxmltree's) of everything the plane may draw.
fn scope_of<'a, 'i>(
    target: &Node<'a, 'i>,
    ids: &HashMap<&str, Node<'a, 'i>>,
    expanded: &HashSet<&str>,
) -> HashSet<roxmltree::NodeId> {
    let mut scope = HashSet::new();
    let mut containers: Vec<Node<'a, 'i>> = Vec::new();
    if model_kind(target) == Some("collaboration") {
        for child in target.children().filter(Node::is_element) {
            scope.insert(child.id());
            if is(&child, MODEL, "participant")
                && let Some(process) = child.attribute("processRef").map(local)
                && let Some(p) = ids.get(process)
                && is(p, MODEL, "process")
            {
                containers.push(*p);
            }
        }
    } else {
        containers.push(*target);
    }
    while let Some(container) = containers.pop() {
        for child in container.children().filter(Node::is_element) {
            scope.insert(child.id());
            match model_kind(&child) {
                Some("laneSet") => add_lanes(child, &mut scope),
                Some(kind) if CONTAINER_KINDS.contains(&kind) => {
                    if child
                        .attribute("id")
                        .is_some_and(|id| expanded.contains(id))
                    {
                        containers.push(child);
                    }
                }
                Some(kind) if SHAPE_KINDS.contains(&kind) => {
                    // Boundary data and associations hang off activities.
                    for inner in child.children().filter(|n| {
                        matches!(
                            model_kind(n),
                            Some("dataInputAssociation" | "dataOutputAssociation")
                        )
                    }) {
                        scope.insert(inner.id());
                    }
                }
                _ => {}
            }
        }
    }
    scope
}

fn add_lanes(lane_set: Node<'_, '_>, scope: &mut HashSet<roxmltree::NodeId>) {
    for lane in lane_set.descendants().filter(|n| is(n, MODEL, "lane")) {
        scope.insert(lane.id());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = include_str!("../../tests/fixtures/bpmn/minimal.bpmn");

    fn code(xml: &str) -> &'static str {
        let doc = Document::parse(xml).expect("well-formed");
        match check(&doc) {
            Ok(()) => "ok",
            Err(e) => e.code(),
        }
    }

    #[test]
    fn the_fixture_passes() {
        assert_eq!(code(MINIMAL), "ok");
    }

    // TS-10 variants the XSD normally catches first; the plane rules refuse
    // them on their own too.
    #[test]
    fn dangling_backstops_hold_without_the_xsd() {
        let duplicate = MINIMAL.replacen("id=\"End_1_di\"", "id=\"Task_1_di\"", 1);
        let one_waypoint = MINIMAL.replacen("<di:waypoint x=\"240\" y=\"120\" />", "", 1);
        let no_bounds = MINIMAL.replacen(
            "<dc:Bounds x=\"152\" y=\"102\" width=\"36\" height=\"36\" />",
            "",
            1,
        );
        let no_ref = MINIMAL.replacen(" bpmnElement=\"Task_1\"", "", 1);
        let no_plane_ref = MINIMAL.replacen(" bpmnElement=\"Process_1\"", "", 1);
        for (name, xml) in [
            ("duplicate id", duplicate),
            ("one waypoint", one_waypoint),
            ("no Bounds", no_bounds),
            ("shape without a reference", no_ref),
            ("plane without a reference", no_plane_ref),
        ] {
            assert_eq!(code(&xml), "di_dangling", "{name}");
        }
    }

    #[test]
    fn dangling_model_references_are_refused() {
        for (from, to) in [
            ("targetRef=\"End_1\"", "targetRef=\"Nope\""),
            ("sourceRef=\"Start_1\"", "sourceRef=\"Nope\""),
            (
                "<bpmn:incoming>Flow_1</bpmn:incoming>",
                "<bpmn:incoming>Nope</bpmn:incoming>",
            ),
        ] {
            assert_eq!(code(&MINIMAL.replacen(from, to, 1)), "di_dangling", "{to}");
        }
    }

    #[test]
    fn prefixed_references_resolve() {
        let prefixed = MINIMAL.replace("bpmnElement=\"", "bpmnElement=\"bpmn:");
        assert_eq!(code(&prefixed), "ok");
    }

    #[test]
    fn expanded_sub_process_contents_must_be_drawn() {
        let sub = MINIMAL
            .replacen("<bpmn:task id=\"Task_1\" name=\"Review request\">", "<bpmn:subProcess id=\"Task_1\">", 1)
            .replacen(
                "<bpmn:outgoing>Flow_2</bpmn:outgoing>\n    </bpmn:task>",
                "<bpmn:outgoing>Flow_2</bpmn:outgoing>\n      <bpmn:task id=\"Inner_1\" />\n    </bpmn:subProcess>",
                1,
            );
        assert_eq!(code(&sub), "ok", "collapsed: contents out of scope");
        let expanded = sub.replacen(
            "<bpmndi:BPMNShape id=\"Task_1_di\" bpmnElement=\"Task_1\">",
            "<bpmndi:BPMNShape id=\"Task_1_di\" bpmnElement=\"Task_1\" isExpanded=\"true\">",
            1,
        );
        assert_eq!(
            code(&expanded),
            "di_missing",
            "expanded: Inner_1 needs a shape"
        );
        let drawn = expanded.replacen(
            "</bpmndi:BPMNPlane>",
            "<bpmndi:BPMNShape id=\"Inner_1_di\" bpmnElement=\"Inner_1\"><dc:Bounds x=\"1\" y=\"1\" width=\"1\" height=\"1\" /></bpmndi:BPMNShape></bpmndi:BPMNPlane>",
            1,
        );
        assert_eq!(code(&drawn), "ok");
        let collapsed_but_drawn = drawn.replacen(" isExpanded=\"true\"", "", 1);
        assert_eq!(
            code(&collapsed_but_drawn),
            "di_wrong_type",
            "collapsed contents are out of scope"
        );
    }

    #[test]
    fn several_processes_without_a_collaboration_are_unsupported() {
        let two = MINIMAL.replacen(
            "<bpmndi:BPMNDiagram",
            "<bpmn:process id=\"Process_2\" /><bpmndi:BPMNDiagram",
            1,
        );
        assert_eq!(code(&two), "di_unsupported_plane");
        let none = "<bpmn:definitions xmlns:bpmn=\"http://www.omg.org/spec/BPMN/20100524/MODEL\" xmlns:bpmndi=\"http://www.omg.org/spec/BPMN/20100524/DI\"><bpmndi:BPMNDiagram><bpmndi:BPMNPlane bpmnElement=\"x\"/></bpmndi:BPMNDiagram></bpmn:definitions>";
        assert_eq!(code(none), "di_unsupported_plane");
    }
}
