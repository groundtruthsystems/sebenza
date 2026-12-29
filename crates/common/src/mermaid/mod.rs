//! Reads the Mermaid form Sebenza writes UML activity and deployment diagrams
//! in (track `diagram_helper_20261225`).
//!
//! It accepts exactly what the dashboard's canvas accepts, so a diagram saved
//! through the daemon always opens for editing. The canvas's reader in
//! `frontend/src/lib/diagram/mermaid/` is the reference; both run the
//! fixtures in `crates/common/tests/fixtures/mermaid/`.

mod flowchart;
mod rules;
mod uml;

pub use rules::{element_json, encode, split_property};
pub use uml::{Connection, Element, Link, UmlDoc, UmlKind, read_uml};

/// What kind of diagram Mermaid text declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MermaidKind {
    Uml(UmlKind),
    UseCase,
    Flowchart,
    Class,
    State,
    EntityRelationship,
    Sequence,
}

impl MermaidKind {
    /// The kind's name, as the operator reads it.
    pub fn label(self) -> &'static str {
        match self {
            MermaidKind::Uml(kind) => kind.as_str(),
            MermaidKind::UseCase => "use case",
            MermaidKind::Flowchart => "flowchart",
            MermaidKind::Class => "class",
            MermaidKind::State => "state",
            MermaidKind::EntityRelationship => "entity relationship",
            MermaidKind::Sequence => "sequence",
        }
    }
}

/// The kind `src` declares in its first statement, and for a flowchart in its
/// `sebenza:kind` marker. `None` when the canvas has no editor for it.
pub fn detect_kind(src: &str) -> Option<MermaidKind> {
    let lines = || src.split('\n').map(rules::trim);
    let head = lines().find(|l| !l.is_empty() && !l.starts_with("%%"))?;
    let word = head.split(rules::is_space).next()?;
    Some(match word {
        "classDiagram" => MermaidKind::Class,
        "stateDiagram" | "stateDiagram-v2" => MermaidKind::State,
        "erDiagram" => MermaidKind::EntityRelationship,
        "sequenceDiagram" => MermaidKind::Sequence,
        "flowchart" | "graph" => match lines().find_map(kind_marker) {
            None => MermaidKind::Flowchart,
            Some("usecase") => MermaidKind::UseCase,
            Some("activity") => MermaidKind::Uml(UmlKind::Activity),
            Some("deployment") => MermaidKind::Uml(UmlKind::Deployment),
            Some(_) => return None,
        },
        _ => return None,
    })
}

/// The value of a `%% sebenza:kind` line.
pub fn kind_marker(line: &str) -> Option<&str> {
    let rest = rules::trim_start(rules::trim(line).strip_prefix("%%")?);
    let value = rest.strip_prefix("sebenza:kind")?;
    let word = rules::trim_start(value);
    let one_word = !word.is_empty() && !word.contains(rules::is_space);
    (one_word && word.len() < value.len()).then_some(word)
}
