//! Differences between two BPMN diagrams.
//!
//! Every element with an id is compared by its fields: its type, attributes,
//! place, and the content inside it that has no id of its own. Its drawing is
//! compared apart, so that moving things is one part. What is left (the
//! spelling of tags, name spaces, comments, spacing, order) is compared as
//! text, and any difference there is the "other text" part.

use super::{Action, Fields, Part, PartKind, differing, shown, titled};
use roxmltree::{Document, Node};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const MODEL: &str = "http://www.omg.org/spec/BPMN/20100524/MODEL";
const BPMNDI: &str = "http://www.omg.org/spec/BPMN/20100524/DI";
const DC: &str = "http://www.omg.org/spec/DD/20100524/DC";
const DI: &str = "http://www.omg.org/spec/DD/20100524/DI";
/// Children that repeat what a flow or a lane already says.
const REFERENCES: &[&str] = &["incoming", "outgoing", "flowNodeRef"];
/// Where loose text is: around the root, or before a closing tag.
const BEFORE: &str = "before";
const AFTER: &str = "after";
const END: &str = "end of ";

pub fn compare(before: &str, after: &str) -> Vec<Part> {
    let bare = |text: &str| text.strip_prefix('\u{feff}').unwrap_or(text).to_string();
    let (a_text, b_text) = (bare(before), bare(after));
    let (Ok(a), Ok(b)) = (Document::parse(&a_text), Document::parse(&b_text)) else {
        return vec![Part::other_text()];
    };
    let (a, b) = (Diagram::of(&a), Diagram::of(&b));
    let mut parts = Vec::new();
    for (id, old) in a.elements.iter() {
        let part = |action| Part::new(PartKind::Element, action, id, old.title.clone());
        match b.elements.get(id) {
            None => parts.push(part(Action::Removed).texts(Some(&shown(&old.fields)), None)),
            Some(new) if new.fields != old.fields => {
                let (from, to) = differing(&old.fields, &new.fields);
                parts.push(part(Action::Changed).texts(Some(&from), Some(&to)));
            }
            Some(_) => {}
        }
    }
    for (id, new) in b
        .elements
        .iter()
        .filter(|(id, _)| !a.elements.contains_key(id))
    {
        let part = Part::new(PartKind::Element, Action::Added, id, new.title.clone());
        parts.push(part.texts(None, Some(&shown(&new.fields))));
    }
    drawing_parts(&mut parts, &a, &b);
    if before.starts_with('\u{feff}') != after.starts_with('\u{feff}') || a.rest_differs(&b) {
        parts.push(Part::other_text());
    }
    parts
}

struct Item {
    title: String,
    fields: Fields,
}

/// How one element is drawn.
#[derive(Default, PartialEq)]
struct Drawing {
    place: Vec<String>,
    looks: Fields,
}

/// One tag, compared as text once what the parts explain is taken out.
struct Tag {
    /// The start tag as written, without its attributes' values.
    shell: String,
    attributes: Vec<Attribute>,
    /// What it holds, when that is text only; `None` around other elements.
    content: Option<String>,
    /// The closing tag as written; empty when the tag closes itself.
    closing: String,
    /// The white space before it.
    space: String,
    parent: String,
    /// Whether a part shows its values: it is, or is in, an element with an
    /// id or a drawing of one.
    is_covered: bool,
}

/// One attribute: its name, its value as read, and its value as written.
struct Attribute(String, String, String);

struct Diagram<'a> {
    /// By id, in the order of the document.
    elements: Ordered<Item>,
    drawings: HashMap<&'a str, Drawing>,
    tags: HashMap<String, Tag>,
    /// The tags' keys in order, by parent.
    order: HashMap<String, Vec<String>>,
    /// Text outside the root, comments and instructions, and closing spaces.
    loose: Vec<(String, String)>,
}

/// A map that keeps the order things were added in.
struct Ordered<T>(Vec<(String, T)>, HashMap<String, usize>);

impl<T> Ordered<T> {
    fn get(&self, id: &str) -> Option<&T> {
        self.1.get(id).map(|at| &self.0[*at].1)
    }

    fn contains_key(&self, id: &str) -> bool {
        self.1.contains_key(id)
    }

    fn insert(&mut self, id: &str, value: T) {
        self.1.insert(id.to_string(), self.0.len());
        self.0.push((id.to_string(), value));
    }

    fn iter(&self) -> impl Iterator<Item = &(String, T)> {
        self.0.iter()
    }
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, l)| l)
}

fn is_model(n: &Node<'_, '_>) -> bool {
    n.tag_name().namespace() == Some(MODEL)
}

fn is_in(n: &Node<'_, '_>, ns: &str, name: &str) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(ns) && n.tag_name().name() == name
}

fn is_reference(n: &Node<'_, '_>) -> bool {
    is_model(n) && REFERENCES.contains(&n.tag_name().name())
}

/// An attribute's name, with its name space if it has one.
fn attribute_name(a: &roxmltree::Attribute<'_, '_>) -> String {
    match a.namespace() {
        Some(ns) => format!("{{{ns}}}{}", a.name()),
        None => a.name().to_string(),
    }
}

impl<'a> Diagram<'a> {
    fn of(doc: &'a Document<'_>) -> Diagram<'a> {
        let mut out = Diagram {
            elements: Ordered(Vec::new(), HashMap::new()),
            drawings: HashMap::new(),
            tags: HashMap::new(),
            order: HashMap::new(),
            loose: Vec::new(),
        };
        let layout = |n: &Node<'_, '_>| n.ancestors().any(|a| is_in(&a, BPMNDI, "BPMNDiagram"));
        let model = Model::of(doc);
        for node in doc.descendants().filter(Node::is_element) {
            if is_in(&node, BPMNDI, "BPMNShape") || is_in(&node, BPMNDI, "BPMNEdge") {
                if let Some(id) = node.attribute("bpmnElement").map(local) {
                    add_drawing(out.drawings.entry(id).or_default(), &node);
                }
            } else if let Some(id) = node.attribute("id")
                && is_model(&node)
                && node.parent_element().is_some()
                && !layout(&node)
            {
                out.elements.insert(id, model.item(&node, id));
            }
        }
        let root = doc.root_element();
        let text = doc.input_text();
        out.loose
            .push((BEFORE.into(), text[..root.range().start].into()));
        out.loose
            .push((AFTER.into(), text[root.range().end..].into()));
        out.read_tag(&root, "", text);
        out
    }

    /// Record `node` and everything in it for the comparison as text.
    fn read_tag(&mut self, node: &Node<'_, '_>, parent: &str, text: &str) {
        let siblings = self.order.entry(parent.to_string()).or_default();
        let key = match node.attribute("id") {
            Some(id) => format!("#{id}"),
            None => {
                let base = format!("{parent}/{}#", unnamed_key(node));
                let same = siblings.iter().filter(|k| k.starts_with(&base)).count();
                format!("{base}{same}")
            }
        };
        siblings.push(key.clone());
        let children: Vec<Node<'_, '_>> = node.children().collect();
        let has_elements = children.iter().any(Node::is_element);
        let tag = self.tag(node, parent, text, has_elements);
        self.tags.insert(key.clone(), tag);
        for child in &children {
            if child.is_element() {
                self.read_tag(child, &key, text);
                continue;
            }
            // Comments, instructions, and text beside other elements.
            let own = &text[child.range()];
            if !child.is_text() || (has_elements && !own.trim().is_empty()) {
                self.loose.push((key.clone(), own.to_string()));
            }
        }
        if has_elements {
            let whole = &text[node.range()];
            let inner = whole[..whole.rfind("</").unwrap_or(whole.len())].trim_end();
            let closing = whole[inner.len()..].to_string();
            self.loose.push((format!("{END}{key}"), closing));
        }
    }

    fn tag(&self, node: &Node<'_, '_>, parent: &str, text: &str, has_elements: bool) -> Tag {
        let range = node.range();
        let whole = &text[range.clone()];
        let (start, rest) = whole.split_at(start_tag_len(whole));
        let mut shell = String::new();
        let mut from = range.start;
        for attribute in node.attributes() {
            shell.push_str(&text[from..attribute.range_value().start]);
            from = attribute.range_value().end;
        }
        shell.push_str(&text[from..range.start + start.len()]);
        let (content, closing) = rest.split_at(rest.rfind("</").unwrap_or(0));
        let before = &text[..range.start];
        let is_drawing =
            |n: &Node<'_, '_>| is_in(n, BPMNDI, "BPMNShape") || is_in(n, BPMNDI, "BPMNEdge");
        Tag {
            shell,
            attributes: node
                .attributes()
                .map(|a| {
                    let written = text[a.range_value()].to_string();
                    Attribute(attribute_name(&a), a.value().to_string(), written)
                })
                .collect(),
            content: (!has_elements).then(|| content.to_string()),
            closing: closing.to_string(),
            space: before[before.trim_end().len()..].to_string(),
            parent: parent.to_string(),
            is_covered: node.ancestors().any(|a| {
                let named = a
                    .attribute("id")
                    .is_some_and(|id| self.elements.contains_key(id));
                is_drawing(&a) || (named && is_model(&a))
            }),
        }
    }

    /// Whether anything differs that no part shows.
    fn rest_differs(&self, other: &Diagram<'_>) -> bool {
        let one_way = |a: &Diagram<'_>, b: &Diagram<'_>| {
            let lost_tag = a
                .tags
                .iter()
                .any(|(k, t)| !t.is_covered && !b.tags.contains_key(k));
            // A comment in something added or removed is shown nowhere else.
            let lost_text = a.loose.iter().any(|(key, _)| {
                !matches!(key.as_str(), BEFORE | AFTER)
                    && !key.starts_with(END)
                    && !b.tags.contains_key(key)
            });
            lost_tag || lost_text
        };
        one_way(self, other)
            || one_way(other, self)
            || self.shared_text(other) != other.shared_text(self)
            || self.tags.iter().any(|(key, a)| {
                let b = other.tags.get(key);
                b.is_some_and(|b| a.differs_from(b))
            })
            || self
                .order
                .keys()
                .any(|parent| self.shared_order(other, parent) != other.shared_order(self, parent))
    }

    /// The loose text whose place is in both diagrams.
    fn shared_text(&self, other: &Diagram<'_>) -> Vec<&(String, String)> {
        let shared = |(key, _): &&(String, String)| match key.strip_prefix(END) {
            Some(_) => other.loose.iter().any(|(k, _)| k == key),
            None => matches!(key.as_str(), BEFORE | AFTER) || other.tags.contains_key(key),
        };
        self.loose.iter().filter(shared).collect()
    }

    fn shared_order(&self, other: &Diagram<'_>, parent: &str) -> Vec<&String> {
        let there: HashSet<&String> = other.order.get(parent).into_iter().flatten().collect();
        let here = self.order.get(parent).into_iter().flatten();
        here.filter(|key| there.contains(key)).collect()
    }
}

impl Tag {
    /// Whether the same tag is written differently, beyond what parts show.
    fn differs_from(&self, other: &Tag) -> bool {
        let content_differs = match (&self.content, &other.content) {
            (Some(a), Some(b)) if a.trim() == b.trim() => a != b || self.closing != other.closing,
            (Some(_), Some(_)) => !self.is_covered,
            _ => false,
        };
        (self.parent == other.parent && self.space != other.space)
            || self.attributes_differ(other)
            || content_differs
    }

    fn attributes_differ(&self, other: &Tag) -> bool {
        let shared = |of: &Tag, with: &Tag| -> Vec<String> {
            let there = |n: &String| with.attributes.iter().any(|a| a.0 == *n);
            let names = of.attributes.iter().map(|a| a.0.clone());
            names.filter(there).collect()
        };
        let names = shared(self, other);
        // With an attribute more or less, the tag is spaced anew.
        let same_names = names.len() == self.attributes.len().max(other.attributes.len());
        let bare = |shell: &str| -> Vec<String> {
            let words = shell.split_whitespace().map(str::to_string);
            let words = words.map(|w| w.trim_end_matches(['/', '>']).to_string());
            words.filter(|w| w.starts_with(['<', 'x'])).collect()
        };
        let respelled = |a: &Attribute| {
            let b = other.attributes.iter().find(|b| b.0 == a.0);
            b.is_some_and(|b| a.1 == b.1 && a.2 != b.2)
        };
        let same_values = same_names && {
            let values = |t: &Tag| t.attributes.iter().map(|a| a.1.clone()).collect::<Vec<_>>();
            values(self) == values(other)
        };
        names != shared(other, self)
            || (same_names && shells_differ(&self.shell, &other.shell))
            || bare(&self.shell) != bare(&other.shell)
            || (!same_values && !self.is_covered)
            || self.attributes.iter().any(respelled)
    }
}

/// Whether two start tags are spaced differently. One that starts or stops
/// closing itself is spaced anew at its end.
fn shells_differ(a: &str, b: &str) -> bool {
    let open = |shell: &str| shell.trim_end_matches(['/', '>']).trim_end().to_string();
    match a.ends_with("/>") == b.ends_with("/>") {
        true => a != b,
        false => open(a) != open(b),
    }
}

/// The length of the start tag that `text` begins with.
fn start_tag_len(text: &str) -> usize {
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            (None, '>') => return at + 1,
            _ => {}
        }
    }
    text.len()
}

/// What a tag without an id is recognised by: its name and, for a reference,
/// what it names.
fn unnamed_key(node: &Node<'_, '_>) -> String {
    let name = node.tag_name().name();
    match is_reference(node) {
        true => format!("{name} {}", node.text().unwrap_or("").trim()),
        false => name.to_string(),
    }
}

/// Where the elements of one document belong, and what its flows join.
struct Model<'a> {
    lanes: HashMap<&'a str, Vec<&'a str>>,
    /// For each element, the flows that end and start there.
    flows: HashMap<(&'a str, &'static str), BTreeSet<&'a str>>,
    titles: HashMap<&'a str, String>,
}

impl<'a> Model<'a> {
    fn of(doc: &'a Document<'_>) -> Model<'a> {
        let mut model = Model {
            lanes: HashMap::new(),
            flows: HashMap::new(),
            titles: HashMap::new(),
        };
        for node in doc.descendants().filter(|n| n.is_element() && is_model(n)) {
            let id = node.attribute("id").unwrap_or("");
            let name = node.attribute("name").unwrap_or("");
            let shown = if name.is_empty() { id } else { name };
            model
                .titles
                .insert(id, titled(node.tag_name().name(), shown));
            match node.tag_name().name() {
                "flowNodeRef" => {
                    let member = local(node.text().unwrap_or("").trim());
                    let lane = node.parent_element().and_then(|l| l.attribute("id"));
                    model.lanes.entry(member).or_default().extend(lane);
                }
                "sequenceFlow" => {
                    for (end, side) in [("targetRef", "incoming"), ("sourceRef", "outgoing")] {
                        if let Some(at) = node.attribute(end).map(local) {
                            model.flows.entry((at, side)).or_default().insert(id);
                        }
                    }
                }
                _ => {}
            }
        }
        model
    }

    fn item(&self, node: &Node<'_, '_>, id: &str) -> Item {
        // Names with a space, which no attribute has.
        let mut fields = Fields::new();
        fields.insert("element type".into(), node.tag_name().name().to_string());
        for a in node
            .attributes()
            .filter(|a| a.name() != "id" || a.namespace().is_some())
        {
            fields.insert(attribute_name(&a), a.value().to_string());
        }
        // The root holds everything, so being in it says nothing.
        let mut homes = node.ancestors().skip(1);
        let home = homes.find(|a| a.parent_element().is_some() && a.has_attribute("id"));
        if let Some(home) = home.and_then(|h| h.attribute("id")) {
            fields.insert("is in".into(), home.to_string());
        }
        if let Some(lanes) = self.lanes.get(id) {
            fields.insert("in lane".into(), lanes.join(", "));
        }
        for side in ["incoming", "outgoing"] {
            let mut listed: Vec<&str> = node
                .children()
                .filter(|c| is_in(c, MODEL, side))
                .map(|c| local(c.text().unwrap_or("").trim()))
                .collect();
            let joined = self.flows.get(&(id, side)).cloned().unwrap_or_default();
            listed.sort_unstable();
            // Lists that agree with the flows say nothing new.
            if !listed.iter().eq(joined.iter()) {
                fields.insert(format!("{side} list disagrees, has"), listed.join(", "));
            }
        }
        let mut content = String::new();
        unnamed_content(node, &mut content);
        if !content.trim().is_empty() {
            fields.insert("content inside".into(), content);
        }
        Item {
            title: self.titles.get(id).cloned().unwrap_or_default(),
            fields,
        }
    }
}

/// What is inside `node` that has no id of its own to be compared by.
fn unnamed_content(node: &Node<'_, '_>, out: &mut String) {
    for child in node.children() {
        if child.is_text() {
            let text = child.text().unwrap_or("");
            let only_space = text.trim().is_empty();
            if !only_space {
                out.push_str(text);
            }
        } else if child.is_element() && !is_reference(&child) {
            let named = child.attribute("id").is_some() && is_model(&child);
            if named {
                continue;
            }
            let ns = child.tag_name().namespace().filter(|ns| *ns != MODEL);
            let ns = ns.map(|ns| format!("{{{ns}}}")).unwrap_or_default();
            out.push_str(&format!("<{ns}{}", child.tag_name().name()));
            let attributes: BTreeMap<String, &str> = child
                .attributes()
                .map(|a| (attribute_name(&a), a.value()))
                .collect();
            for (name, value) in attributes {
                out.push_str(&format!(" {name}={value:?}"));
            }
            out.push('>');
            unnamed_content(&child, out);
            out.push_str("</>");
        }
    }
}

/// Add how `node`, a shape or edge, draws its element.
fn add_drawing(out: &mut Drawing, node: &Node<'_, '_>) {
    if !out.looks.is_empty() {
        // Drawn more than once: keep each drawing apart.
        let looks = std::mem::take(&mut out.looks);
        out.looks = looks
            .into_iter()
            .map(|(k, v)| (format!("other {k}"), v))
            .collect();
        out.place.push("next".into());
    }
    for a in node.attributes() {
        out.looks.insert(attribute_name(&a), a.value().to_string());
    }
    for inner in node.descendants().skip(1).filter(Node::is_element) {
        let mut own = inner.tag_name().name().to_string();
        for a in inner.attributes() {
            own.push_str(&format!(" {}={}", attribute_name(&a), a.value()));
        }
        if is_in(&inner, DC, "Bounds")
            || is_in(&inner, DI, "waypoint")
            || is_in(&inner, BPMNDI, "BPMNLabel")
        {
            out.place.push(own);
        } else {
            let text = format!("{own} {}", inner.text().unwrap_or("").trim());
            let key = format!("detail {}", out.looks.len());
            out.looks.insert(key, text);
        }
    }
}

/// How things that are in both diagrams are drawn.
fn drawing_parts(parts: &mut Vec<Part>, a: &Diagram<'_>, b: &Diagram<'_>) {
    let mut moved = Vec::new();
    for (id, item) in a
        .elements
        .iter()
        .filter(|(id, _)| b.elements.contains_key(id))
    {
        let (old, new) = (a.drawings.get(id.as_str()), b.drawings.get(id.as_str()));
        let name = format!("drawing of {}", item.title);
        let part = |action| Part::new(PartKind::Appearance, action, id, name.clone());
        match (old, new) {
            (Some(_), None) => parts.push(part(Action::Removed)),
            (None, Some(_)) => parts.push(part(Action::Added)),
            (Some(old), Some(new)) => {
                if old.looks != new.looks {
                    let (from, to) = differing(&old.looks, &new.looks);
                    parts.push(part(Action::Changed).texts(Some(&from), Some(&to)));
                }
                if old.place != new.place {
                    moved.push(item.title.clone());
                }
            }
            (None, None) => {}
        }
    }
    if !moved.is_empty() {
        parts.push(super::moves(&moved));
    }
}
