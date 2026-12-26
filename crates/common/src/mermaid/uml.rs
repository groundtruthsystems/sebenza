//! UML activity and deployment diagrams, which Mermaid has no form for: they
//! are flowcharts whose labels start with `«type»`.

use super::flowchart::{self, Flowchart, Node, Said};
use super::rules::{
    MAX_LABEL, MAX_TEXT, decode, has_line_end, is_line, is_stereotype, read_element, trim, word,
};
use serde::Serialize;
use std::collections::HashMap;
use std::ops::Range;

/// How an unnamed decision is written, since Mermaid refuses an empty one.
const UNNAMED: &str = "#32;";
const FORMAT: &str = "1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UmlKind {
    Activity,
    Deployment,
}

impl UmlKind {
    pub fn as_str(self) -> &'static str {
        match self {
            UmlKind::Activity => "activity",
            UmlKind::Deployment => "deployment",
        }
    }

    /// Each element type and the flowchart shape it is written as.
    fn shapes(self) -> &'static [(&'static str, &'static str)] {
        match self {
            UmlKind::Activity => &[
                ("swimlane", "subgraph"),
                ("action", "rounded"),
                ("object", "process"),
                ("send", "process"),
                ("receive", "process"),
                ("initial", "circle"),
                ("final", "circle"),
                ("flow-final", "circle"),
                ("decision", "decision"),
                ("merge", "decision"),
                ("fork", "process"),
                ("join", "process"),
                ("note", "process"),
            ],
            UmlKind::Deployment => &[
                ("node", "subgraph"),
                ("device", "subgraph"),
                ("environment", "subgraph"),
                ("artifact", "process"),
                ("component", "process"),
                ("database", "database"),
                ("interface", "process"),
                ("note", "process"),
            ],
        }
    }

    /// Each connection type, its edge token and the `«tag»` starting its
    /// label. A note link has no label at all.
    fn rels(self) -> &'static [(&'static str, &'static str, Option<&'static str>)] {
        match self {
            UmlKind::Activity => &[
                ("control", "arrow", None),
                ("object", "dotted", Some("«object»")),
                ("anchor", "dottedOpen", None),
            ],
            UmlKind::Deployment => &[
                ("path", "open", None),
                ("deploy", "dotted", Some("«deploy»")),
                ("use", "dotted", Some("«use»")),
                ("anchor", "dottedOpen", None),
            ],
        }
    }

    fn can_contain(self, parent: &str, child: &str) -> bool {
        let is_group = |shape: &str| {
            let mut shapes = self.shapes().iter();
            shapes.any(|(name, form)| *name == shape && *form == "subgraph")
        };
        is_group(parent) && !(self == UmlKind::Activity && child == "swimlane")
    }
}

/// The library component an element was placed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub id: String,
    pub values_revision: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Element {
    pub id: String,
    /// Its UML type, such as `action`.
    pub shape: &'static str,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stereotype: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// `key: value` lines.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<Link>,
    /// `x, y`, and for a sized element `width, height`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<Vec<f64>>,
    /// The quoted label in the source.
    #[serde(skip)]
    pub label_span: Range<usize>,
    /// The JSON of its `element` line in the source.
    #[serde(skip)]
    pub details_span: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub source: String,
    pub target: String,
    /// Its UML type, such as `control`.
    pub rel: &'static str,
    pub label: String,
}

/// A UML diagram the canvas can open and save without loss.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UmlDoc {
    pub kind: UmlKind,
    pub direction: &'static str,
    pub elements: Vec<Element>,
    pub connections: Vec<Connection>,
    /// Per source line, what it says without its spelling.
    #[serde(skip)]
    pub statements: Vec<Vec<String>>,
}

impl UmlDoc {
    pub fn element(&self, id: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.id == id)
    }

    /// The statements that say everything in this diagram once. What
    /// [`Self::statements`] has more or less of is not part of the diagram.
    pub fn plain_statements(&self) -> Vec<String> {
        let mut out = vec![
            format!("direction {}", self.direction),
            format!("kind {}", self.kind.as_str()),
            format!("format {FORMAT}"),
        ];
        for e in &self.elements {
            out.push(say_element(e));
            if self.kind.can_contain(e.shape, "note") {
                out.push(format!("end {}", e.id));
            }
            if e.details_span.is_some() {
                out.push(say_details(&e.id, &e.properties, e.component.as_ref()));
            }
        }
        out.extend(self.connections.iter().map(|c| say_connection(c, None)));
        let placed = self.elements.iter();
        let mut placed = placed
            .filter_map(|e| Some((e.id.as_str(), e.position.as_ref()?)))
            .peekable();
        if placed.peek().is_some() {
            out.push(say_layout(placed));
        }
        out
    }
}

/// Read a UML diagram of `kind`, or `None` if it holds anything the canvas
/// would lose.
pub fn read_uml(kind: UmlKind, src: &str) -> Option<UmlDoc> {
    let chart = flowchart::read(src)?;
    let meta = &chart.meta;
    let format = meta.format.as_deref().unwrap_or(FORMAT);
    let readable = meta.kind.as_deref() == Some(kind.as_str())
        && format == FORMAT
        && !meta.layout_damaged
        && matches!(chart.direction, "TB" | "LR");
    if !readable {
        return None;
    }
    let mut details = HashMap::new();
    for (id, json, span) in &meta.elements {
        details.insert(id.as_str(), (read_element(json)?, span.clone()));
    }
    let mut elements = Vec::new();
    for node in &chart.nodes {
        let mut element = read_node(kind, node)?;
        if let Some(((properties, component), span)) = details.remove(node.id.as_str()) {
            element.properties = properties;
            element.component = component;
            element.details_span = Some(span);
        }
        let position = meta.layout.as_ref().and_then(|l| l.get(&node.id));
        element.position = position.map(|p| p[..if p.len() >= 4 { 4 } else { 2 }].to_vec());
        elements.push(element);
    }
    let connections = chart
        .edges
        .iter()
        .map(|edge| read_edge(kind, edge))
        .collect::<Option<Vec<_>>>()?;
    let shapes: HashMap<&str, &str> = elements.iter().map(|e| (e.id.as_str(), e.shape)).collect();
    let contained = elements.iter().all(|e| {
        let parent = e.parent.as_deref().map(|p| shapes.get(p).copied());
        parent.is_none_or(|p| kind.can_contain(p.unwrap_or_default(), e.shape))
    });
    let statements = statements(kind, &chart, &connections);
    contained.then_some(UmlDoc {
        kind,
        direction: chart.direction,
        elements,
        connections,
        statements,
    })
}

fn read_node(kind: UmlKind, node: &Node) -> Option<Element> {
    let (shape, stereotype, label) = match node.shape {
        "decision" if !node.label.starts_with('«') => {
            let label = match node.label.as_str() {
                UNNAMED => String::new(),
                label => decode(label),
            };
            ("decision", None, label)
        }
        _ => match read_typed_label(&node.label)? {
            ("decision", ..) => return None,
            typed => typed,
        },
    };
    let (shape, form) = kind.shapes().iter().find(|(name, _)| *name == shape)?;
    let max = if *shape == "note" {
        MAX_TEXT
    } else {
        MAX_LABEL
    };
    let valid = *form == node.shape
        && is_line(&label, max)
        && stereotype.as_deref().is_none_or(is_stereotype);
    valid.then_some(Element {
        id: node.id.clone(),
        shape,
        label,
        stereotype,
        parent: node.parent.clone(),
        properties: Vec::new(),
        component: None,
        position: None,
        label_span: node.label_span.clone()?,
        details_span: None,
    })
}

/// Split `«type, stereotype» name`.
fn read_typed_label(label: &str) -> Option<(&str, Option<String>, String)> {
    let (words, rest) = label.strip_prefix('«')?.split_once('»')?;
    if words.contains('«') || has_line_end(rest) {
        return None;
    }
    let name = match rest {
        "" => "",
        rest => rest.strip_prefix(' ')?,
    };
    let mut words = words.split(',').map(trim);
    let shape = words.next()?;
    let stereotype = words.next();
    if stereotype == Some("") || words.next().is_some() {
        return None;
    }
    Some((shape, stereotype.map(decode), decode(name)))
}

fn read_edge(kind: UmlKind, edge: &flowchart::Edge) -> Option<Connection> {
    let (rel, label) = kind.rels().iter().find_map(|(rel, token, tag)| {
        let label = match tag {
            _ if *token != edge.token => return None,
            None => edge.label.as_str(),
            Some(tag) => match edge.label.strip_prefix(tag)? {
                "" => "",
                rest => rest.strip_prefix(' ')?,
            },
        };
        Some((*rel, decode(label)))
    })?;
    let fits = match rel {
        "anchor" => label.is_empty(),
        _ => is_line(&label, MAX_TEXT),
    };
    fits.then(|| Connection {
        source: edge.source.clone(),
        target: edge.target.clone(),
        rel,
        label,
    })
}

/// What each line says, in terms of the diagram rather than its spelling.
fn statements(kind: UmlKind, chart: &Flowchart, connections: &[Connection]) -> Vec<Vec<String>> {
    let say = |said: &Said| match said {
        Said::Header => format!("direction {}", chart.direction),
        Said::End(id) => format!("end {id}"),
        Said::Meta(key, value) => say_meta(key, value),
        Said::Edge(at, group) => say_connection(&connections[*at], group.as_deref()),
        Said::Node(node) => match read_node(kind, node) {
            Some(element) => say_element(&element),
            None => format!("mention {} {:?} in {:?}", node.id, node.label, node.parent),
        },
    };
    let line = |line: &Vec<Said>| {
        let has_edge = line.iter().any(|s| matches!(s, Said::Edge(..)));
        // An edge already names the nodes it only mentions.
        let named = |s: &&Said| !(has_edge && matches!(s, Said::Node(n) if n.label_span.is_none()));
        line.iter().filter(named).map(say).collect()
    };
    chart.lines.iter().map(line).collect()
}

fn say_element(e: &Element) -> String {
    let Element { id, shape, .. } = e;
    let (label, stereotype, parent) = (&e.label, &e.stereotype, &e.parent);
    format!("element {id} {shape} {label:?} {stereotype:?} in {parent:?}")
}

fn say_connection(c: &Connection, group: Option<&str>) -> String {
    let (source, rel, target, label) = (&c.source, c.rel, &c.target, &c.label);
    format!("connect {source} {rel} {target} {label:?} in {group:?}")
}

fn say_details(id: &str, properties: &[String], link: Option<&Link>) -> String {
    let mut properties = properties.to_vec();
    properties.sort();
    format!("details {id} {properties:?} {link:?}")
}

fn say_layout<'a>(positions: impl Iterator<Item = (&'a str, &'a Vec<f64>)>) -> String {
    let mut positions: Vec<_> = positions.collect();
    positions.sort_by_key(|(id, _)| *id);
    format!("layout {positions:?}")
}

fn say_meta(key: &str, value: &str) -> String {
    match key {
        "layout" => {
            let layout = flowchart::read_layout(value, &mut false);
            say_layout(layout.iter().map(|(id, p)| (id.as_str(), p)))
        }
        "element" => {
            let details = word(value).and_then(|(id, json)| Some((id, read_element(json)?)));
            match details {
                Some((id, (properties, link))) => say_details(id, &properties, link.as_ref()),
                None => format!("details {value}"),
            }
        }
        _ => format!("{key} {}", trim(value)),
    }
}
