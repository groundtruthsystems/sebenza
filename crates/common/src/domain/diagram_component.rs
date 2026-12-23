//! A reusable diagram component: its fields, limits and content hashes
//! (track `uml_diagram_library_20261222`, FR-15, FR-16).
//!
//! One validator serves both directions. A save cleans its text first
//! ([`ComponentFields::cleaned`]) and is refused over a limit; a file that
//! breaks one is reported as unreadable, never repaired.

use crate::services::content_scan::{ScanFinding, note_scan_findings};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashSet};

/// The file format written, and the newest one read. Any field change
/// raises it.
pub const COMPONENT_SCHEMA_VERSION: u64 = 1;
/// Largest component file, and largest request that carries one, in bytes.
pub const MAX_COMPONENT_BYTES: usize = 64 * 1024;
/// Longest name, in characters.
pub const MAX_NAME_CHARS: usize = 120;
/// Longest stereotype, in characters.
pub const MAX_STEREOTYPE_CHARS: usize = 40;
/// Longest description, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 1_000;
/// Most tags on one component.
pub const MAX_TAGS: usize = 10;
/// Longest tag, in characters.
pub const MAX_TAG_CHARS: usize = 40;
/// Most properties on one component.
pub const MAX_PROPERTIES: usize = 20;
/// Longest property key, in characters.
pub const MAX_PROPERTY_KEY_CHARS: usize = 40;
/// Longest property value, in characters.
pub const MAX_PROPERTY_VALUE_CHARS: usize = 200;

/// The UML types that can be saved. Control glyphs and notes cannot.
pub const COMPONENT_TYPES: &[&str] = &[
    "swimlane",
    "action",
    "object",
    "send",
    "receive",
    "node",
    "device",
    "environment",
    "artifact",
    "component",
    "database",
    "interface",
];

/// Property keys that would reach an object's prototype in the browser.
const RESERVED_KEYS: &[&str] = &["__proto__", "constructor", "prototype"];

/// What the operator edits: everything but the id and the timestamps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComponentFields {
    pub uml_type: String,
    pub name: String,
    pub stereotype: String,
    pub description: String,
    pub tags: Vec<String>,
    pub properties: BTreeMap<String, String>,
}

/// The first rule a component breaks. `field` and `message` are fixed
/// literals, so both may be logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{field} {message}")]
pub struct FieldError {
    pub field: &'static str,
    pub message: &'static str,
}

impl ComponentFields {
    /// These fields as they are saved: outer spaces trimmed, and empty or
    /// repeated tags dropped, ignoring case. Refuses property keys that
    /// become equal, since one of the two values would be lost.
    pub fn cleaned(self) -> Result<ComponentFields, FieldError> {
        let trim = |s: String| s.trim().to_string();
        let count = self.properties.len();
        let properties: BTreeMap<String, String> = self
            .properties
            .into_iter()
            .map(|(k, v)| (trim(k), trim(v)))
            .collect();
        ensure(
            properties.len() == count,
            "properties",
            "has the same key twice",
        )?;
        Ok(ComponentFields {
            uml_type: self.uml_type,
            name: trim(self.name),
            stereotype: trim(self.stereotype),
            description: trim(self.description),
            tags: cleaned_tags(self.tags),
            properties,
        })
    }

    /// Check every field against its rule and limit.
    pub fn validate(&self) -> Result<(), FieldError> {
        ensure(
            COMPONENT_TYPES.contains(&self.uml_type.as_str()),
            "umlType",
            "is not a UML type that can be saved",
        )?;
        ensure(!self.name.trim().is_empty(), "name", "is required")?;
        one_line("name", &self.name, MAX_NAME_CHARS)?;
        one_line("stereotype", &self.stereotype, MAX_STEREOTYPE_CHARS)?;
        ensure(
            !self.stereotype.contains(['«', '»', ',']),
            "stereotype",
            "cannot contain «, » or a comma",
        )?;
        description_rule(&self.description)?;
        tags_rule(&self.tags)?;
        self.validate_properties()
    }

    fn validate_properties(&self) -> Result<(), FieldError> {
        const FIELD: &str = "properties";
        ensure(
            self.properties.len() <= MAX_PROPERTIES,
            FIELD,
            "are too many",
        )?;
        for (key, value) in &self.properties {
            ensure(!key.trim().is_empty(), FIELD, "has an empty key")?;
            ensure(!key.contains(':'), FIELD, "has a key with a colon")?;
            ensure(
                !RESERVED_KEYS.contains(&key.trim()),
                FIELD,
                "has a reserved key",
            )?;
            one_line(FIELD, key, MAX_PROPERTY_KEY_CHARS)?;
            one_line(FIELD, value, MAX_PROPERTY_VALUE_CHARS)?;
        }
        Ok(())
    }

    /// Every sensitive-content hit, with the field it is in. A property is
    /// scanned as the `key: value` line a diagram writes.
    pub fn scan(&self) -> Vec<(&'static str, ScanFinding)> {
        let properties = self.properties.iter().map(|(k, v)| format!("{k}: {v}"));
        [
            ("name", self.name.clone()),
            ("stereotype", self.stereotype.clone()),
            ("description", self.description.clone()),
            ("tags", self.tags.join("\n")),
            ("properties", properties.collect::<Vec<_>>().join("\n")),
        ]
        .into_iter()
        .flat_map(|(field, text)| {
            note_scan_findings(&text)
                .into_iter()
                .map(move |f| (field, f))
        })
        .collect()
    }

    /// What must be unique in the library: the type, and the name ignoring
    /// case and spacing.
    pub fn unique_key(&self) -> (String, String) {
        let words: Vec<&str> = self.name.split_whitespace().collect();
        (self.uml_type.clone(), words.join(" ").to_lowercase())
    }
}

pub(crate) fn ensure(
    ok: bool,
    field: &'static str,
    message: &'static str,
) -> Result<(), FieldError> {
    match ok {
        true => Ok(()),
        false => Err(FieldError { field, message }),
    }
}

fn within(field: &'static str, text: &str, max: usize) -> Result<(), FieldError> {
    ensure(text.chars().count() <= max, field, "is too long")
}

/// One line of at most `max` characters. Control characters are refused
/// with the line ends, since they can rewrite a terminal's output.
pub(crate) fn one_line(field: &'static str, text: &str, max: usize) -> Result<(), FieldError> {
    within(field, text, max)?;
    ensure(
        !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')),
        field,
        "must be one line without control characters",
    )
}

/// The rule of an optional description, which may have several lines.
pub(crate) fn description_rule(text: &str) -> Result<(), FieldError> {
    within("description", text, MAX_DESCRIPTION_CHARS)?;
    ensure(
        !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')),
        "description",
        "has a control character",
    )
}

/// `tags` trimmed, without empty ones or repeats, ignoring case.
pub(crate) fn cleaned_tags(tags: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    tags.into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty() && seen.insert(t.to_lowercase()))
        .collect()
}

pub(crate) fn tags_rule(tags: &[String]) -> Result<(), FieldError> {
    ensure(tags.len() <= MAX_TAGS, "tags", "are too many")?;
    tags.iter()
        .try_for_each(|tag| one_line("tags", tag, MAX_TAG_CHARS))
}

/// One stored component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub id: String,
    pub fields: ComponentFields,
    pub created_at: String,
    pub updated_at: String,
    /// Another component of this type has the same name, which only a hand
    /// edit can cause. Never stored.
    pub duplicate_name: bool,
}

impl Component {
    /// The token an edit or delete must send: SHA-1 over every stored field
    /// but the timestamps, so a hand edit changes it too.
    pub fn revision(&self) -> String {
        let f = &self.fields;
        sorted_hash([
            ("schemaVersion", json!(COMPONENT_SCHEMA_VERSION)),
            ("id", json!(self.id)),
            ("umlType", json!(f.uml_type)),
            ("name", json!(f.name)),
            ("stereotype", json!(f.stereotype)),
            ("description", json!(f.description)),
            ("tags", json!(f.tags)),
            ("properties", json!(f.properties)),
        ])
    }

    /// The hash of what is copied into diagrams: name, stereotype and
    /// properties. Notes store it, so its form must never change, whatever
    /// happens to [`COMPONENT_SCHEMA_VERSION`].
    pub fn values_revision(&self) -> String {
        sorted_hash([
            ("name", json!(self.fields.name)),
            ("stereotype", json!(self.fields.stereotype)),
            ("properties", json!(self.fields.properties)),
        ])
    }
}

/// SHA-1 of `pairs` as compact JSON with sorted keys. A concurrency token,
/// not an integrity control.
pub(crate) fn sorted_hash<const N: usize>(pairs: [(&str, Value); N]) -> String {
    let sorted: BTreeMap<&str, Value> = pairs.into();
    hex::encode(Sha1::digest(json!(sorted).to_string().as_bytes()))
}

/// The JSON file as written.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ComponentFile {
    schema_version: u64,
    id: String,
    uml_type: String,
    name: String,
    #[serde(default)]
    stereotype: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    properties: BTreeMap<String, String>,
    created_at: String,
    updated_at: String,
}

/// The file text of `component`.
pub fn encode(component: &Component) -> serde_json::Result<String> {
    let f = component.fields.clone();
    let file = ComponentFile {
        schema_version: COMPONENT_SCHEMA_VERSION,
        id: component.id.clone(),
        uml_type: f.uml_type,
        name: f.name,
        stereotype: f.stereotype,
        description: f.description,
        tags: f.tags,
        properties: f.properties,
        created_at: component.created_at.clone(),
        updated_at: component.updated_at.clone(),
    };
    serde_json::to_string_pretty(&file).map(|text| text + "\n")
}

/// The component in `text`, read from the file named after `id`, or why it
/// cannot be used. The reason never quotes the file.
pub fn decode(id: &str, text: &str) -> Result<Component, String> {
    let value: Value = serde_json::from_str(text).map_err(|_| "is not valid JSON")?;
    match value["schemaVersion"].as_u64() {
        Some(COMPONENT_SCHEMA_VERSION) => {}
        Some(v) if v > COMPONENT_SCHEMA_VERSION => {
            return Err("was written by a newer version of Sebenza".into());
        }
        _ => return Err("has no supported schemaVersion".into()),
    }
    let file: ComponentFile =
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
    let fields = ComponentFields {
        uml_type: file.uml_type,
        name: file.name,
        stereotype: file.stereotype,
        description: file.description,
        tags: file.tags,
        properties: file.properties,
    };
    fields
        .validate()
        .map_err(|e| format!("breaks a rule: {e}"))?;
    Ok(Component {
        id: file.id,
        fields,
        created_at: file.created_at,
        updated_at: file.updated_at,
        duplicate_name: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Component {
        Component {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".into(),
            fields: ComponentFields {
                uml_type: "swimlane".into(),
                name: "Sangoma".into(),
                stereotype: "voice".into(),
                description: "The PBX".into(),
                tags: vec!["pbx".into()],
                properties: [("site".to_string(), "Demo".to_string())].into(),
            },
            created_at: "2026-12-22T10:00:00Z".into(),
            updated_at: "2026-12-22T10:00:00Z".into(),
            duplicate_name: false,
        }
    }

    #[test]
    fn the_file_form_round_trips() {
        let c = sample();
        assert_eq!(decode(&c.id, &encode(&c).unwrap()), Ok(c));
    }

    // Notes store the values revision, so this literal must never change.
    #[test]
    fn the_values_revision_has_a_fixed_form() {
        let text = r#"{"name":"Sangoma","properties":{"site":"Demo"},"stereotype":"voice"}"#;
        let expected = hex::encode(Sha1::digest(text.as_bytes()));
        assert_eq!(sample().values_revision(), expected);
    }

    #[test]
    fn each_revision_covers_its_own_fields() {
        let base = sample();
        let mut touched = base.clone();
        touched.updated_at = "2027-01-01T00:00:00Z".into();
        assert_eq!(touched.revision(), base.revision(), "timestamps are out");
        let mut described = base.clone();
        described.fields.description = "Other".into();
        assert_ne!(described.revision(), base.revision());
        assert_eq!(described.values_revision(), base.values_revision());
        let mut renamed = base.clone();
        renamed.fields.name = "Asterisk".into();
        assert_ne!(renamed.revision(), base.revision());
        assert_ne!(renamed.values_revision(), base.values_revision());
    }

    #[test]
    fn cleaning_trims_and_drops_repeated_tags() {
        let fields = ComponentFields {
            name: "  Sangoma ".into(),
            tags: vec![" PBX".into(), "pbx".into(), " ".into(), "voice".into()],
            properties: [(" site ".to_string(), " Demo ".to_string())].into(),
            ..sample().fields
        };
        let clean = fields.cleaned().unwrap();
        assert_eq!(clean.name, "Sangoma");
        assert_eq!(clean.tags, ["PBX", "voice"]);
        assert_eq!(clean.properties["site"], "Demo");
        let clash = ComponentFields {
            properties: [("a", "1"), (" a", "2")]
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .into(),
            ..sample().fields
        };
        assert_eq!(clash.cleaned().unwrap_err().field, "properties");
    }
}
