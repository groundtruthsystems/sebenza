//! Reading the helper's reply. It is untrusted: anything outside the exact
//! form and limits refuses the whole reply, and nothing raw is kept.

use crate::services::role_runner::ReplyRefused;
use crate::services::role_runner::output::extract_json;
use common::diagram_change::{ComponentUse, Edit};
use common::domain::shared_diagram::MAX_BODY_BYTES;
use common::services::content_scan::likely_phi;
use common::services::inbox_convert::redact_secrets;
use serde::Deserialize;

/// Largest reply read at all.
pub const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
/// Longest helper message kept.
pub const MAX_MESSAGE_BYTES: usize = 32 * 1024;
const MAX_PROPOSALS: usize = 10;
/// Most edits or component uses in one proposal.
const MAX_ENTRIES: usize = 500;
/// Largest body, title and edits of all proposals together.
const MAX_TOTAL_BYTES: usize = 512 * 1024;

const CUT: &str = "\n[The rest of this message was too long and is not shown.]";
const LIKELY_PHI: &str =
    "The helper's message looked like it held patient data, so it was not kept.";

/// A reply, exactly as the helper must write it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    reply: String,
    #[serde(default)]
    proposals: Vec<Wanted>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wanted {
    diagram_id: Option<String>,
    edits: Option<Vec<Edit>>,
    new: Option<NewDiagram>,
    #[serde(default)]
    components: Vec<ComponentUse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewDiagram {
    /// `uml` or `bpmn`.
    #[serde(rename = "type")]
    pub diagram_type: String,
    pub title: String,
    pub body: String,
}

/// What one proposal asks for, before any check against the diagrams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Change {
        diagram_id: String,
        edits: Vec<Edit>,
    },
    New(NewDiagram),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub asked: Asked,
    pub components: Vec<ComponentUse>,
}

impl Request {
    /// Every text it holds.
    fn texts(&self) -> Vec<&str> {
        let mut texts: Vec<&str> = match &self.asked {
            Asked::Change { diagram_id, edits } => {
                let edits = edits.iter().flat_map(|e| [e.find.as_str(), &e.replace]);
                edits.chain([diagram_id.as_str()]).collect()
            }
            Asked::New(new) => vec![&new.diagram_type, &new.title, &new.body],
        };
        let uses = self.components.iter();
        texts.extend(uses.flat_map(|u| [u.element_id.as_str(), &u.component_id]));
        texts
    }

    /// Whether it holds one of the daemon's own tokens.
    pub fn holds_token(&self, known: &[String]) -> bool {
        self.texts().iter().any(|text| holds_token(text, known))
    }
}

/// Whether `text` holds one of the daemon's own tokens.
fn holds_token(text: &str, known: &[String]) -> bool {
    redact_secrets(text, known).1.contains(&"Sebenza token")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// Safe to store and show.
    pub message: String,
    pub requests: Vec<Request>,
}

/// Read a reply. A slip in its form may be fixed by asking once more; a reply
/// that is too large is not asked for again.
pub fn parse(text: &str, known_secrets: &[String]) -> Result<Reply, ReplyRefused> {
    let refused = |reason: String, repairable| ReplyRefused { reason, repairable };
    let too_large = |what: &str| refused(format!("{what} over the limit"), false);
    if text.len() > MAX_REPLY_BYTES {
        return Err(too_large("the reply is"));
    }
    let value = extract_json(text, "reply").map_err(|e| refused(e.to_string(), true))?;
    let envelope: Envelope =
        serde_json::from_value(value).map_err(|e| refused(shape_problem(&e), true))?;
    if envelope.proposals.len() > MAX_PROPOSALS {
        return Err(too_large("the number of proposals is"));
    }
    let mut requests = Vec::new();
    let mut total = 0;
    for wanted in envelope.proposals {
        let asked = match (wanted.diagram_id, wanted.edits, wanted.new) {
            (Some(diagram_id), Some(edits), None) => Asked::Change { diagram_id, edits },
            (None, None, Some(new)) => Asked::New(new),
            _ => {
                let reason = "a proposal needs either diagramId and edits, or new";
                return Err(refused(reason.into(), true));
            }
        };
        let request = Request {
            asked,
            components: wanted.components,
        };
        let entries = match &request.asked {
            Asked::Change { edits, .. } => edits.len(),
            Asked::New(_) => 0,
        };
        let texts = request.texts();
        if texts.iter().any(|t| t.len() > MAX_BODY_BYTES)
            || entries.max(request.components.len()) > MAX_ENTRIES
        {
            return Err(too_large("a proposal is"));
        }
        total += texts.iter().map(|t| t.len()).sum::<usize>();
        requests.push(request);
    }
    if total > MAX_TOTAL_BYTES {
        return Err(too_large("the proposals together are"));
    }
    Ok(Reply {
        message: safe_message(&envelope.reply, known_secrets),
        requests,
    })
}

/// What is wrong with the reply's form. Only ever sent back to the helper: it
/// can quote the reply.
fn shape_problem(error: &serde_json::Error) -> String {
    error.to_string().chars().take(200).collect()
}

/// Whether `text` holds nothing that looks like a credential or patient data.
pub fn is_safe(text: &str, known_secrets: &[String]) -> bool {
    likely_phi(text).is_empty() && redact_secrets(text, known_secrets).1.is_empty()
}

/// `text` as it may be stored: credentials redacted, a message that looks like
/// patient data replaced, and a long one cut.
fn safe_message(text: &str, known_secrets: &[String]) -> String {
    if !likely_phi(text).is_empty() {
        return LIKELY_PHI.into();
    }
    let (mut text, _) = redact_secrets(text.trim(), known_secrets);
    if text.len() > MAX_MESSAGE_BYTES {
        let mut end = MAX_MESSAGE_BYTES - CUT.len();
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str(CUT);
    }
    text
}

#[cfg(test)]
#[path = "reply_tests.rs"]
mod tests;
