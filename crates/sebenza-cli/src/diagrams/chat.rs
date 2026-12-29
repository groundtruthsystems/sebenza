//! `sebenza-cli diagrams chat say|log` (track `diagram_helper_20261225`,
//! FR-15): send the diagram helper a message, and read the conversation.
//!
//! Both are the operator's. Permission to send sensitive text, and applying a
//! proposal, are only given on the web page, where the text and the change
//! can be seen.

use std::io::Write;

use anyhow::{Result, anyhow};
use common::services::brief::fence;
use serde_json::{Value, json};

use crate::diagram_library::{JSON_LABEL, LABEL, Options, code, describe, print_json, shown};
use crate::http::{ApiFailure, Http};
use crate::inbox_diagram::Tokens;

/// One `diagrams chat` subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatCommand {
    /// Send a message.
    Say {
        text: String,
        /// The diagram it is about.
        diagram: Option<String>,
        /// Other diagrams the helper may propose changes to.
        targets: Vec<String>,
    },
    /// Print the conversation.
    Log { json: bool },
}

/// Parse the arguments after `diagrams chat`.
pub fn parse(args: &[String]) -> Result<ChatCommand> {
    let (sub, rest) = args
        .split_first()
        .ok_or_else(|| anyhow!("Missing a chat command: say or log"))?;
    let mut given = Options::parse(rest, &["--diagram", "--targets"])?;
    let command = match sub.as_str() {
        "say" => ChatCommand::Say {
            text: given.positional("message (put it in quotes)")?,
            diagram: given.value("--diagram"),
            targets: ids(given.value("--targets")),
        },
        "log" => ChatCommand::Log {
            json: given.flag("--json"),
        },
        other => return Err(anyhow!("Unknown chat command: {other}")),
    };
    given.finish()?;
    Ok(command)
}

fn ids(list: Option<String>) -> Vec<String> {
    let list = list.unwrap_or_default();
    let ids = list.split(',').map(str::trim).filter(|id| !id.is_empty());
    ids.map(str::to_string).collect()
}

/// Run `command`; the caller explains a failure with [`explain`].
pub async fn execute(
    command: ChatCommand,
    http: &Http,
    tokens: &Tokens,
    out: &mut dyn Write,
) -> Result<()> {
    let token = tokens.operator_or_control()?;
    match command {
        ChatCommand::Say {
            text,
            diagram,
            targets,
        } => {
            let mut body = json!({ "text": text, "targetIds": targets });
            if let Some(id) = diagram {
                body["selectedId"] = json!(id);
            }
            let sent = http.diagram_chat_say(&body, &token).await?;
            let id = shown(&sent["messageId"]);
            writeln!(
                out,
                "Sent as message {id}. Read the answer with `sebenza-cli diagrams chat log`."
            )?;
        }
        ChatCommand::Log { json } => {
            let chat = http.diagram_chat(&token).await?;
            match json {
                true => print_json(out, &cleaned(json!({ JSON_LABEL: LABEL, "chat": chat })))?,
                false => log(&chat, out)?,
            }
        }
    }
    Ok(())
}

/// What a failure means; a message that needs permission names its items and
/// where to give it.
pub fn explain(e: &anyhow::Error) -> String {
    let failure = e.downcast_ref::<ApiFailure>();
    let Some(failure) = failure.filter(|_| code(e) == Some("needs_grant")) else {
        return describe(e);
    };
    let items: String = rows(&failure.body, "items")
        .map(|i| format!("  {}: {}\n", shown(&i["kind"]), shown(&i["title"])))
        .collect();
    format!(
        "{}\n{items}Nothing was sent. Allow these on the web page, under Diagrams > Helper, and send it from there.",
        describe(e)
    )
}

fn rows<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

fn log(chat: &Value, out: &mut dyn Write) -> Result<()> {
    let count = rows(chat, "messages").count();
    writeln!(out, "Diagram helper conversation ({count}), {LABEL}.")?;
    for message in rows(chat, "messages") {
        let (author, at) = (shown(&message["author"]), shown(&message["createdAt"]));
        writeln!(out, "\n{author}  {at}")?;
        write!(out, "{}", fence("message", &plain(&message["text"])))?;
        for proposal in rows(chat, "proposals").filter(|p| p["messageId"] == message["id"]) {
            log_proposal(proposal, out)?;
        }
    }
    if chat["turn"].is_object() {
        writeln!(out, "\nThe helper is answering.")?;
    }
    if let Some(problem) = chat["providerProblem"].as_str() {
        writeln!(out, "\nThe helper cannot run: {}", shown(&json!(problem)))?;
    }
    for item in rows(chat, "withheld") {
        let (kind, title) = (shown(&item["kind"]), shown(&item["title"]));
        writeln!(out, "not sent, looks sensitive: {kind} {title}")?;
    }
    Ok(())
}

fn log_proposal(proposal: &Value, out: &mut dyn Write) -> Result<()> {
    let kind = match proposal["isNew"] == true {
        true => "new diagram",
        false => "change to",
    };
    let (state, title) = (shown(&proposal["state"]), shown(&proposal["title"]));
    writeln!(out, "proposal, {kind}: {title}  [{state}]")?;
    if let Some(reason) = proposal["reason"].as_str() {
        writeln!(out, "  {}", shown(&json!(reason)))?;
    }
    if state == "pending" {
        writeln!(out, "  Look at it on the web page to apply or ignore it.")?;
    }
    Ok(())
}

/// Text that may have several lines, without what a terminal would obey.
fn plain(value: &Value) -> String {
    let lines = value.as_str().unwrap_or("").split('\n');
    lines
        .map(|line| shown(&json!(line)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `value` with [`plain`] texts: JSON leaves some control characters as they are.
fn cleaned(value: Value) -> Value {
    match value {
        Value::String(_) => json!(plain(&value)),
        Value::Array(all) => all.into_iter().map(cleaned).collect(),
        Value::Object(all) => all.into_iter().map(|(k, v)| (k, cleaned(v))).collect(),
        other => other,
    }
}
