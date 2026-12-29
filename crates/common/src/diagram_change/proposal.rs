//! Everything a proposed diagram must pass, and what it would change.

use super::components::{ComponentUse, PlacedComponent, check_links, write};
use super::{Action, Edit, Part, PartKind, apply_edits, list_parts, titled};
use crate::bpmn::{
    BpmnValidator, Positions, Rejection, ScanMode, has_layout, layout_problems, write_layout,
};
use crate::domain::diagram_component::Component;
use crate::domain::note_codec::{is_diagram, is_uml, normalize_newlines};
use crate::domain::shared_diagram::DiagramFields;
use crate::mermaid::{Element, MermaidKind, UmlDoc, detect_kind, kind_marker, read_uml};
use crate::services::content_scan::{ScanFinding, note_scan_findings};
use std::collections::{BTreeSet, HashMap, HashSet};

/// A proposed diagram that passed every check.
#[derive(Debug, Clone)]
pub struct Checked {
    pub body: String,
    /// What a change alters; for a new diagram, only its component links.
    pub parts: Vec<Part>,
    pub components: Vec<PlacedComponent>,
    /// A new BPMN diagram whose layout the page still has to make.
    pub needs_layout: bool,
    /// Text in the body that looks sensitive.
    pub findings: Vec<ScanFinding>,
}

/// Check a change to a diagram of type `diagram_type` whose body is `before`,
/// or say why it is refused. `split` marks the pieces of long lines in the
/// copy the helper read, and `library` holds the components it was sent.
pub fn check_change(
    diagram_type: &str,
    before: &str,
    edits: &[Edit],
    split: &str,
    uses: &[ComponentUse],
    library: &HashMap<String, Component>,
) -> Result<Checked, String> {
    let before = normalize_newlines(before);
    // Using a shared component needs no edit of its own.
    let body = match edits.is_empty() && !uses.is_empty() {
        true => before.clone(),
        false => apply_edits(&before, edits, split)?,
    };
    let (body, components) = place(diagram_type, Some(&before), body, uses, library)?;
    let checked = check_body(diagram_type, Some(&before), &body, components)?;
    match checked.parts.is_empty() {
        true => Err("it changes nothing".into()),
        false => Ok(checked),
    }
}

/// Check a proposed new diagram, or say why it is refused.
pub fn check_new(
    diagram_type: &str,
    title: &str,
    body: &str,
    uses: &[ComponentUse],
    library: &HashMap<String, Component>,
) -> Result<Checked, String> {
    let fields = DiagramFields {
        diagram_type: diagram_type.into(),
        title: title.into(),
        body: body.into(),
        ..DiagramFields::default()
    };
    let fields = fields.cleaned();
    fields.validate().map_err(|e| format!("its {e}"))?;
    let (body, components) = place(diagram_type, None, fields.body, uses, library)?;
    check_body(diagram_type, None, &body, components)
}

/// The new BPMN diagram `body` with its layout made from `positions`, checked
/// again as a whole.
pub fn check_laid_out(body: &str, positions: &Positions) -> Result<Checked, String> {
    let body = write_layout(body, positions)?;
    check_body("diagram", None, &body, Vec::new())
}

/// Check a whole body, which may already have been checked before, against the
/// one it replaces.
pub fn check_body(
    diagram_type: &str,
    before: Option<&str>,
    body: &str,
    components: Vec<PlacedComponent>,
) -> Result<Checked, String> {
    let fields = DiagramFields {
        diagram_type: diagram_type.into(),
        title: "checked apart".into(),
        body: body.into(),
        ..DiagramFields::default()
    };
    fields.validate().map_err(|e| format!("its {e}"))?;
    let mut checked = match is_diagram(diagram_type) {
        true => check_bpmn(before, body)?,
        false => check_mermaid(before, body)?,
    };
    checked.parts = match before {
        Some(before) => list_parts(before, &checked.body, is_diagram(diagram_type)),
        None => component_parts(&checked.body, &components),
    };
    checked.components = components;
    Ok(checked)
}

/// What the operator already agreed to when sending the message.
#[derive(Debug, Clone, Default)]
pub struct Agreed {
    /// Components attached to the message.
    pub components: HashSet<String>,
    /// Changes to this diagram were allowed. Never removals, and never a
    /// difference that no other part explains.
    pub changes: bool,
}

/// Whether the operator must tick `part`: it alters something that is there,
/// or places a component the operator did not attach.
pub fn needs_approval(part: &Part, placed: &[PlacedComponent], agreed: &Agreed) -> bool {
    let is_attached = || {
        let element = part.id.strip_prefix("component:").unwrap_or_default();
        let used = placed.iter().find(|p| p.element_id == element);
        used.is_some_and(|p| agreed.components.contains(&p.component_id))
    };
    let is_strange = part.kind == PartKind::Component && !is_attached();
    match part.action {
        Action::Added => is_strange,
        Action::Changed => is_strange || !agreed.changes || part.kind == PartKind::OtherText,
        Action::Removed => true,
    }
}

/// `body` with the used components on their elements, once it is clear that
/// the helper wrote no link itself.
fn place(
    diagram_type: &str,
    before: Option<&str>,
    body: String,
    uses: &[ComponentUse],
    library: &HashMap<String, Component>,
) -> Result<(String, Vec<PlacedComponent>), String> {
    let kind = is_uml(diagram_type).then(|| detect_kind(&body)).flatten();
    let Some(MermaidKind::Uml(kind)) = kind else {
        return match uses.is_empty() {
            true => Ok((body, Vec::new())),
            false => Err("this kind of diagram cannot use shared components".into()),
        };
    };
    let Some(after) = read_uml(kind, &body) else {
        // Refused with its reason by the checks on the whole body.
        return Ok((body, Vec::new()));
    };
    let before = before.and_then(|b| read_uml(kind, b));
    check_links(before.as_ref(), &after)?;
    write(kind, &body, uses, library)
}

fn passed(body: String, needs_layout: bool, findings: Vec<ScanFinding>) -> Checked {
    Checked {
        body,
        parts: Vec::new(),
        components: Vec::new(),
        needs_layout,
        findings,
    }
}

fn check_mermaid(before: Option<&str>, body: &str) -> Result<Checked, String> {
    let kind = detect_kind(body).ok_or("it is not a kind of diagram the editor has")?;
    if before.is_some_and(|b| detect_kind(b) != Some(kind)) {
        return Err("it changes what kind of diagram it is".into());
    }
    match kind {
        MermaidKind::Uml(kind) => {
            let doc = read_uml(kind, body).ok_or("the diagram cannot be opened in the editor")?;
            if contains_itself(&doc) {
                return Err("an element is inside itself".into());
            }
        }
        _ => {
            let mut markers = body.split('\n').filter_map(kind_marker);
            if markers.any(|m| matches!(m, "activity" | "deployment")) {
                return Err(
                    "it is marked as an activity or deployment diagram but is not one".into(),
                );
            }
        }
    }
    Ok(passed(body.to_string(), false, note_scan_findings(body)))
}

/// The canvas would lose elements that are inside each other.
fn contains_itself(doc: &UmlDoc) -> bool {
    let parent = |e: &Element| e.parent.clone();
    let parents: HashMap<&str, Option<String>> = doc
        .elements
        .iter()
        .map(|e| (e.id.as_str(), parent(e)))
        .collect();
    doc.elements.iter().any(|e| {
        let up = |id: &String| parents.get(id.as_str()).cloned().flatten();
        std::iter::successors(e.parent.clone(), up)
            .take(parents.len() + 1)
            .any(|id| id == e.id)
    })
}

fn check_bpmn(before: Option<&str>, body: &str) -> Result<Checked, String> {
    let is_drawn = before.is_some() || has_layout(body);
    let validator = BpmnValidator::shared().map_err(reason)?;
    let validated = match is_drawn {
        true => validator.validate(body, ScanMode::Report),
        false => validator.validate_model(body, ScanMode::Report),
    };
    let validated = validated.map_err(|e| match e {
        Rejection::DiMissing(_) if !has_layout(body) => "it removes the diagram's layout".into(),
        other => reason(other),
    })?;
    if is_drawn {
        // The operator may have drawn a diagram that already breaks a rule.
        let problems = |xml: &str| layout_problems(xml).map_err(reason);
        let old = before.map(problems).transpose()?.unwrap_or_default();
        let new: BTreeSet<String> = problems(&validated.xml)?;
        let new: Vec<&str> = new.difference(&old).map(String::as_str).take(3).collect();
        if !new.is_empty() {
            return Err(new.join("; "));
        }
    }
    Ok(passed(validated.xml, !is_drawn, validated.findings))
}

fn reason(rejection: Rejection) -> String {
    let mut text = rejection.to_string();
    for detail in rejection.reasons().iter().take(3) {
        text.push_str(&format!("; {detail}"));
    }
    text
}

/// The component links of a new diagram, which the operator may have to tick.
pub fn component_parts(body: &str, components: &[PlacedComponent]) -> Vec<Part> {
    let doc = match detect_kind(body) {
        Some(MermaidKind::Uml(kind)) => read_uml(kind, body),
        _ => None,
    };
    let part = |placed: &PlacedComponent| {
        let id = &placed.element_id;
        let element = doc.as_ref().and_then(|d| d.element(id));
        let title = element.map_or_else(|| titled("element", id), |e| titled(e.shape, &e.label));
        let name = format!("shared component of {title}");
        let text = format!("{} at {}", placed.component_id, placed.values_revision);
        Part::new(PartKind::Component, Action::Added, id, name).texts(None, Some(&text))
    };
    components.iter().map(part).collect()
}
