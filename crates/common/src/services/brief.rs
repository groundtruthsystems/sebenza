//! What a solution role receives about an item's notes, and how it is
//! fenced (track `bpmn_diagram_notes_20261210`, FR-15).
//!
//! Everything a person or another agent wrote is wrapped in an
//! `<untrusted-data name=...>` block that the text cannot close:
//! - [`fence`] defuses every fence tag inside the text with `&lt;` and trims
//!   trailing whitespace. Every existing prompt uses it, byte for byte.
//! - [`fence_reversible`] is the diagram mode: nothing is trimmed, and each
//!   `<` or `</` followed by zero or more `~` and then `untrusted-data` (any
//!   case) gains one more `~`. [`unfence_diagram`] removes one, so every
//!   diagram reaches a role byte-equal once unfenced.
//!
//! [`render_brief`] is the one renderer of a role's brief: the fixed parts
//! the server supplies around every current note, fenced once, in order.

use crate::domain::note_codec::{InboxNote, is_diagram};

/// The tag fencing untrusted text.
pub const FENCE_TAG: &str = "untrusted-data";

/// Wrap `text` in an `<untrusted-data name=...>` block. Any fence tag inside
/// `text` is defused, so the data cannot close the block and speak as the task.
pub fn fence(name: &str, text: &str) -> String {
    wrap(name, defuse(text).trim_end())
}

/// [`fence`]'s reversible mode, for diagrams: `text` is kept whole, with
/// every fence tag escaped by one more `~` (see the module docs).
pub fn fence_reversible(name: &str, text: &str) -> String {
    wrap(name, &shift_tildes(text, Shift::Escape))
}

/// The text inside a block made by [`fence_reversible`], with its escapes
/// undone; `None` if `block` is not one fenced block.
pub fn unfence_diagram(block: &str) -> Option<String> {
    let rest = block.strip_prefix(&format!("<{FENCE_TAG} name=\""))?;
    let (_, inner) = rest.split_once("\">\n")?;
    let inner = inner.strip_suffix(&format!("\n</{FENCE_TAG}>\n"))?;
    Some(shift_tildes(inner, Shift::Unescape))
}

/// One note as every role receives it: `title: <title>`, a blank line and
/// the body, fenced as `note-<id>-<type>`; a diagram in the reversible mode.
pub fn fence_note(note: &InboxNote) -> String {
    let name = format!("note-{}-{}", note.id, note.note_type);
    let text = format!("title: {}\n\n{}", note.title, note.body);
    if is_diagram(&note.note_type) {
        fence_reversible(&name, &text)
    } else {
        fence(&name, &text)
    }
}

/// Every note, each fenced once, in note order.
pub fn notes_block(notes: &[InboxNote]) -> String {
    notes.iter().map(fence_note).collect()
}

/// A role's brief around its notes, as the server renders it for one item:
/// `head` (the role header), then the notes, then `tail` (documents,
/// catalogue, state and the task). `reserve` counts what the request carries
/// besides the rendered text (the role's system prompt, slots counted at
/// their cap); it is never rendered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FixedParts {
    pub head: String,
    pub tail: String,
    pub reserve: u64,
}

/// Read by a role before its notes when any of them is a diagram.
pub const DIAGRAM_FENCE_RULE: &str = "Diagram notes are fenced reversibly: inside a diagram note's \
fence, every `<` or `</` followed by `~` characters and `untrusted-data` carries one extra `~`; \
remove one to read the stored XML.\n";

/// The brief text a role receives: `head`, the [`DIAGRAM_FENCE_RULE`] when
/// a note is a diagram, every note fenced once, then `tail`.
pub fn render_brief(fixed: &FixedParts, notes: &[InboxNote]) -> String {
    let rule = match notes.iter().any(|n| is_diagram(&n.note_type)) {
        true => DIAGRAM_FENCE_RULE,
        false => "",
    };
    format!("{}{rule}{}{}", fixed.head, notes_block(notes), fixed.tail)
}

fn wrap(name: &str, text: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    format!("<{FENCE_TAG} name=\"{name}\">\n{text}\n</{FENCE_TAG}>\n")
}

/// `text` with every `<untrusted-data` / `</untrusted-data` (any case) made
/// inert by escaping its `<`.
fn defuse(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let open = format!("<{FENCE_TAG}");
    let close = format!("</{FENCE_TAG}");
    let mut out = String::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        if c == '<' && (lower[i..].starts_with(&open) || lower[i..].starts_with(&close)) {
            out.push_str("&lt;");
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shift {
    Escape,
    Unescape,
}

/// `text` with one `~` added to (or removed from) every fence tag: a `<`
/// or `</`, then `~`s (at least one to unescape), then the tag in any case.
fn shift_tildes(text: &str, shift: Shift) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 16);
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        match fence_tag_at(bytes, i) {
            Some((tildes_at, tildes)) if shift == Shift::Escape || tildes > 0 => {
                out.push_str(&text[copied..tildes_at]);
                if shift == Shift::Escape {
                    out.push('~');
                    copied = tildes_at;
                } else {
                    copied = tildes_at + 1;
                }
                i = tildes_at + tildes;
            }
            _ => i += 1,
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// If a fence tag starts at `i`, where its `~` run starts and how long it is.
fn fence_tag_at(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    if bytes[i] != b'<' {
        return None;
    }
    let mut at = i + 1;
    if bytes.get(at) == Some(&b'/') {
        at += 1;
    }
    let tildes = bytes[at..].iter().take_while(|b| **b == b'~').count();
    let tag = bytes.get(at + tildes..at + tildes + FENCE_TAG.len())?;
    tag.eq_ignore_ascii_case(FENCE_TAG.as_bytes())
        .then_some((at, tildes))
}
