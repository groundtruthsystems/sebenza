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
//!
//! [`admit`] is step 4 of the note pipeline (FR-06, FR-07): for every
//! solution role a [`BriefContext`] names, the brief with the written notes
//! must fit `tokens + max_output <= context_window`, and its rendered prompt
//! must fit the role's byte limit, unless the write does not grow that
//! role's brief (Q3).

use crate::domain::factory::{RoleBudget, Tokenizer};
use crate::domain::note_codec::{InboxNote, is_diagram};
use std::sync::Arc;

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
/// their cap); it is never rendered. `slot` is the part of `reserve` the
/// prompt itself will carry: the variable ask at its cap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FixedParts {
    pub head: String,
    pub tail: String,
    pub reserve: u64,
    pub slot: u64,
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

/// Counts tokens exactly, for a role configured with `tokenizer: exact`.
pub trait TokenCounter: Send + Sync {
    /// The tokens in `text`.
    fn count(&self, text: &str) -> u64;
}

/// One solution role as admission sees it: its name, budget, for an exact
/// tokenizer the counter, and the most bytes its prompt may take to be sent
/// at all (`None`: no byte limit).
#[derive(Clone)]
pub struct BriefRole {
    pub role: String,
    pub budget: RoleBudget,
    pub counter: Option<Arc<dyn TokenCounter>>,
    pub max_prompt_bytes: Option<u64>,
}

impl std::fmt::Debug for BriefRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BriefRole")
            .field("role", &self.role)
            .field("budget", &self.budget)
            .field("counter", &self.counter.is_some())
            .field("max_prompt_bytes", &self.max_prompt_bytes)
            .finish()
    }
}

impl BriefRole {
    /// The tokens of this role's brief with `notes`: the rendered text by
    /// the counter (bytes without one), plus the parts' reserve.
    pub fn tokens(&self, fixed: &FixedParts, notes: &[InboxNote]) -> u64 {
        self.measure(fixed, notes).tokens
    }

    /// The brief with `notes`, rendered once: its tokens (as [`Self::tokens`])
    /// and the bytes of the prompt it becomes, the slot at its cap included.
    pub fn measure(&self, fixed: &FixedParts, notes: &[InboxNote]) -> Measure {
        let text = render_brief(fixed, notes);
        Measure {
            tokens: self.count(&text) + fixed.reserve,
            bytes: text.len() as u64 + fixed.slot,
        }
    }

    /// Tokens of `text` as this role's tokenizer counts them. An exact
    /// tokenizer without a counter falls back to bytes, an upper bound.
    pub fn count(&self, text: &str) -> u64 {
        match (&self.counter, self.budget.tokenizer) {
            (Some(counter), Tokenizer::Exact) => counter.count(text),
            _ => text.len() as u64,
        }
    }

    /// `tokens + max_output <= context_window`, or the refusal.
    pub fn check(&self, tokens: u64) -> Result<(), BudgetExceeded> {
        let b = &self.budget;
        if tokens.saturating_add(b.max_output) <= b.context_window {
            return Ok(());
        }
        Err(BudgetExceeded {
            role: self.role.clone(),
            tokens,
            max_output: b.max_output,
            context_window: b.context_window,
        })
    }

    /// The prompt's `bytes` fit [`Self::max_prompt_bytes`], or the refusal.
    pub fn check_bytes(&self, bytes: u64) -> Result<(), PromptTooLarge> {
        match self.max_prompt_bytes {
            Some(limit) if bytes > limit => Err(PromptTooLarge {
                role: self.role.clone(),
                bytes,
                limit,
            }),
            _ => Ok(()),
        }
    }
}

/// A brief's size by both of admission's limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measure {
    pub tokens: u64,
    pub bytes: u64,
}

/// What the server supplies about an item's roles. Called under the item
/// lock: implementations only read, and never call a locked store method.
pub trait BriefContext: Send + Sync {
    /// The solution roles whose briefs carry the item's notes, with their
    /// budgets; none for an item no solution role reads.
    fn roles(&self, item: &str) -> Result<Vec<BriefRole>, String>;
    /// Role `role`'s brief around its notes, every slot at its cap.
    fn fixed_parts(&self, item: &str, role: &str) -> Result<FixedParts, String>;
}

/// A brief over its role's budget: 422 `item_budget_exceeded`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "the {role}'s brief would need {tokens} tokens plus {max_output} for its output, over its {context_window}-token context window"
)]
pub struct BudgetExceeded {
    pub role: String,
    pub tokens: u64,
    pub max_output: u64,
    pub context_window: u64,
}

impl BudgetExceeded {
    /// The API error code.
    pub const CODE: &'static str = "item_budget_exceeded";

    /// [`Self::CODE`].
    pub fn code(&self) -> &'static str {
        Self::CODE
    }
}

/// A prompt over the most bytes its role can be sent (`MAX_PROMPT_BYTES`,
/// or the argv limit of a CLI that takes the prompt as an argument): 422
/// `item_budget_exceeded`, like a budget refusal.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the {role}'s prompt would be {bytes} bytes, over the {limit} bytes it can be sent")]
pub struct PromptTooLarge {
    pub role: String,
    pub bytes: u64,
    pub limit: u64,
}

impl PromptTooLarge {
    /// [`BudgetExceeded::CODE`].
    pub fn code(&self) -> &'static str {
        BudgetExceeded::CODE
    }
}

/// Why a write was not admitted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdmissionError {
    #[error(transparent)]
    Exceeded(#[from] BudgetExceeded),
    #[error(transparent)]
    PromptTooLarge(#[from] PromptTooLarge),
    /// The context could not render a brief; the write is refused.
    #[error("the role briefs could not be rendered: {0}")]
    Context(String),
}

impl AdmissionError {
    /// The budget refusal, if that is what this is.
    pub fn exceeded(&self) -> Option<&BudgetExceeded> {
        match self {
            AdmissionError::Exceeded(e) => Some(e),
            _ => None,
        }
    }
}

/// Step 4: admit a write that turns the item's notes from `before` into
/// `after`. Every role must fit both limits, except that a role whose brief
/// does not grow is never refused (Q3).
pub fn admit(
    ctx: &dyn BriefContext,
    item: &str,
    before: &[InboxNote],
    after: &[InboxNote],
) -> Result<(), AdmissionError> {
    for role in ctx.roles(item).map_err(AdmissionError::Context)? {
        let fixed = ctx
            .fixed_parts(item, &role.role)
            .map_err(AdmissionError::Context)?;
        let (now, was) = (role.measure(&fixed, after), role.measure(&fixed, before));
        if now.tokens > was.tokens {
            role.check(now.tokens)?;
        }
        if now.bytes > was.bytes {
            role.check_bytes(now.bytes)?;
        }
    }
    Ok(())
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
