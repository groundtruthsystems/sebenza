//! UML activity and deployment diagrams, which Mermaid has no form for: they
//! are flowcharts whose labels start with `«type»`.

use super::flowchart::{self, Flowchart, Node, Said};
use super::rules::{
    MAX_LABEL, MAX_TEXT, decode, has_line_end, is_line, is_stereotype, read_element, trim,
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
    /// Per source line, what it says without its spelling. A line that adds
    /// nothing to the fields above starts with `extra`.
    #[serde(skip)]
    pub statements: Vec<String>,
}

impl UmlDoc {
    pub fn element(&self, id: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.id == id)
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
    let statements = statements(&chart, &connections);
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

/// What each line says, so two texts can be compared without their spelling.
fn statements(chart: &Flowchart, connections: &[Connection]) -> Vec<String> {
    let mut declared = std::collections::HashSet::new();
    let ids: std::collections::HashSet<&str> = chart.nodes.iter().map(|n| n.id.as_str()).collect();
    let mut line = |said: &Vec<Said>| {
        let has_edge = said.iter().any(|s| matches!(s, Said::Edge(_)));
        let parts = said.iter().filter_map(|s| match s {
            Said::Header => Some("header".to_string()),
            Said::End(id) => Some(format!("end {id}")),
            Said::Meta(key) => Some(match key.strip_prefix("element ") {
                Some(id) if !ids.contains(id) => format!("extra {key}"),
                _ => key.clone(),
            }),
            Said::Edge(at) => {
                let Connection {
                    source,
                    target,
                    rel,
                    ..
                } = &connections[*at];
                Some(format!("connect {source} {rel} {target}"))
            }
            Said::Node { id, declared: true } => Some(match declared.insert(id.clone()) {
                true => format!("declare {id}"),
                false => format!("extra declare {id}"),
            }),
            Said::Node { id, .. } => (!has_edge).then(|| format!("extra mention {id}")),
        });
        parts.collect::<Vec<_>>().join("; ")
    };
    chart.lines.iter().map(&mut line).collect()
}
