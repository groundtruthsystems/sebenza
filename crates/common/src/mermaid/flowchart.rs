//! The flowchart grammar the canvas understands, with where each label is.

use super::rules::{has_line_end, is_space, trim, trim_start, word};
use serde_json::Value;
use std::collections::HashMap;
use std::ops::Range;

/// Each shape's brackets, longest opener first so `([` is not read as `(`.
const SHAPES: [(&str, &str, &str); 7] = [
    ("terminal", "([", "])"),
    ("io", "[/", "/]"),
    ("database", "[(", ")]"),
    ("circle", "((", "))"),
    ("process", "[", "]"),
    ("rounded", "(", ")"),
    ("decision", "{", "}"),
];
const TOKENS: [(&str, &str); 5] = [
    ("-->", "arrow"),
    ("---", "open"),
    ("-.->", "dotted"),
    ("-.-", "dottedOpen"),
    ("==>", "thick"),
];

/// A node as the flowchart declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: String,
    pub shape: &'static str,
    pub label: String,
    /// The label in the source, with its quotes; `None` if it was only
    /// mentioned.
    pub label_span: Option<Range<usize>>,
    pub parent: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub source: String,
    pub target: String,
    pub token: &'static str,
    pub label: String,
}

/// The `%% sebenza:` lines.
#[derive(Debug, Default)]
pub struct Meta {
    pub kind: Option<String>,
    pub format: Option<String>,
    pub layout: Option<HashMap<String, Vec<f64>>>,
    pub layout_damaged: bool,
    /// Each `element` line's id, JSON and the range of its JSON, in order.
    pub elements: Vec<(String, String, Range<usize>)>,
}

#[derive(Debug)]
pub struct Flowchart {
    pub direction: &'static str,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub meta: Meta,
    /// Per source line, what it says once spelling and spacing are removed.
    pub lines: Vec<Vec<Said>>,
}

/// One thing a line says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Header,
    /// A `sebenza:` line: its key and value.
    Meta(String, String),
    /// A node as this line has it, in the group the line is in. Without a
    /// label span the line only mentions it.
    Node(Node),
    /// The edge at this index, and the group its line is in.
    Edge(usize, Option<String>),
    End(String),
}

/// Reads one source, remembering the nodes seen so far.
struct Reader<'a> {
    src: &'a str,
    out: Flowchart,
    index: HashMap<String, usize>,
    scope: Vec<String>,
}

/// Read `src`, or `None` if it uses anything the canvas cannot keep.
pub fn read(src: &str) -> Option<Flowchart> {
    let mut lines = src.split('\n').map(statement);
    let mut said = Vec::new();
    let head = loop {
        match lines.next()? {
            "" => said.push(Vec::new()),
            line => break line,
        }
    };
    said.push(vec![Said::Header]);
    let mut reader = Reader {
        src,
        out: Flowchart {
            direction: direction(head)?,
            nodes: Vec::new(),
            edges: Vec::new(),
            meta: Meta::default(),
            lines: said,
        },
        index: HashMap::new(),
        scope: Vec::new(),
    };
    for line in lines {
        let said = match line {
            "" => Vec::new(),
            line => reader.line(line)?,
        };
        reader.out.lines.push(said);
    }
    reader.scope.is_empty().then_some(reader.out)
}

/// A line without its indentation and one trailing `;`.
fn statement(line: &str) -> &str {
    let line = trim(line);
    trim(line.strip_suffix(';').unwrap_or(line))
}

fn direction(head: &str) -> Option<&'static str> {
    let (keyword, rest) = word(head)?;
    if !matches!(keyword, "flowchart" | "graph") {
        return None;
    }
    if rest.is_empty() {
        return Some("TB");
    }
    let (name, after) = word(trim_start(rest))?;
    match name.to_ascii_uppercase().as_str() {
        _ if !after.is_empty() => None,
        "TD" | "TB" => Some("TB"),
        "LR" => Some("LR"),
        "RL" => Some("RL"),
        "BT" => Some("BT"),
        _ => None,
    }
}

/// A label without its quotes.
fn unquote(text: &str) -> String {
    let text = trim(text);
    let inner = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text);
    inner.replace("#quot;", "\"")
}

/// A node reference and what follows it.
struct Reference<'a> {
    id: &'a str,
    shape: Option<(&'static str, &'a str)>,
    rest: &'a str,
}

fn reference(text: &str) -> Option<Reference<'_>> {
    let (id, rest) = word(text)?;
    let Some((shape, open, close)) = SHAPES.iter().find(|(_, open, _)| rest.starts_with(open))
    else {
        let rest = trim(rest);
        return Some(Reference {
            id,
            shape: None,
            rest,
        });
    };
    let body = &rest[open.len()..];
    let end = match body.strip_prefix('"') {
        Some(quoted) => {
            let end = quoted.find('"')? + 2;
            body[end..].starts_with(close).then_some(end)?
        }
        None => body.find(close)?,
    };
    Some(Reference {
        id,
        shape: Some((shape, &body[..end])),
        rest: trim(&body[end + close.len()..]),
    })
}

/// An edge token, its label and what follows.
fn edge(text: &str) -> Option<(&'static str, String, &str)> {
    let text = trim_start(text);
    let (token, name) = TOKENS.iter().find(|(token, _)| text.starts_with(token))?;
    let rest = &text[token.len()..];
    let (label, rest) = match rest.strip_prefix('|').and_then(piped) {
        Some((label, rest)) => (unquote(label), rest),
        None => (String::new(), rest),
    };
    Some((name, label, trim_start(rest)))
}

/// The label before a closing `|`, which a quoted label may itself contain.
fn piped(text: &str) -> Option<(&str, &str)> {
    let quoted = text
        .strip_prefix('"')
        .and_then(|t| t.find('"'))
        .map(|e| e + 2);
    if let Some(end) = quoted
        && let Some(rest) = text[end..].strip_prefix('|')
    {
        return Some((&text[..end], rest));
    }
    text.split_once('|')
}

/// A `subgraph` line's id and label.
fn subgraph(line: &str) -> Option<(&str, Option<&str>)> {
    let rest = line.strip_prefix("subgraph")?;
    let (id, after) = word(trim_start(rest))?;
    if rest.len() == trim_start(rest).len() {
        return None;
    }
    let after = trim_start(after);
    if after.is_empty() {
        return Some((id, None));
    }
    let inner = trim_start(after.strip_prefix('[')?.strip_suffix(']')?);
    let quoted = inner
        .strip_prefix('"')
        .and_then(|t| t.find('"'))
        .map(|e| e + 2);
    match quoted {
        Some(end) if trim(&inner[end..]).is_empty() => Some((id, Some(&inner[..end]))),
        _ => (!inner.contains(']')).then_some((id, Some(inner))),
    }
}

impl<'a> Reader<'a> {
    fn line(&mut self, line: &'a str) -> Option<Vec<Said>> {
        if line.starts_with("%%") {
            return self.meta(line).map(|said| vec![said]);
        }
        if let Some((id, label)) = subgraph(line) {
            let at = self.touch(id);
            let span = label.map(|l| self.span(l));
            let node = &mut self.out.nodes[at];
            node.shape = "subgraph";
            node.label = label.map_or_else(|| id.to_string(), unquote);
            node.label_span = span;
            let said = self.here(at);
            self.scope.push(id.to_string());
            return Some(vec![Said::Node(said)]);
        }
        if line == "end" {
            return Some(vec![Said::End(self.scope.pop()?)]);
        }
        self.statement(line)
    }

    /// `a["A"] -->|x| b{"B"} --> c`: one or more nodes joined by edges.
    fn statement(&mut self, line: &'a str) -> Option<Vec<Said>> {
        let mut said = Vec::new();
        let mut rest = line;
        let mut pending: Option<(String, &'static str, String)> = None;
        loop {
            let node = reference(rest)?;
            let at = self.touch(node.id);
            if let Some((shape, label)) = node.shape {
                let span = self.span(label);
                let entry = &mut self.out.nodes[at];
                entry.shape = shape;
                entry.label = unquote(label);
                entry.label_span = Some(span);
            }
            let mut here = self.here(at);
            if node.shape.is_none() {
                here.label_span = None;
            }
            said.push(Said::Node(here));
            if let Some((source, token, label)) = pending.take() {
                let group = self.scope.last().cloned();
                said.push(Said::Edge(self.out.edges.len(), group));
                self.out.edges.push(Edge {
                    source,
                    target: node.id.to_string(),
                    token,
                    label,
                });
            }
            if node.rest.is_empty() {
                return Some(said);
            }
            let (token, label, after) = edge(node.rest)?;
            pending = Some((node.id.to_string(), token, label));
            rest = after;
        }
    }

    /// The node at `at`, in the group the current line is in.
    fn here(&self, at: usize) -> Node {
        Node {
            parent: self.scope.last().cloned(),
            ..self.out.nodes[at].clone()
        }
    }

    /// The node `id`, placed in the group it is first mentioned in.
    fn touch(&mut self, id: &str) -> usize {
        let at = *self.index.entry(id.to_string()).or_insert_with(|| {
            self.out.nodes.push(Node {
                id: id.to_string(),
                shape: "process",
                label: id.to_string(),
                label_span: None,
                parent: None,
            });
            self.out.nodes.len() - 1
        });
        let node = &mut self.out.nodes[at];
        if let Some(group) = self.scope.last()
            && node.parent.is_none()
            && group != id
        {
            node.parent = Some(group.clone());
        }
        at
    }

    /// Where `part`, a slice of the source, is in it.
    fn span(&self, part: &str) -> Range<usize> {
        let start = part.as_ptr() as usize - self.src.as_ptr() as usize;
        start..start + part.len()
    }

    /// A `%% sebenza:<key> <value>` line, or `None` for any other comment,
    /// which the canvas could not keep.
    fn meta(&mut self, line: &str) -> Option<Said> {
        let rest = trim_start(line.strip_prefix("%%")?).strip_prefix("sebenza:")?;
        let (key, value) = word(rest)?;
        let value = trim_start(value);
        if has_line_end(value) {
            return None;
        }
        let meta = &mut self.out.meta;
        match key {
            "layout" => {
                let layout = read_layout(value, &mut meta.layout_damaged);
                meta.layout = Some(layout);
            }
            "element" => {
                let (id, json) = word(value)?;
                let known = meta.elements.iter().any(|(known, ..)| known == id);
                if known || !json.starts_with(is_space) {
                    return None;
                }
                let json = trim_start(json);
                let span = self.span(json);
                let entry = (id.to_string(), json.to_string(), span);
                self.out.meta.elements.push(entry);
            }
            "kind" if meta.kind.is_none() => meta.kind = Some(trim(value).to_string()),
            "format" if meta.format.is_none() => meta.format = Some(trim(value).to_string()),
            _ => return None,
        }
        Some(Said::Meta(key.to_string(), value.to_string()))
    }
}

/// Positions by element id. Anything but lists of numbers marks it damaged.
pub fn read_layout(json: &str, damaged: &mut bool) -> HashMap<String, Vec<f64>> {
    let Ok(Value::Object(entries)) = serde_json::from_str(json) else {
        *damaged = true;
        return HashMap::new();
    };
    let mut layout = HashMap::new();
    for (id, value) in entries {
        match serde_json::from_value::<Vec<f64>>(value) {
            Ok(numbers) if numbers.len() >= 2 => {
                layout.insert(id, numbers);
            }
            _ => *damaged = true,
        }
    }
    layout
}
