//! Differences between two activity or deployment diagrams.

use super::{Action, Fields, Part, PartKind, differing, respelled, shown, titled};
use crate::mermaid::{Element, UmlDoc, split_property};
use std::collections::{BTreeMap, HashMap};

pub fn compare(before: (&str, &UmlDoc), after: (&str, &UmlDoc)) -> Vec<Part> {
    let (a, b) = (before.1, after.1);
    let mut parts = Vec::new();
    if a.direction != b.direction {
        let part = Part::new(PartKind::Direction, Action::Changed, "", "direction".into());
        parts.push(part.texts(Some(a.direction), Some(b.direction)));
    }
    for old in &a.elements {
        match b.element(&old.id) {
            Some(new) => changed_element(&mut parts, (a, old), (b, new)),
            None => {
                let text = shown(&whole(a, old));
                parts.push(element_part(Action::Removed, old).texts(Some(&text), None));
            }
        }
    }
    for new in b.elements.iter().filter(|e| a.element(&e.id).is_none()) {
        let text = shown(&whole(b, new));
        parts.push(element_part(Action::Added, new).texts(None, Some(&text)));
        link_part(&mut parts, None, new);
    }
    connection_parts(&mut parts, a, b);
    moves_part(&mut parts, a, b);
    let (old, new) = (lines(before), lines(after));
    let blank = |lines: &[(String, &str)]| lines.iter().filter(|l| l.0.is_empty()).count();
    if unplain(a) != unplain(b) || blank(&old) != blank(&new) || respelled(&old, &new) {
        parts.push(Part::other_text());
    }
    parts
}

/// Each source line with what it says.
fn lines<'a>((src, doc): (&'a str, &UmlDoc)) -> Vec<(String, &'a str)> {
    let meanings = doc.statements.iter().map(|said| said.join("; "));
    meanings.zip(src.split('\n')).collect()
}

/// What the text says beyond its diagram, and what it leaves unsaid.
fn unplain(doc: &UmlDoc) -> BTreeMap<String, i64> {
    let mut count = BTreeMap::new();
    for said in doc.statements.iter().flatten() {
        *count.entry(said.clone()).or_insert(0) += 1;
    }
    for plain in doc.plain_statements() {
        *count.entry(plain).or_insert(0) -= 1;
    }
    count.retain(|_, n| *n != 0);
    count
}

/// How an element is named to the operator.
fn title(e: &Element) -> String {
    let name = if e.label.is_empty() { &e.id } else { &e.label };
    titled(e.shape, name)
}

fn element_part(action: Action, e: &Element) -> Part {
    Part::new(PartKind::Element, action, &e.id, title(e))
}

fn own_fields(doc: &UmlDoc, e: &Element) -> Fields {
    let mut fields = Fields::from([
        ("type".to_string(), e.shape.to_string()),
        ("name".to_string(), e.label.clone()),
    ]);
    if let Some(stereotype) = &e.stereotype {
        fields.insert("stereotype".into(), stereotype.clone());
    }
    if let Some(parent) = &e.parent {
        let group = doc.element(parent).map_or_else(|| parent.clone(), title);
        // The id too, since two groups may have the same name.
        fields.insert("in".into(), format!("{group} ({parent})"));
    }
    fields
}

/// Every value of an element that is added or removed as one part.
fn whole(doc: &UmlDoc, e: &Element) -> Fields {
    let mut fields = own_fields(doc, e);
    if !e.properties.is_empty() {
        fields.insert("properties".into(), e.properties.join("; "));
    }
    fields
}

fn changed_element(parts: &mut Vec<Part>, before: (&UmlDoc, &Element), after: (&UmlDoc, &Element)) {
    let (old, new) = (before.1, after.1);
    let (was, is) = (own_fields(before.0, old), own_fields(after.0, new));
    let same_place = old.parent == new.parent;
    let same = (old.shape, &old.label, &old.stereotype) == (new.shape, &new.label, &new.stereotype);
    if !(same && same_place) {
        let (mut from, mut to) = (was, is);
        if same_place {
            // A renamed group is its own part, not one of each member.
            from.remove("in");
            to.remove("in");
        }
        let (from, to) = differing(&from, &to);
        parts.push(element_part(Action::Changed, old).texts(Some(&from), Some(&to)));
    }
    let (from, to) = (properties(old), properties(new));
    let mut keys: Vec<&str> = from.keys().chain(to.keys()).copied().collect();
    keys.sort_unstable();
    keys.dedup();
    for key in keys {
        let (from, to) = (from.get(key).copied(), to.get(key).copied());
        if from == to {
            continue;
        }
        let name = format!("{key} of {}", title(old));
        let key = format!("{}:{key}", old.id);
        let part = Part::new(PartKind::Property, action(&from, &to), &key, name);
        parts.push(part.texts(from, to));
    }
    link_part(parts, Some(old), new);
}

fn action<T>(from: &Option<T>, to: &Option<T>) -> Action {
    match (from, to) {
        (None, _) => Action::Added,
        (_, None) => Action::Removed,
        _ => Action::Changed,
    }
}

fn properties(e: &Element) -> BTreeMap<&str, &str> {
    let lines = e.properties.iter();
    lines.filter_map(|line| split_property(line)).collect()
}

fn link_part(parts: &mut Vec<Part>, old: Option<&Element>, new: &Element) {
    let (from, to) = (
        old.and_then(|e| e.component.as_ref()),
        new.component.as_ref(),
    );
    if from == to {
        return;
    }
    let name = format!("shared component of {}", title(new));
    let part = Part::new(PartKind::Component, action(&from, &to), &new.id, name);
    let text = |link: &crate::mermaid::Link| format!("{} at {}", link.id, link.values_revision);
    let (from, to) = (from.map(text), to.map(text));
    parts.push(part.texts(from.as_deref(), to.as_deref()));
}

/// Connections by what they join and their type. Those that only differ in
/// their label are changed; a new end or type is a removal and an addition.
fn connection_parts(parts: &mut Vec<Part>, a: &UmlDoc, b: &UmlDoc) {
    type Ends<'a> = (&'a str, &'a str, &'a str);
    let mut joined: Vec<(Ends<'_>, Vec<&str>, Vec<&str>)> = Vec::new();
    let mut at: HashMap<Ends<'_>, usize> = HashMap::new();
    let old = a.connections.iter().map(|c| (c, false));
    for (c, is_new) in old.chain(b.connections.iter().map(|c| (c, true))) {
        let ends: Ends<'_> = (&c.source, &c.target, c.rel);
        let at = *at.entry(ends).or_insert_with(|| {
            joined.push((ends, Vec::new(), Vec::new()));
            joined.len() - 1
        });
        let side = if is_new {
            &mut joined[at].2
        } else {
            &mut joined[at].1
        };
        side.push(&c.label);
    }
    for ((source, target, rel), mut old, mut new) in joined {
        old.retain(|label| match new.iter().position(|l| l == label) {
            Some(at) => {
                new.remove(at);
                false
            }
            None => true,
        });
        let name = |doc: &UmlDoc, other: &UmlDoc| {
            let end = |id: &str| {
                let element = doc.element(id).or_else(|| other.element(id));
                element.map_or_else(|| id.to_string(), title)
            };
            format!("{rel} from {} to {}", end(source), end(target))
        };
        for i in 0..old.len().max(new.len()) {
            let (from, to) = (old.get(i).copied(), new.get(i).copied());
            let name = if from.is_some() {
                name(a, b)
            } else {
                name(b, a)
            };
            let key = format!("{source}:{rel}:{target}:{}", i + 1);
            let part = Part::new(PartKind::Connection, action(&from, &to), &key, name);
            parts.push(part.texts(from, to));
        }
    }
}

fn moves_part(parts: &mut Vec<Part>, a: &UmlDoc, b: &UmlDoc) {
    let moved = a.elements.iter().filter(|old| {
        let new = b.element(&old.id);
        new.is_some_and(|new| new.position != old.position)
    });
    let names: Vec<String> = moved.map(title).collect();
    if !names.is_empty() {
        parts.push(super::moves(&names));
    }
}
