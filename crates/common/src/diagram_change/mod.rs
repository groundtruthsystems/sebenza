//! Changes proposed to shared diagrams (track `diagram_helper_20261225`).
//!
//! Pure functions, used when the helper replies and again when the operator
//! applies: make the exact edits ([`apply_edits`]) and list every part that
//! differs ([`list_parts`]). The list is what the operator approves, so it
//! must never leave a difference out: whatever no rule explains becomes one
//! "other text" part.

mod bpmn_parts;
mod components;
mod edits;
mod line_parts;
mod proposal;
mod uml_parts;

pub use components::{ComponentUse, PlacedComponent};
pub use edits::{Edit, apply_edits};
pub use proposal::{Checked, check_body, check_change, check_laid_out, check_new, needs_approval};

use crate::mermaid::{MermaidKind, detect_kind, read_uml};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Longest text shown for one side of a part, in characters.
const MAX_SHOWN: usize = 500;
/// Longest name shown for a part, in characters.
const MAX_NAME: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Added,
    Changed,
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PartKind {
    Element,
    Property,
    /// A link to a shared component.
    Component,
    Connection,
    /// Every element that only moved, as one part.
    Moves,
    Direction,
    /// How an element is drawn, other than where.
    Appearance,
    /// One line of a diagram that is compared as text.
    Line,
    /// A difference no other part explains.
    OtherText,
}

/// One difference between a diagram and what is proposed for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    /// The same for the same difference between the same two texts.
    pub id: String,
    pub action: Action,
    pub kind: PartKind,
    /// What it is about, such as `action "Assess"`.
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

impl Part {
    /// Whether applying it takes away or alters something that is there.
    pub fn alters(&self) -> bool {
        self.action != Action::Added
    }

    fn new(kind: PartKind, action: Action, key: &str, name: String) -> Part {
        let word = match kind {
            PartKind::Element => "element",
            PartKind::Property => "property",
            PartKind::Component => "component",
            PartKind::Connection => "connection",
            PartKind::Moves => "moves",
            PartKind::Direction => "direction",
            PartKind::Appearance => "appearance",
            PartKind::Line => "line",
            PartKind::OtherText => "other",
        };
        let id = match key {
            "" => word.to_string(),
            key => format!("{word}:{key}"),
        };
        Part {
            id,
            action,
            kind,
            name,
            before: None,
            after: None,
        }
    }

    fn other_text() -> Part {
        let name = "Other text, such as spacing, order or comments".to_string();
        Part::new(PartKind::OtherText, Action::Changed, "", name)
    }

    fn texts(mut self, before: Option<&str>, after: Option<&str>) -> Part {
        self.before = before.map(|t| shortened(t, MAX_SHOWN));
        self.after = after.map(|t| shortened(t, MAX_SHOWN));
        self
    }
}

/// The one part for every element named in `names`, which only moved.
fn moves(names: &[String]) -> Part {
    let name = match names.len() {
        1 => "1 element moved".to_string(),
        n => format!("{n} elements moved"),
    };
    let part = Part::new(PartKind::Moves, Action::Changed, "", name);
    part.texts(None, Some(&names.join("\n")))
}

fn shortened(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text.to_string(),
        Some((at, _)) => format!("{}…", &text[..at]),
    }
}

/// `kind "name"`, with the name shortened.
fn titled(kind: &str, name: &str) -> String {
    format!("{kind} \"{}\"", shortened(name, MAX_NAME))
}

/// The fields of one thing, by name, for showing what differs.
type Fields = BTreeMap<String, String>;

fn shown(fields: &Fields) -> String {
    let lines: Vec<String> = fields.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    lines.join("\n")
}

/// Only the fields in which `a` and `b` differ, as text for each side.
fn differing(a: &Fields, b: &Fields) -> (String, String) {
    let only = |own: &Fields, other: &Fields| {
        let kept = own.iter().filter(|(k, v)| other.get(*k) != Some(v));
        shown(&kept.map(|(k, v)| (k.clone(), v.clone())).collect())
    };
    (only(a, b), only(b, a))
}

/// Everything that differs between two bodies of the same diagram, in a fixed
/// order. Both must have passed their kind's checks. Empty only when the
/// bodies are equal.
pub fn list_parts(before: &str, after: &str, is_bpmn: bool) -> Vec<Part> {
    if before == after {
        return Vec::new();
    }
    let read = |src: &str| match detect_kind(src) {
        Some(MermaidKind::Uml(kind)) => read_uml(kind, src),
        _ => None,
    };
    let mut parts = if is_bpmn {
        bpmn_parts::compare(before, after)
    } else if let (Some(a), Some(b)) = (read(before), read(after)) {
        uml_parts::compare((before, &a), (after, &b))
    } else {
        line_parts::compare(before, after)
    };
    if parts.is_empty() {
        parts.push(Part::other_text());
    }
    parts
}

/// True when the lines both texts have in common are spelled differently, or
/// come in a different order. Each line is given as its meaning and its text.
fn respelled(before: &[(String, &str)], after: &[(String, &str)]) -> bool {
    let by_meaning = |lines: &[(String, &str)]| {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for (meaning, text) in lines {
            let texts = map.entry(meaning.clone()).or_default();
            texts.push(text.to_string());
        }
        map
    };
    let (a, b) = (by_meaning(before), by_meaning(after));
    let spelled = a.iter().any(|(meaning, texts)| {
        let Some(others) = b.get(meaning) else {
            return false;
        };
        let (few, many) = match texts.len() <= others.len() {
            true => (texts, others),
            false => (others, texts),
        };
        let mut left = many.clone();
        few.iter().any(|t| match left.iter().position(|l| l == t) {
            Some(at) => {
                left.swap_remove(at);
                false
            }
            None => true,
        })
    });
    let once = |m: &str| {
        [&a, &b]
            .iter()
            .all(|x| x.get(m).is_some_and(|t| t.len() == 1))
    };
    let order = |lines: &[(String, &str)]| -> Vec<String> {
        let kept = lines.iter().filter(|(m, _)| once(m));
        kept.map(|(m, _)| m.clone()).collect()
    };
    spelled || order(before) != order(after)
}

#[cfg(test)]
mod proposal_tests;
#[cfg(test)]
mod tests;
