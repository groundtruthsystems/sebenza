//! `sebenza-cli diagrams list|get|put|delete|import` (track
//! `shared_diagram_space_20261223`, FR-17): the shared UML and BPMN diagrams
//! that any inbox item can import a copy of.
//!
//! Reads need no token. `put` and `delete` are operator-only, decided by the
//! daemon as for `diagram-library`. `import` is an ordinary note write, so
//! the control token is enough unless flagged text is confirmed.
//!
//! Agents run these commands too, so printed diagram text is labelled as
//! data, and the texts that can have several lines are fenced.

use std::io::Write;

use anyhow::{Context, Result, anyhow};
use common::domain::note_codec::is_diagram;
use common::services::brief::{fence, fence_reversible};
use serde_json::{Map, Value, json};

use crate::diagram_library::{JSON_LABEL, LABEL, Options, code, describe, print_json, shown};
use crate::http::Http;
use crate::inbox_diagram::Tokens;
use crate::remote_diagrams;

/// The members of a diagram that a save sends.
const SAVED_FIELDS: &[&str] = &["type", "title", "description", "tags", "body"];

mod chat;

use chat::ChatCommand;

/// One `diagrams` subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagramsCommand {
    /// Every diagram without its body, and every file that cannot be used.
    List { json: bool },
    /// One whole diagram.
    Get { id: String, json: bool },
    /// Save a JSON file.
    Put(PutArgs),
    /// Delete a diagram that is still at `expected_revision`.
    Delete {
        id: String,
        expected_revision: String,
    },
    /// Copy a diagram into an inbox item as a new note.
    Import(ImportArgs),
    /// Talk to the diagram helper.
    Chat(ChatCommand),
}

/// `put`: a new diagram, or over `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutArgs {
    file: String,
    pub(crate) id: Option<String>,
    /// The revision being replaced; else the file's own `revision`.
    expected_revision: Option<String>,
    /// After a `sensitive_content` refusal, resend confirmed.
    pub(crate) confirm_sensitive: bool,
}

impl PutArgs {
    pub(crate) fn parse(given: &mut Options) -> Result<PutArgs> {
        Ok(PutArgs {
            file: given.positional("diagram file")?,
            id: given.value("--id"),
            expected_revision: given.value("--expected-revision"),
            confirm_sensitive: given.flag("--confirm-sensitive"),
        })
    }
}

/// `import`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportArgs {
    id: String,
    item: String,
    /// The note's title; else the diagram's.
    title: Option<String>,
    confirm_sensitive: bool,
}

/// The usage text.
pub fn usage() -> &'static str {
    "Usage:
  sebenza-cli diagrams list [--json]      List the shared diagrams
  sebenza-cli diagrams get <id> [--json]  Show one diagram with its body
  sebenza-cli diagrams put <file.json> [--id <id>] [--expected-revision R]
      [--confirm-sensitive]               Save a JSON file as a new diagram, or over --id.
                                          The file may be `get --json` output, or a note's
                                          JSON; only type, title, description, tags and
                                          body are read, and with --id its revision
  sebenza-cli diagrams delete <id> --expected-revision R
                                          Delete a diagram; imported copies stay
  sebenza-cli diagrams import <id> <item-id> [--title T] [--confirm-sensitive]
                                          Copy a diagram into an inbox item as a new note
  sebenza-cli diagrams chat say <message> [--diagram <id>] [--targets <id>,<id>]
                                          Ask the diagram helper about a diagram, or for a
                                          change to it or to the --targets
  sebenza-cli diagrams chat log [--json]  Show the conversation and its proposals, which
                                          are applied on the web page

put, delete and chat need the operator (`sebenza-cli login`), and so does
keeping text that looks sensitive with --confirm-sensitive."
}

/// Parse the arguments after `diagrams`.
pub fn parse(args: &[String]) -> Result<DiagramsCommand> {
    let (sub, rest) = args
        .split_first()
        .ok_or_else(|| anyhow!("Missing a command: list, get, put, delete, import or chat"))?;
    if sub == "chat" {
        return chat::parse(rest).map(DiagramsCommand::Chat);
    }
    let mut given = Options::parse(rest, &["--id", "--expected-revision", "--title"])?;
    let command = match sub.as_str() {
        "list" => DiagramsCommand::List {
            json: given.flag("--json"),
        },
        "get" => DiagramsCommand::Get {
            id: given.positional("diagram id")?,
            json: given.flag("--json"),
        },
        "put" => DiagramsCommand::Put(PutArgs::parse(&mut given)?),
        "delete" => DiagramsCommand::Delete {
            id: given.positional("diagram id")?,
            expected_revision: given
                .value("--expected-revision")
                .ok_or_else(|| anyhow!("delete needs --expected-revision (see `get`)"))?,
        },
        "import" => DiagramsCommand::Import(ImportArgs {
            id: given.positional("diagram id")?,
            item: given.positional("inbox item id")?,
            title: given.value("--title"),
            confirm_sensitive: given.flag("--confirm-sensitive"),
        }),
        other => return Err(anyhow!("Unknown diagrams command: {other}")),
    };
    given.finish()?;
    Ok(command)
}

/// `sebenza-cli diagrams …`; returns the exit code.
pub async fn run(args: &[String], port: u16) -> i32 {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}\n\n{}", usage(), remote_diagrams::usage());
        return 0;
    }
    if remote_diagrams::is_remote(args) {
        return remote_diagrams::run(args, port).await;
    }
    let command = match parse(args) {
        Ok(command) => command,
        Err(e) => {
            eprintln!("{e}\n\n{}\n\n{}", usage(), remote_diagrams::usage());
            return 1;
        }
    };
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    let (http, tokens) = (Http::new(port), Tokens::from_home());
    execute(command, &http, &tokens, &mut out, &mut err).await
}

/// Run `command`; a failure is explained on `err`. Returns the exit code.
pub async fn execute(
    command: DiagramsCommand,
    http: &Http,
    tokens: &Tokens,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let mut explain: fn(&anyhow::Error) -> String = describe;
    let result = match command {
        DiagramsCommand::Chat(command) => {
            explain = chat::explain;
            chat::execute(command, http, tokens, out).await
        }
        DiagramsCommand::List { json } => list(http, json, out).await,
        DiagramsCommand::Get { id, json } => get(http, &id, json, out).await,
        DiagramsCommand::Put(put) => save(http, tokens, &put, out, err).await,
        DiagramsCommand::Delete {
            id,
            expected_revision,
        } => delete(http, tokens, &id, &expected_revision, out).await,
        DiagramsCommand::Import(args) => import(http, tokens, &args, out, err).await,
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            // Nothing better can be done when even stderr is gone.
            let _ = writeln!(err, "{}", explain(&e));
            1
        }
    }
}

async fn list(http: &Http, as_json: bool, out: &mut dyn Write) -> Result<()> {
    let space = http.shared_diagrams().await?;
    if as_json {
        let labelled = json!({
            JSON_LABEL: LABEL,
            "entries": space["entries"],
            "unreadable": space["unreadable"],
        });
        return print_json(out, &labelled);
    }
    let rows = |key: &str| space[key].as_array().cloned().unwrap_or_default();
    let entries = rows("entries");
    writeln!(out, "Shared diagrams ({}), {LABEL}.", entries.len())?;
    for d in &entries {
        let tags = match tags(d) {
            t if t.is_empty() => t,
            t => format!("  [{t}]"),
        };
        let (id, kind, title) = (shown(&d["id"]), shown(&d["type"]), shown(&d["title"]));
        writeln!(out, "{id}  {kind:<7}  {title}{tags}")?;
    }
    for file in rows("unreadable") {
        let (id, reason) = (shown(&file["id"]), shown(&file["reason"]));
        writeln!(out, "unusable: {id} {reason}")?;
    }
    Ok(())
}

fn tags(diagram: &Value) -> String {
    let tags = diagram["tags"].as_array().into_iter().flatten();
    tags.map(shown).collect::<Vec<_>>().join(", ")
}

async fn get(http: &Http, id: &str, as_json: bool, out: &mut dyn Write) -> Result<()> {
    let d = http.shared_diagram(id).await?;
    if as_json {
        return print_json(out, &json!({ JSON_LABEL: LABEL, "diagram": d }));
    }
    writeln!(out, "Shared diagram {}, {LABEL}.", shown(&d["id"]))?;
    for key in ["type", "title"] {
        writeln!(out, "{key}: {}", shown(&d[key]))?;
    }
    writeln!(out, "tags: {}", tags(&d))?;
    writeln!(out, "updated: {}", shown(&d["updatedAt"]))?;
    writeln!(out, "revision: {}", shown(&d["revision"]))?;
    let text = |key: &str| d[key].as_str().unwrap_or("");
    // As roles receive notes: BPMN is fenced so that it can be restored.
    let body = match is_diagram(text("type")) {
        true => fence_reversible("body", text("body")),
        false => fence("body", text("body")),
    };
    write!(out, "{}{body}", fence("description", text("description")))?;
    Ok(())
}

async fn save(
    http: &Http,
    tokens: &Tokens,
    put: &PutArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<()> {
    let mut body = put_body(put)?;
    let token = tokens.operator_or_control()?;
    let id = put.id.as_deref();
    let saved = match http.shared_diagram_save(id, &body, &token).await {
        Err(e) if put.confirm_sensitive && is_sensitive(&e) => {
            writeln!(err, "warning: {e}; resending it confirmed")?;
            body["confirmSensitive"] = json!(true);
            http.shared_diagram_save(id, &body, &token).await?
        }
        other => other?,
    };
    let (id, revision) = (shown(&saved["id"]), shown(&saved["revision"]));
    writeln!(out, "Saved diagram {id} at revision {revision}.")?;
    Ok(())
}

/// The request for `put`: the file's diagram fields and, over an existing
/// diagram, the revision it replaces.
pub(crate) fn put_body(put: &PutArgs) -> Result<Value> {
    let diagram = read_diagram(&put.file)?;
    let mut body: Map<String, Value> = SAVED_FIELDS
        .iter()
        .filter_map(|key| Some((key.to_string(), diagram.get(*key)?.clone())))
        .collect();
    if put.id.is_some() {
        let own = diagram.get("revision").and_then(Value::as_str);
        let revision = put.expected_revision.as_deref().or(own).ok_or_else(|| {
            anyhow!("--id needs --expected-revision, or a file that has the diagram's revision")
        })?;
        body.insert("expectedRevision".into(), json!(revision));
    } else if put.expected_revision.is_some() {
        return Err(anyhow!("--expected-revision needs --id"));
    }
    Ok(Value::Object(body))
}

/// The diagram in `file`: a bare object, or the output of `get --json`.
fn read_diagram(file: &str) -> Result<Map<String, Value>> {
    let text = std::fs::read_to_string(file).with_context(|| format!("cannot read {file}"))?;
    let mut value: Value =
        serde_json::from_str(&text).with_context(|| format!("{file} is not valid JSON"))?;
    if let Some(inner) = value.get_mut("diagram") {
        value = inner.take();
    }
    match value {
        Value::Object(diagram) if diagram.contains_key("body") => Ok(diagram),
        _ => Err(anyhow!("{file} does not hold a diagram object with a body")),
    }
}

async fn delete(
    http: &Http,
    tokens: &Tokens,
    id: &str,
    revision: &str,
    out: &mut dyn Write,
) -> Result<()> {
    let token = tokens.operator_or_control()?;
    http.shared_diagram_delete(id, revision, &token).await?;
    writeln!(out, "Deleted diagram {id}. Imported copies stay.")?;
    Ok(())
}

async fn import(
    http: &Http,
    tokens: &Tokens,
    args: &ImportArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<()> {
    let diagram = http.shared_diagram(&args.id).await?;
    let notes = http.note_list(&args.item).await?;
    let title = args.title.as_ref().map(|t| json!(t));
    let mut note = json!({
        "type": diagram["type"],
        "title": title.unwrap_or_else(|| diagram["title"].clone()),
        "body": diagram["body"],
        "expectedListHash": notes["listHash"],
    });
    let saved = match http.note_add(&args.item, &note, &tokens.control()?).await {
        Err(e) if args.confirm_sensitive && is_sensitive(&e) => {
            writeln!(err, "warning: {e}; resending it confirmed as the operator")?;
            note["confirmSensitive"] = json!(true);
            let token = tokens.operator_or_control()?;
            http.note_add(&args.item, &note, &token).await?
        }
        other => other?,
    };
    let note_id = shown(&saved["note"]["id"]);
    writeln!(out, "Imported as note {note_id} on {}.", args.item)?;
    Ok(())
}

pub(crate) fn is_sensitive(e: &anyhow::Error) -> bool {
    code(e) == Some("sensitive_content")
}

#[cfg(test)]
mod chat_tests;
#[cfg(test)]
mod fake_space;
#[cfg(test)]
mod tests;
