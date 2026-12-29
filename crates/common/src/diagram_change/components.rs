//! Writing a library component's values and link on one element of an
//! activity or deployment diagram. Only the element's own label and its
//! `sebenza:element` line change.

use crate::domain::diagram_component::Component;
use crate::mermaid::{Element, Link, UmlDoc, UmlKind, element_json, encode, read_uml};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// A component the helper asks to use for one element.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComponentUse {
    pub element_id: String,
    pub component_id: String,
}

/// A component as it was written on one element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacedComponent {
    pub element_id: String,
    pub component_id: String,
    pub values_revision: String,
}

/// The element type a component is placed as, as in the canvas.
fn placed_as(kind: UmlKind, uml_type: &str) -> Option<&str> {
    let is_same = match kind {
        UmlKind::Activity => &["action", "object", "send", "receive"][..],
        UmlKind::Deployment => &[
            "node",
            "device",
            "environment",
            "artifact",
            "component",
            "database",
            "interface",
        ],
    };
    match (kind, uml_type) {
        (UmlKind::Activity, "swimlane" | "node" | "device" | "environment") => Some("swimlane"),
        (UmlKind::Deployment, "swimlane") => Some("node"),
        (_, same) => is_same.contains(&same).then_some(same),
    }
}

/// Refuse a link in `after` that `before` does not have on the same element:
/// only the daemon writes links.
pub(super) fn check_links(before: Option<&UmlDoc>, after: &UmlDoc) -> Result<(), String> {
    let is_new = |e: &&Element| {
        let old = before.and_then(|doc| doc.element(&e.id));
        e.component.is_some() && old.is_none_or(|old| old.component != e.component)
    };
    match after.elements.iter().find(is_new) {
        Some(_) => Err("it writes a shared component link itself".into()),
        None => Ok(()),
    }
}

/// `body` with the values and link of each used component on its element.
pub(super) fn write(
    kind: UmlKind,
    body: &str,
    uses: &[ComponentUse],
    library: &HashMap<String, Component>,
) -> Result<(String, Vec<PlacedComponent>), String> {
    let doc = read_uml(kind, body).ok_or("the diagram cannot be opened in the editor")?;
    let mut seen = HashSet::new();
    let mut placed = Vec::new();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut added = String::new();
    for wanted in uses {
        if !seen.insert(&wanted.element_id) {
            return Err("it uses two shared components for one element".into());
        }
        let component = library
            .get(&wanted.component_id)
            .ok_or("it uses a shared component that was not sent to the helper")?;
        let element = doc
            .element(&wanted.element_id)
            .ok_or("it uses a shared component for an element that is not in the diagram")?;
        let fields = &component.fields;
        if placed_as(kind, &fields.uml_type) != Some(element.shape) {
            return Err(format!(
                "a shared component of type {} cannot be used for an element of type {}",
                fields.uml_type, element.shape
            ));
        }
        let link = Link {
            id: component.id.clone(),
            values_revision: component.values_revision(),
        };
        let stereotype = match fields.stereotype.is_empty() {
            true => String::new(),
            false => format!(", {}", encode(&fields.stereotype)),
        };
        let label = format!(
            "\"«{}{stereotype}» {}\"",
            element.shape,
            encode(&fields.name)
        );
        edits.push((element.label_span.clone(), label));
        let lines = fields.properties.iter().map(|(k, v)| format!("{k}: {v}"));
        let json = element_json(&lines.collect::<Vec<_>>(), Some(&link));
        match &element.details_span {
            Some(span) => edits.push((span.clone(), json)),
            None => added.push_str(&format!("  %% sebenza:element {} {json}\n", element.id)),
        }
        placed.push(PlacedComponent {
            element_id: element.id.clone(),
            component_id: component.id.clone(),
            values_revision: link.values_revision,
        });
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut out = body.to_string();
    for (span, text) in edits {
        out.replace_range(span, &text);
    }
    if !added.is_empty() {
        // Keep whether the text ends with a line end.
        match out.ends_with('\n') {
            true => out.push_str(&added),
            false => out.push_str(&format!("\n{}", added.trim_end_matches('\n'))),
        }
    }
    Ok((out, placed))
}
