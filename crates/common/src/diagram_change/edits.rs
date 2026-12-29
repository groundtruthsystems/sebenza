//! Exact find-and-replace edits on a diagram's body.

use crate::domain::note_codec::normalize_newlines;
use crate::domain::shared_diagram::MAX_BODY_BYTES;
use serde::Deserialize;

/// Replace the one place `find` occurs with `replace`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub find: String,
    pub replace: String,
}

/// `body` with every edit made at once, or why they cannot be. `split` is the
/// marker that ended each piece of a long line in the copy the edits were
/// written against; it is not part of the diagram.
pub fn apply_edits(body: &str, edits: &[Edit], split: &str) -> Result<String, String> {
    let body = normalize_newlines(body);
    let clean = |text: &str| {
        let joined = normalize_newlines(text).replace(&format!("{split}\n"), "");
        joined.replace(split, "")
    };
    if edits.is_empty() {
        return Err("it has no edits".into());
    }
    let mut places = Vec::new();
    for (number, edit) in edits.iter().enumerate() {
        let number = number + 1;
        let find = clean(&edit.find);
        let at = match body.find(&find) {
            _ if find.is_empty() => return Err(format!("edit {number} has nothing to find")),
            None => {
                return Err(format!(
                    "the text edit {number} looks for is not in the diagram"
                ));
            }
            Some(at) => at,
        };
        let next = at + find.chars().next().map_or(1, char::len_utf8);
        if body[next..].contains(&find) {
            return Err(format!(
                "the text edit {number} looks for is in the diagram more than once"
            ));
        }
        places.push((at..at + find.len(), clean(&edit.replace)));
    }
    places.sort_by_key(|(range, _)| range.start);
    if places.windows(2).any(|w| w[0].0.end > w[1].0.start) {
        return Err("two edits change the same text".into());
    }
    let mut out = String::new();
    let mut from = 0;
    for (range, replace) in places {
        out.push_str(&body[from..range.start]);
        out.push_str(&replace);
        from = range.end;
    }
    out.push_str(&body[from..]);
    if out.len() > MAX_BODY_BYTES {
        return Err(format!(
            "the changed diagram is over {MAX_BODY_BYTES} bytes"
        ));
    }
    match out == body {
        true => Err("it changes nothing".into()),
        false => Ok(out),
    }
}
