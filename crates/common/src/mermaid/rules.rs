//! Text rules shared with the canvas: JavaScript's idea of white space, the
//! entity codes labels are written with, and the limits on element values.

use super::uml::Link;
use crate::util::id::is_ulid;
use serde_json::{Map, Value, json};

/// Longest element name, in characters.
pub const MAX_LABEL: usize = 120;
/// Longest note, guard or protocol, in characters.
pub const MAX_TEXT: usize = 500;
const MAX_STEREOTYPE: usize = 40;
const MAX_PROPERTIES: usize = 20;
const MAX_PROPERTY_KEY: usize = 40;
const MAX_PROPERTY_VALUE: usize = 200;
const RESERVED_KEYS: &[&str] = &["__proto__", "constructor", "prototype"];

const ENTITIES: [(&str, char); 5] = [
    ("#35;", '#'),
    ("#37;", '%'),
    ("#quot;", '"'),
    ("#171;", '«'),
    ("#187;", '»'),
];

/// JavaScript's `\s`, which differs from Rust's at U+0085 and U+FEFF.
pub fn is_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

pub fn trim_start(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// What a JavaScript `.` does not match.
pub fn has_line_end(text: &str) -> bool {
    text.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
}

/// The leading `\w+` of `text`, and the rest.
pub fn word(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

/// Free text as a label holds it: one line, with the characters that could
/// form a type word, a directive or the end of the label as entity codes.
pub fn encode(text: &str) -> String {
    let words: Vec<&str> = text.split(is_space).filter(|w| !w.is_empty()).collect();
    let mut out = String::new();
    for c in words.join(" ").chars() {
        match ENTITIES.iter().find(|(_, plain)| *plain == c) {
            Some((code, _)) => out.push_str(code),
            None => out.push(c),
        }
    }
    out
}

/// The text a label's entity codes stand for, in one pass.
pub fn decode(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('#') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = ENTITIES.iter().find(|(code, _)| rest.starts_with(code));
        let (len, c) = found.map_or((1, '#'), |(code, c)| (code.len(), *c));
        out.push(c);
        rest = &rest[len..];
    }
    out + rest
}

/// One line of at most `max` characters.
pub fn is_line(text: &str, max: usize) -> bool {
    let breaks = |c: char| matches!(c, '\0'..='\u{1f}' | '\u{7f}' | '\u{2028}' | '\u{2029}');
    text.chars().count() <= max && !text.contains(breaks)
}

pub fn is_stereotype(text: &str) -> bool {
    !text.contains(['«', '»', ',']) && is_line(text, MAX_STEREOTYPE)
}

/// `key: value` as its two parts.
pub fn split_property(line: &str) -> Option<(&str, &str)> {
    let (key, rest) = line.split_once(':')?;
    let value = rest.strip_prefix(' ')?;
    (!key.is_empty()).then_some((key, value))
}

fn are_properties(lines: &[String]) -> bool {
    let mut keys = std::collections::HashSet::new();
    lines.len() <= MAX_PROPERTIES
        && lines.iter().all(|line| {
            split_property(line).is_some_and(|(key, value)| {
                let name = trim(key);
                !name.is_empty()
                    && !RESERVED_KEYS.contains(&name)
                    && is_line(key, MAX_PROPERTY_KEY)
                    && is_line(value, MAX_PROPERTY_VALUE)
                    && keys.insert(key.to_string())
            })
        })
}

/// The value of an `element` line, or `None` if any part of it is unknown.
pub fn read_element(json: &str) -> Option<(Vec<String>, Option<Link>)> {
    let value: Value = serde_json::from_str(json).ok()?;
    let fields = only_fields(&value, &["properties", "component"])?;
    let properties: Vec<String> = match fields.get("properties") {
        None => Vec::new(),
        Some(list) => serde_json::from_value(list.clone()).ok()?,
    };
    if !are_properties(&properties) {
        return None;
    }
    let component = match fields.get("component") {
        None => None,
        Some(link) => Some(read_link(link)?),
    };
    Some((properties, component))
}

fn read_link(value: &Value) -> Option<Link> {
    let fields = only_fields(value, &["id", "valuesRevision"])?;
    let id = fields.get("id")?.as_str()?;
    let revision = fields.get("valuesRevision")?.as_str()?;
    let is_sha1 = revision.len() == 40
        && revision
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (is_ulid(&id.to_ascii_uppercase()) && is_sha1).then(|| Link {
        id: id.to_string(),
        values_revision: revision.to_string(),
    })
}

fn only_fields<'a>(value: &'a Value, allowed: &[&str]) -> Option<&'a Map<String, Value>> {
    let fields = value.as_object()?;
    fields
        .keys()
        .all(|k| allowed.contains(&k.as_str()))
        .then_some(fields)
}

/// The value of an `element` line, as the canvas writes it: `%` is escaped so
/// no value can spell a directive.
pub fn element_json(properties: &[String], component: Option<&Link>) -> String {
    let mut parts = Vec::new();
    if !properties.is_empty() {
        parts.push(format!("\"properties\":{}", json!(properties)));
    }
    if let Some(link) = component {
        let (id, revision) = (json!(link.id), json!(link.values_revision));
        parts.push(format!(
            "\"component\":{{\"id\":{id},\"valuesRevision\":{revision}}}"
        ));
    }
    format!("{{{}}}", parts.join(",")).replace('%', "\\u0025")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_survive_encoding_once() {
        for text in ["50% «done» \"x\" #35;", "#quot;", "plain", "a#b"] {
            let coded = encode(text);
            assert!(!coded.contains(['%', '«', '»', '"']), "{coded}");
            assert_eq!(decode(&coded), text);
        }
        assert_eq!(encode(" a \n b "), "a b");
        assert_eq!(decode("#35;quot;"), "#quot;", "one pass only");
    }

    #[test]
    fn an_element_line_round_trips_without_a_percent_sign() {
        let properties = vec!["load: 50%%{x}".to_string()];
        let link = Link {
            id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".into(),
            values_revision: "a".repeat(40),
        };
        let json = element_json(&properties, Some(&link));
        assert!(!json.contains('%'), "{json}");
        assert_eq!(read_element(&json), Some((properties, Some(link))));
        assert_eq!(element_json(&[], None), "{}");
    }
}
