//! Whether a layout can be seen, and writing one from positions.
//!
//! The plane rules ([`super::plane`]) only ask that a layout exists. A
//! proposed diagram must also draw every element where the operator can see
//! it belongs: inside its lane, pool or sub-process, at a real size.

use super::plane::{
    BPMNDI, CONTAINER_KINDS, DC, DI, EDGE_KINDS, MODEL, SHAPE_KINDS, is, local, model_kind,
};
use super::{Rejection, prepass};
use roxmltree::{Document, Node};
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Farthest from the origin anything may be drawn.
const MAX_COORDINATE: f64 = 1_000_000.0;
/// How far a lane may reach past its pool, for rounded coordinates.
const TOLERANCE: f64 = 1.0;
/// Kinds that need no shape of their own, or are drawn through a reference.
const OPTIONAL_KINDS: &[&str] = &["dataObject", "dataInput", "dataOutput"];

/// Where the page's auto-layout put each element of a diagram.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Positions {
    pub shapes: Vec<ShapePosition>,
    pub edges: Vec<EdgePosition>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShapePosition {
    pub element_id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Sub-processes only: whether its contents are drawn inside it.
    #[serde(default)]
    pub expanded: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EdgePosition {
    pub element_id: String,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy)]
struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Bounds {
    /// The `dc:Bounds` of `di`, if every number is usable.
    fn of(di: &Node<'_, '_>) -> Option<Bounds> {
        let node = di.children().find(|c| is(c, DC, "Bounds"))?;
        let number = |name: &str| coordinate(node.attribute(name)?);
        let bounds = Bounds {
            x: number("x")?,
            y: number("y")?,
            width: number("width")?,
            height: number("height")?,
        };
        (bounds.width > 0.0 && bounds.height > 0.0).then_some(bounds)
    }

    fn holds(&self, inner: &Bounds) -> bool {
        inner.x >= self.x - TOLERANCE
            && inner.y >= self.y - TOLERANCE
            && inner.x + inner.width <= self.x + self.width + TOLERANCE
            && inner.y + inner.height <= self.y + self.height + TOLERANCE
    }

    /// Whether the middle of `inner` is inside, which is how the editor
    /// decides what lane an element is in.
    fn holds_middle(&self, inner: &Bounds) -> bool {
        let (x, y) = (inner.x + inner.width / 2.0, inner.y + inner.height / 2.0);
        (self.x..=self.x + self.width).contains(&x) && (self.y..=self.y + self.height).contains(&y)
    }
}

fn coordinate(text: &str) -> Option<f64> {
    let number: f64 = text.trim().parse().ok()?;
    (number.is_finite() && number.abs() <= MAX_COORDINATE).then_some(number)
}

/// True when `xml` parses and has a layout.
pub fn has_layout(xml: &str) -> bool {
    prepass::parse(xml).is_ok_and(|doc| doc.descendants().any(|n| is(&n, BPMNDI, "BPMNDiagram")))
}

/// Every way the layout of `xml`, which passed validation, hides or misplaces
/// an element. Each is one sentence, stable for the same problem.
pub fn layout_problems(xml: &str) -> Result<BTreeSet<String>, Rejection> {
    let doc = prepass::parse(xml)?;
    let mut layout = Layout::of(&doc);
    layout.check_drawn(&doc);
    layout.check_places(&doc);
    Ok(layout.problems)
}

struct Layout<'a> {
    shapes: HashMap<&'a str, Bounds>,
    /// How often each element is drawn.
    drawn: HashMap<&'a str, usize>,
    expanded: HashSet<&'a str>,
    problems: BTreeSet<String>,
}

impl<'a> Layout<'a> {
    fn of(doc: &'a Document<'_>) -> Layout<'a> {
        let mut layout = Layout {
            shapes: HashMap::new(),
            drawn: HashMap::new(),
            expanded: HashSet::new(),
            problems: BTreeSet::new(),
        };
        for di in doc.descendants() {
            let Some(id) = di.attribute("bpmnElement").map(local) else {
                continue;
            };
            if is(&di, BPMNDI, "BPMNShape") {
                match Bounds::of(&di) {
                    Some(bounds) => {
                        layout.shapes.insert(id, bounds);
                    }
                    None => layout.problem(format!("{id:?} has no usable size or position")),
                }
                if di.attribute("isExpanded") == Some("true") {
                    layout.expanded.insert(id);
                }
            } else if is(&di, BPMNDI, "BPMNEdge") {
                let point = |n: &Node<'_, '_>| {
                    let at = |name: &str| n.attribute(name).and_then(coordinate);
                    at("x").is_some() && at("y").is_some()
                };
                if !di
                    .children()
                    .filter(|c| is(c, DI, "waypoint"))
                    .all(|n| point(&n))
                {
                    layout.problem(format!("the line {id:?} has an unusable point"));
                }
            } else {
                continue;
            }
            *layout.drawn.entry(id).or_default() += 1;
        }
        layout
    }

    fn problem(&mut self, text: String) {
        self.problems.insert(text);
    }

    /// Every element that is not inside a collapsed sub-process is drawn once.
    fn check_drawn(&mut self, doc: &Document<'_>) {
        for node in doc.descendants() {
            let Some(kind) = model_kind(&node) else {
                continue;
            };
            let drawable = (SHAPE_KINDS.contains(&kind) && !OPTIONAL_KINDS.contains(&kind))
                || matches!(kind, "sequenceFlow" | "messageFlow" | "association");
            let hidden = node.ancestors().skip(1).any(|a| {
                model_kind(&a).is_some_and(|k| CONTAINER_KINDS.contains(&k))
                    && !a
                        .attribute("id")
                        .is_some_and(|id| self.expanded.contains(id))
            });
            if !drawable || hidden {
                continue;
            }
            let id = node.attribute("id").unwrap_or("?");
            match self.drawn.get(id).copied().unwrap_or(0) {
                1 => {}
                0 => self.problem(format!("the {kind} {id:?} is not drawn")),
                _ => self.problem(format!("the {kind} {id:?} is drawn more than once")),
            }
        }
    }

    fn check_places(&mut self, doc: &Document<'_>) {
        let pools: HashMap<&str, &str> = doc
            .descendants()
            .filter(|n| is(n, MODEL, "participant"))
            .filter_map(|n| Some((local(n.attribute("processRef")?), n.attribute("id")?)))
            .collect();
        for node in doc.descendants() {
            let (Some(kind), Some(id)) = (model_kind(&node), node.attribute("id")) else {
                continue;
            };
            let home = home_of(&node, &pools);
            if kind == "lane" {
                self.check_inside(kind, id, home, Bounds::holds);
                for reference in node.children().filter(|n| is(n, MODEL, "flowNodeRef")) {
                    let member = local(reference.text().unwrap_or("").trim());
                    self.check_inside("element", member, Some(id), Bounds::holds_middle);
                }
            } else if SHAPE_KINDS.contains(&kind) && kind != "participant" {
                self.check_inside(kind, id, home, Bounds::holds_middle);
            }
        }
    }

    fn check_inside(
        &mut self,
        kind: &str,
        id: &str,
        home: Option<&str>,
        fits: fn(&Bounds, &Bounds) -> bool,
    ) {
        let Some(home) = home else { return };
        if let (Some(inner), Some(outer)) = (self.shapes.get(id), self.shapes.get(home))
            && !fits(outer, inner)
        {
            self.problem(format!("the {kind} {id:?} is drawn outside {home:?}"));
        }
    }
}

/// The nearest lane, sub-process or pool that contains `node` in the model.
fn home_of<'a>(node: &Node<'a, '_>, pools: &HashMap<&'a str, &'a str>) -> Option<&'a str> {
    node.ancestors()
        .skip(1)
        .find_map(|a| match model_kind(&a)? {
            "process" => pools.get(a.attribute("id")?).copied(),
            kind if kind == "lane" || CONTAINER_KINDS.contains(&kind) => a.attribute("id"),
            _ => None,
        })
}

/// `xml`, which has no layout, with one made from `positions`. Nothing else in
/// it changes. The caller validates the result, which finds anything missing.
pub fn write_layout(xml: &str, positions: &Positions) -> Result<String, String> {
    let doc = prepass::parse(xml).map_err(|e| e.to_string())?;
    let kinds: HashMap<&str, &str> = doc
        .descendants()
        .filter_map(|n| Some((n.attribute("id")?, model_kind(&n)?)))
        .collect();
    let process = doc.descendants().find(|n| is(n, MODEL, "process"));
    let process = process
        .and_then(|p| p.attribute("id"))
        .ok_or("the diagram has no process")?;
    let mut writer = LayoutWriter {
        used: doc
            .descendants()
            .filter_map(|n| n.attribute("id"))
            .collect(),
        kinds,
        out: String::new(),
    };
    writer.write(process, positions)?;
    let written = writer.out;

    let root = doc.root_element();
    let later = root.children().find(|n| is(n, MODEL, "relationship"));
    // Offsets are into the text after any byte order mark.
    let skipped = xml.len() - prepass::without_bom(xml).len();
    let at = match later {
        Some(node) => node.range().start,
        None => {
            let body = &prepass::without_bom(xml)[..root.range().end];
            body.rfind("</").ok_or("the diagram is empty")?
        }
    };
    let (before, after) = xml.split_at(at + skipped);
    Ok(format!("{before}{written}{after}"))
}

struct LayoutWriter<'a> {
    used: HashSet<&'a str>,
    kinds: HashMap<&'a str, &'a str>,
    out: String,
}

impl LayoutWriter<'_> {
    /// An id nothing in the diagram has.
    fn id(&self, base: &str) -> String {
        let mut id = base.to_string();
        while self.used.contains(id.as_str()) {
            id.push('_');
        }
        id
    }

    fn write(&mut self, process: &str, positions: &Positions) -> Result<(), String> {
        let (diagram, plane) = (self.id("BPMNDiagram_1"), self.id("BPMNPlane_1"));
        self.out = format!(
            "  <bpmndi:BPMNDiagram xmlns:bpmndi=\"{BPMNDI}\" xmlns:dc=\"{DC}\" xmlns:di=\"{DI}\" \
             id=\"{diagram}\">\n    <bpmndi:BPMNPlane id=\"{plane}\" bpmnElement=\"{process}\">\n"
        );
        for shape in &positions.shapes {
            self.shape(shape)?;
        }
        for edge in &positions.edges {
            self.edge(edge)?;
        }
        self.out
            .push_str("    </bpmndi:BPMNPlane>\n  </bpmndi:BPMNDiagram>\n");
        Ok(())
    }

    /// The kind of `id`, which must be an element of the diagram: ids from
    /// the page are only ever written after they are found there.
    fn kind(&self, id: &str, allowed: &[&str]) -> Result<&str, String> {
        self.kinds
            .get(id)
            .copied()
            .filter(|kind| allowed.contains(kind))
            .ok_or_else(|| "a position is for something the diagram does not draw".to_string())
    }

    fn shape(&mut self, shape: &ShapePosition) -> Result<(), String> {
        let id = &shape.element_id;
        let kind = self.kind(id, SHAPE_KINDS)?;
        let expanded = match shape.expanded {
            Some(expanded) if CONTAINER_KINDS.contains(&kind) => {
                format!(" isExpanded=\"{expanded}\"")
            }
            _ => String::new(),
        };
        let [x, y, width, height] = usable([shape.x, shape.y, shape.width, shape.height])?;
        let di = self.id(&format!("{id}_di"));
        self.out.push_str(&format!(
            "      <bpmndi:BPMNShape id=\"{di}\" bpmnElement=\"{id}\"{expanded}>\n        \
             <dc:Bounds x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" />\n      \
             </bpmndi:BPMNShape>\n"
        ));
        Ok(())
    }

    fn edge(&mut self, edge: &EdgePosition) -> Result<(), String> {
        let id = &edge.element_id;
        self.kind(id, EDGE_KINDS)?;
        let di = self.id(&format!("{id}_di"));
        self.out.push_str(&format!(
            "      <bpmndi:BPMNEdge id=\"{di}\" bpmnElement=\"{id}\">\n"
        ));
        for point in &edge.points {
            let [x, y] = usable([point.x, point.y])?;
            self.out
                .push_str(&format!("        <di:waypoint x=\"{x}\" y=\"{y}\" />\n"));
        }
        self.out.push_str("      </bpmndi:BPMNEdge>\n");
        Ok(())
    }
}

fn usable<const N: usize>(numbers: [f64; N]) -> Result<[f64; N], String> {
    let fits = |n: &f64| n.is_finite() && n.abs() <= MAX_COORDINATE;
    match numbers.iter().all(fits) {
        true => Ok(numbers),
        false => Err("a position is not a usable number".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BpmnValidator, ScanMode};
    use super::*;

    const MINIMAL: &str = include_str!("../../tests/fixtures/bpmn/minimal.bpmn");
    const POOLED: &str = include_str!("../../tests/fixtures/bpmn/fr02_complete.bpmn");

    fn without_layout(xml: &str) -> String {
        let (start, end) = (
            xml.find("  <bpmndi:BPMNDiagram").unwrap(),
            xml.find("</bpmn:definitions>").unwrap(),
        );
        format!("{}{}", &xml[..start], &xml[end..])
    }

    fn valid(xml: &str) -> Result<(), String> {
        let validator = BpmnValidator::shared().unwrap();
        let result = validator.validate(xml, ScanMode::Report);
        result.map(|_| ()).map_err(|e| e.code().to_string())
    }

    fn model(xml: &str) -> Result<(), &'static str> {
        let validator = BpmnValidator::shared().unwrap();
        let result = validator.validate_model(xml, ScanMode::Report);
        result.map(|_| ()).map_err(|e| e.code())
    }

    /// The one problem `from` becoming `to` causes.
    fn problem(from: &str, to: &str) -> String {
        assert_eq!(POOLED.matches(from).count(), 1, "{from}");
        let problems = layout_problems(&POOLED.replace(from, to)).unwrap();
        assert_eq!(problems.len(), 1, "{problems:?}");
        problems.into_iter().next().unwrap()
    }

    // TS-11: pools and lanes, one broken rule each.
    #[test]
    fn ts11_a_layout_that_hides_or_misplaces_an_element_is_reported() {
        assert_eq!(layout_problems(MINIMAL).unwrap(), BTreeSet::new());
        assert_eq!(layout_problems(POOLED).unwrap(), BTreeSet::new());
        let task = r#"<dc:Bounds x="260" y="120" width="100" height="80" />"#;
        for (to, expected) in [
            (
                r#"<dc:Bounds x="260" y="300" width="100" height="80" />"#,
                r#"the element "Task_A" is drawn outside "Lane_A""#,
            ),
            (
                r#"<dc:Bounds x="260" y="120" width="0" height="80" />"#,
                r#""Task_A" has no usable size or position"#,
            ),
            (
                r#"<dc:Bounds x="260" y="120" width="-9" height="80" />"#,
                r#""Task_A" has no usable size or position"#,
            ),
            (
                r#"<dc:Bounds x="INF" y="120" width="100" height="80" />"#,
                r#""Task_A" has no usable size or position"#,
            ),
            (
                r#"<dc:Bounds x="9e9" y="120" width="100" height="80" />"#,
                r#""Task_A" has no usable size or position"#,
            ),
        ] {
            assert_eq!(problem(task, to), expected);
        }
        assert_eq!(
            problem(
                r#"x="150" y="260" width="870" height="200""#,
                r#"x="150" y="260" width="870" height="250""#
            ),
            r#"the lane "Lane_B" is drawn outside "Pool_1""#
        );
        assert_eq!(
            problem(
                r#"<di:waypoint x="218" y="160" />"#,
                r#"<di:waypoint x="NaN" y="160" />"#
            ),
            r#"the line "F1" has an unusable point"#
        );
    }

    #[test]
    fn ts11_elements_the_plane_rules_let_go_undrawn_are_reported() {
        let call = POOLED.replace("bpmn:task id=\"Task_A\"", "bpmn:callActivity id=\"Task_A\"");
        let call = call.replacen("</bpmn:task>", "</bpmn:callActivity>", 1);
        let start = call
            .find("      <bpmndi:BPMNShape id=\"Task_A_di\"")
            .unwrap();
        let end = start + call[start..].find("</bpmndi:BPMNShape>\n").unwrap() + 20;
        let undrawn = format!("{}{}", &call[..start], &call[end..]);
        assert_eq!(valid(&undrawn), Ok(()));
        assert_eq!(
            layout_problems(&undrawn).unwrap(),
            BTreeSet::from([r#"the callActivity "Task_A" is not drawn"#.to_string()])
        );
    }

    // An element without a lane belongs in its pool.
    #[test]
    fn ts11_an_element_outside_its_pool_is_reported() {
        let loose = POOLED.replace("        <bpmn:flowNodeRef>Task_A</bpmn:flowNodeRef>\n", "");
        let moved = loose.replace(
            r#"x="260" y="120" width="100""#,
            r#"x="260" y="900" width="100""#,
        );
        assert_eq!(layout_problems(&loose).unwrap(), BTreeSet::new());
        assert_eq!(
            layout_problems(&moved).unwrap(),
            BTreeSet::from([r#"the task "Task_A" is drawn outside "Pool_1""#.to_string()])
        );
    }

    #[test]
    fn a_simple_diagram_may_leave_its_layout_for_later() {
        let bare = without_layout(MINIMAL);
        assert!(has_layout(MINIMAL) && !has_layout(&bare));
        assert_eq!(model(&bare), Ok(()));
        assert_eq!(valid(&bare), Err("di_missing".into()));
        assert_eq!(model(MINIMAL), Err("di_unsupported_plane"));
        assert_eq!(model(&without_layout(POOLED)), Err("di_missing"));
        let dangling = bare.replace("targetRef=\"End_1\"", "targetRef=\"Nope\"");
        assert_eq!(model(&dangling), Err("di_dangling"));
        assert_eq!(
            model(&bare.replace("name=\"Done\"", "nme=\"Done\"")),
            Err("schema_invalid")
        );
    }

    fn positions() -> Positions {
        serde_json::from_value(serde_json::json!({
            "shapes": [
                {"elementId": "Start_1", "x": 0, "y": 22, "width": 36, "height": 36},
                {"elementId": "Task_1", "x": 90.5, "y": 0, "width": 100, "height": 80, "expanded": null},
                {"elementId": "End_1", "x": 240, "y": 22, "width": 36, "height": 36, "expanded": true},
            ],
            "edges": [
                {"elementId": "Flow_1", "points": [{"x": 36, "y": 40}, {"x": 90.5, "y": 40}]},
                {"elementId": "Flow_2", "points": [{"x": 190.5, "y": 40}, {"x": 240, "y": 40}]},
            ],
        }))
        .unwrap()
    }

    // TS-13: the layout is added and the model stays as it was.
    #[test]
    fn ts13_positions_become_a_layout_and_the_model_is_untouched() {
        for bare in [
            without_layout(MINIMAL),
            format!("\u{feff}{}", without_layout(MINIMAL)),
            without_layout(MINIMAL)
                .replace("id=\"End_1\"", "id=\"Task_1_di\"")
                .replace("\"End_1\"", "\"Task_1_di\""),
        ] {
            let mut positions = positions();
            if bare.contains("Task_1_di") {
                positions.shapes[2].element_id = "Task_1_di".into();
            }
            let written = write_layout(&bare, &positions).unwrap();
            assert_eq!(valid(&written), Ok(()), "{written}");
            assert_eq!(layout_problems(&written).unwrap(), BTreeSet::new());
            let at = written.find("  <bpmndi:BPMNDiagram").unwrap();
            let end = written.find("</bpmndi:BPMNDiagram>\n").unwrap() + 22;
            assert_eq!(format!("{}{}", &written[..at], &written[end..]), bare);
            assert!(!written.contains("isExpanded"), "only for sub-processes");
        }
    }

    #[test]
    fn ts13_bad_positions_never_become_a_valid_layout() {
        let bare = without_layout(MINIMAL);
        let with = |change: fn(&mut Positions)| {
            let mut p = positions();
            change(&mut p);
            write_layout(&bare, &p).and_then(|xml| valid(&xml))
        };
        let not_drawn = "a position is for something the diagram does not draw";
        assert_eq!(with(|_| ()), Ok(()));
        assert_eq!(
            with(|p| p.shapes[0].element_id = "x\"/><evil".into()),
            Err(not_drawn.into())
        );
        assert_eq!(
            with(|p| p.shapes[0].element_id = "Flow_1".into()),
            Err(not_drawn.into())
        );
        assert_eq!(
            with(|p| p.edges[0].element_id = "Task_1".into()),
            Err(not_drawn.into())
        );
        assert_eq!(
            with(|p| p.shapes[0].x = f64::NAN),
            Err("a position is not a usable number".into())
        );
        assert_eq!(with(|p| p.shapes.truncate(2)), Err("di_missing".into()));
        assert!(with(|p| p.edges[0].points.truncate(1)).is_err());
        assert!(with(|p| p.shapes[1] = p.shapes[0].clone()).is_err());
        let hidden = |p: &mut Positions| p.shapes[1].width = 0.0;
        let mut p = positions();
        hidden(&mut p);
        let written = write_layout(&bare, &p).unwrap();
        assert_eq!(layout_problems(&written).unwrap().len(), 1);
        assert!(
            serde_json::from_str::<Positions>(r#"{"shapes":[],"edges":[],"xml":"x"}"#).is_err()
        );
    }
}
