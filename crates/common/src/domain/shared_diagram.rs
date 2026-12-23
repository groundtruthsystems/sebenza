//! A shared diagram: a whole UML or BPMN diagram kept outside any inbox item
//! (track `shared_diagram_space_20261223`, FR-01). Its fields, limits,
//! revision and file form.
//!
//! One validator serves both directions, as for library components: a save
//! is refused over a limit, and a file that breaks one is reported as
//! unusable, never repaired. Whether a BPMN body is valid BPMN is checked on
//! save only (see `services::diagram_space`), so listing stays cheap.

use crate::domain::diagram_component::{
    FieldError, cleaned_tags, description_rule, ensure, one_line, sorted_hash, tags_rule,
};
use crate::domain::note_codec::{
    MAX_DIAGRAM_BYTES, MAX_TITLE_CHARS, is_diagram, is_uml, normalize_newlines,
};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The file format written, and the newest one read. Any field change
/// raises it.
pub const SHARED_DIAGRAM_SCHEMA_VERSION: u64 = 1;
/// Largest body, in UTF-8 bytes: the cap of both note types it can become.
pub const MAX_BODY_BYTES: usize = MAX_DIAGRAM_BYTES;
/// Largest file: a body whose every byte is escaped, plus the other fields.
pub const MAX_FILE_BYTES: usize = 2 * MAX_BODY_BYTES + 8 * 1024;

/// What the operator edits: everything but the id and the timestamps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiagramFields {
    /// The note type an import becomes: `uml` or `diagram`.
    pub diagram_type: String,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub body: String,
}

impl DiagramFields {
    /// These fields as they are saved: outer spaces trimmed, repeated tags
    /// dropped, and line ends turned into LF. The body is not trimmed.
    pub fn cleaned(self) -> DiagramFields {
        DiagramFields {
            diagram_type: self.diagram_type,
            title: self.title.trim().to_string(),
            description: normalize_newlines(self.description.trim()),
            tags: cleaned_tags(self.tags),
            body: normalize_newlines(&self.body),
        }
    }

    /// Check every field against its rule and limit.
    pub fn validate(&self) -> Result<(), FieldError> {
        ensure(
            is_uml(&self.diagram_type) || is_diagram(&self.diagram_type),
            "type",
            "must be uml or diagram",
        )?;
        ensure(!self.title.trim().is_empty(), "title", "is required")?;
        one_line("title", &self.title, MAX_TITLE_CHARS)?;
        description_rule(&self.description)?;
        tags_rule(&self.tags)?;
        ensure(!self.body.trim().is_empty(), "body", "is required")?;
        ensure(self.body.len() <= MAX_BODY_BYTES, "body", "is over 128 KiB")?;
        // Also what keeps JSON escaping within twice the body's size.
        ensure(
            !self
                .body
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t')),
            "body",
            "has a control character",
        )
    }
}

/// One stored diagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedDiagram {
    pub id: String,
    pub fields: DiagramFields,
    pub created_at: String,
    pub updated_at: String,
}

impl SharedDiagram {
    /// The token an edit or delete must send: SHA-1 over every stored field
    /// but the timestamps, so a hand edit changes it too.
    pub fn revision(&self) -> String {
        let f = &self.fields;
        sorted_hash([
            ("schemaVersion", json!(SHARED_DIAGRAM_SCHEMA_VERSION)),
            ("id", json!(self.id)),
            ("type", json!(f.diagram_type)),
            ("title", json!(f.title)),
            ("description", json!(f.description)),
            ("tags", json!(f.tags)),
            ("body", json!(f.body)),
        ])
    }
}

/// The JSON file as written.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DiagramFile {
    schema_version: u64,
    id: String,
    #[serde(rename = "type")]
    diagram_type: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    body: String,
    created_at: String,
    updated_at: String,
}

/// The file text of `diagram`.
pub fn encode(diagram: &SharedDiagram) -> serde_json::Result<String> {
    let f = diagram.fields.clone();
    let file = DiagramFile {
        schema_version: SHARED_DIAGRAM_SCHEMA_VERSION,
        id: diagram.id.clone(),
        diagram_type: f.diagram_type,
        title: f.title,
        description: f.description,
        tags: f.tags,
        body: f.body,
        created_at: diagram.created_at.clone(),
        updated_at: diagram.updated_at.clone(),
    };
    serde_json::to_string_pretty(&file).map(|text| text + "\n")
}

/// The diagram in `text`, read from the file named after `id`, or why it
/// cannot be used. The reason never quotes the file.
pub fn decode(id: &str, text: &str) -> Result<SharedDiagram, String> {
    let value: Value = serde_json::from_str(text).map_err(|_| "is not valid JSON")?;
    match value["schemaVersion"].as_u64() {
        Some(SHARED_DIAGRAM_SCHEMA_VERSION) => {}
        Some(v) if v > SHARED_DIAGRAM_SCHEMA_VERSION => {
            return Err("was written by a newer version of Sebenza".into());
        }
        _ => return Err("has no supported schemaVersion".into()),
    }
    let file: DiagramFile =
        serde_json::from_value(value).map_err(|_| "has a missing, unknown or wrong field")?;
    if file.id != id {
        return Err("has an id that does not match its file name".into());
    }
    if [&file.created_at, &file.updated_at]
        .iter()
        .any(|t| DateTime::parse_from_rfc3339(t).is_err())
    {
        return Err("has a timestamp that is not a date".into());
    }
    let fields = DiagramFields {
        diagram_type: file.diagram_type,
        title: file.title,
        description: file.description,
        tags: file.tags,
        body: file.body,
    };
    fields
        .validate()
        .map_err(|e| format!("breaks a rule: {e}"))?;
    Ok(SharedDiagram {
        id: file.id,
        fields,
        created_at: file.created_at,
        updated_at: file.updated_at,
    })
}
