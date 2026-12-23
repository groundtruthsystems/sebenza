//! `sebenza-cli inbox diagram validate|put|get|versions` (FR-22, UC-10):
//! the diagram note routes from the command line.
//!
//! Writes and the dry run carry the control token and `x-sebenza-caller:
//! cli`. Confirming sensitive content, listing versions and reading an
//! earlier version need the operator token from `sebenza-cli login`; without
//! it the CLI sends the control token and the daemon's 403
//! `operator_required` is explained, so the daemon stays the one place that
//! decides.

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use common::domain::note_codec::{DIAGRAM_NOTE_TYPE, is_diagram, is_uml};
use serde_json::{Value, json};

use crate::http::{ApiFailure, Http};

/// One `inbox diagram` subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagramCommand {
    /// Dry-run a file: `validate <id> <file> [--replaces <note>]`.
    Validate {
        id: String,
        file: String,
        replaces: Option<String>,
    },
    /// Save a file as a new diagram note, or over `--note`.
    Put {
        id: String,
        file: String,
        note: Option<String>,
        title: Option<String>,
        /// The type for a new note, `diagram` (BPMN) by default; a replaced
        /// diagram note keeps its own.
        note_type: Option<String>,
        /// After a `sensitive_content` refusal, resend confirmed.
        confirm_sensitive: bool,
    },
    /// Print a note's text (BPMN or UML): the latest, or `--version n`.
    Get {
        id: String,
        note: String,
        version: Option<u32>,
        generation: Option<u32>,
    },
    /// List a note's earlier versions.
    Versions {
        id: String,
        note: String,
        generation: Option<u32>,
        json: bool,
    },
}

/// The credentials a diagram command may need, read once.
pub struct Tokens {
    /// The control token, or why it could not be read.
    pub control: Result<String, String>,
    /// The cached operator token, when signed in.
    pub operator: Option<String>,
}

impl Tokens {
    /// The tokens under `~/.config/sebenza/`.
    pub fn from_home() -> Tokens {
        Tokens {
            control: crate::http::control_token().map_err(|e| e.to_string()),
            operator: crate::login::operator_token().ok(),
        }
    }

    pub(crate) fn control(&self) -> Result<String> {
        self.control.clone().map_err(|e| anyhow!(e))
    }

    /// The operator token, else the control token so the daemon answers
    /// 403 `operator_required` and the CLI can explain it.
    pub(crate) fn operator_or_control(&self) -> Result<String> {
        match &self.operator {
            Some(token) => Ok(token.clone()),
            None => self.control(),
        }
    }
}

/// The usage lines for `inbox diagram`.
pub fn usage() -> &'static str {
    "  sebenza-cli inbox diagram validate <id> <file> [--replaces <note-id>]
                                                 Dry-run a BPMN file; stores nothing
  sebenza-cli inbox diagram put <id> <file> [--note <note-id>] [--title T]
      [--type uml|diagram] [--confirm-sensitive] Save a file as a new diagram note (BPMN
                                                 unless --type uml), or over --note, which
                                                 keeps its type; --confirm-sensitive resends after
                                                 a sensitive-content refusal (operator)
  sebenza-cli inbox diagram get <id> <note-id> [--version N] [--generation G]
                                                 Print the note's text; --version needs the
                                                 operator (`sebenza-cli login`)
  sebenza-cli inbox diagram versions <id> <note-id> [--generation G] [--json]
                                                 List the note's earlier versions"
}

const VALUE_OPTIONS: &[&str] = &[
    "--replaces",
    "--note",
    "--title",
    "--type",
    "--version",
    "--generation",
];
const FLAG_OPTIONS: &[&str] = &["--confirm-sensitive", "--json"];

/// Parse the arguments after `inbox diagram`.
pub fn parse(args: &[String]) -> Result<DiagramCommand> {
    let sub = args
        .first()
        .ok_or_else(|| anyhow!("Missing a diagram command: validate, put, get or versions"))?;
    let rest = &args[1..];
    let pos = positionals(rest)?;
    let need = |n: usize, what: &str| -> Result<String> {
        pos.get(n).cloned().ok_or_else(|| anyhow!("Missing {what}"))
    };
    match sub.as_str() {
        "validate" => Ok(DiagramCommand::Validate {
            id: need(0, "draft id")?,
            file: need(1, "diagram file")?,
            replaces: value(rest, "--replaces")?,
        }),
        "put" => Ok(DiagramCommand::Put {
            id: need(0, "draft id")?,
            file: need(1, "diagram file")?,
            note: value(rest, "--note")?,
            title: value(rest, "--title")?,
            note_type: diagram_type(rest)?,
            confirm_sensitive: rest.iter().any(|a| a == "--confirm-sensitive"),
        }),
        "get" => Ok(DiagramCommand::Get {
            id: need(0, "draft id")?,
            note: need(1, "note id")?,
            version: number(rest, "--version")?,
            generation: number(rest, "--generation")?,
        }),
        "versions" => Ok(DiagramCommand::Versions {
            id: need(0, "draft id")?,
            note: need(1, "note id")?,
            generation: number(rest, "--generation")?,
            json: rest.iter().any(|a| a == "--json"),
        }),
        other => Err(anyhow!("Unknown diagram command: {other}")),
    }
}

/// The positional arguments, refusing unknown options.
fn positionals(args: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut iter = args.iter();
    while let Some(a) = iter.next() {
        if VALUE_OPTIONS.contains(&a.as_str()) {
            iter.next();
        } else if a.starts_with("--") && !FLAG_OPTIONS.contains(&a.as_str()) {
            return Err(anyhow!("Unknown option: {a}"));
        } else if !a.starts_with("--") {
            out.push(a.clone());
        }
    }
    Ok(out)
}

/// The value of `name`, or an error when it is given without one.
fn value(args: &[String], name: &str) -> Result<Option<String>> {
    let Some(i) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    match args.get(i + 1) {
        Some(v) if !v.starts_with("--") => Ok(Some(v.clone())),
        _ => Err(anyhow!("{name} needs a value")),
    }
}

/// `--type`: one of the diagram note types.
fn diagram_type(args: &[String]) -> Result<Option<String>> {
    match value(args, "--type")? {
        Some(t) if !is_diagram_type(&t) => Err(anyhow!("--type must be uml or diagram, not {t:?}")),
        other => Ok(other),
    }
}

/// The note types these commands read and write: BPMN and UML diagrams.
fn is_diagram_type(note_type: &str) -> bool {
    is_diagram(note_type) || is_uml(note_type)
}

fn number(args: &[String], name: &str) -> Result<Option<u32>> {
    value(args, name)?
        .map(|v| {
            v.parse::<u32>()
                .map_err(|_| anyhow!("{name} must be a whole number, not {v:?}"))
        })
        .transpose()
}

/// Run `cmd`. Warnings go to `err`; a failure comes back already explained
/// for the user (code, details and what to do next).
pub async fn run(
    cmd: DiagramCommand,
    http: &Http,
    tokens: &Tokens,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<()> {
    let result = match cmd {
        DiagramCommand::Validate { id, file, replaces } => {
            validate(http, tokens, &id, &file, replaces, out).await
        }
        DiagramCommand::Put {
            id,
            file,
            note,
            title,
            note_type,
            confirm_sensitive,
        } => {
            let put = PutArgs {
                id,
                file,
                note,
                title,
                note_type,
                confirm_sensitive,
            };
            put_diagram(http, tokens, &put, out, err).await
        }
        DiagramCommand::Get {
            id,
            note,
            version,
            generation,
        } => get(http, tokens, &id, &note, version, generation, out).await,
        DiagramCommand::Versions {
            id,
            note,
            generation,
            json,
        } => versions(http, tokens, &id, &note, generation, json, out).await,
    };
    result.map_err(|e| anyhow!(describe(&e)))
}

/// Run `cmd` and print any failure to `err`; the exit code the CLI uses.
#[cfg(test)]
pub async fn execute(
    cmd: DiagramCommand,
    http: &Http,
    tokens: &Tokens,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    match run(cmd, http, tokens, out, err).await {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            1
        }
    }
}

/// The file's text: unreadable or non-UTF-8 files are refused here,
/// before anything is sent.
fn read_text(file: &str) -> Result<String> {
    let bytes = std::fs::read(file).with_context(|| format!("cannot read {file}"))?;
    String::from_utf8(bytes).map_err(|_| anyhow!("{file} is not UTF-8 text"))
}

async fn validate(
    http: &Http,
    tokens: &Tokens,
    id: &str,
    file: &str,
    replaces: Option<String>,
    out: &mut dyn Write,
) -> Result<()> {
    let xml = read_text(file)?;
    let token = tokens.control()?;
    let mut body = json!({ "xml": xml });
    if let Some(note) = replaces {
        body["replaces_note_id"] = Value::String(note);
    }
    http.diagram_validate(id, &body, &token).await?;
    writeln!(out, "{file}: valid")?;
    Ok(())
}

struct PutArgs {
    id: String,
    file: String,
    note: Option<String>,
    title: Option<String>,
    note_type: Option<String>,
    confirm_sensitive: bool,
}

async fn put_diagram(
    http: &Http,
    tokens: &Tokens,
    put: &PutArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<()> {
    let text = read_text(&put.file)?;
    let control = tokens.control()?;
    let notes = http.note_list(&put.id).await?;
    let body = put_body(&notes, put, &text)?;
    let saved = match send_put(http, put, &body, &control).await {
        Err(e) if put.confirm_sensitive && is_sensitive(&e) => {
            writeln!(
                err,
                "warning: {}; resending it confirmed as the operator",
                sensitive_summary(&e)
            )?;
            let mut confirmed = body;
            confirmed["confirm_sensitive"] = Value::Bool(true);
            send_put(http, put, &confirmed, &tokens.operator_or_control()?).await?
        }
        other => other?,
    };
    let nid = saved
        .pointer("/note/id")
        .and_then(Value::as_str)
        .unwrap_or("?");
    writeln!(out, "Saved diagram note {nid} on {}.", put.id)?;
    Ok(())
}

/// The add or replace request: the list hash for a new note, the note's own
/// hash for a replace, so a concurrent change is a 409.
fn put_body(notes: &Value, put: &PutArgs, text: &str) -> Result<Value> {
    let mut body = json!({ "body": text });
    let asked = put.note_type.as_deref();
    match &put.note {
        Some(nid) => {
            let note = find_note(notes, nid, &put.id)?;
            body["type"] = Value::String(replaced_type(note, nid, asked)?);
            body["expectedHash"] = note["hash"].clone();
            if let Some(title) = &put.title {
                body["title"] = Value::String(title.clone());
            }
        }
        None => {
            body["type"] = Value::String(asked.unwrap_or(DIAGRAM_NOTE_TYPE).to_string());
            body["expectedListHash"] = notes["listHash"].clone();
            body["title"] = Value::String(put.title.clone().unwrap_or_else(|| stem(&put.file)));
        }
    }
    Ok(body)
}

/// The type a replaced note is saved as: a diagram note keeps its own, and
/// any other note becomes the asked type, BPMN by default.
fn replaced_type(note: &Value, nid: &str, asked: Option<&str>) -> Result<String> {
    let current = note["type"].as_str().unwrap_or("");
    if !is_diagram_type(current) {
        return Ok(asked.unwrap_or(DIAGRAM_NOTE_TYPE).to_string());
    }
    match asked {
        Some(t) if t != current => Err(anyhow!(
            "{nid} is a {current} note and keeps that type; drop --type"
        )),
        _ => Ok(current.to_string()),
    }
}

fn stem(file: &str) -> String {
    Path::new(file)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Diagram".to_string())
}

async fn send_put(http: &Http, put: &PutArgs, body: &Value, token: &str) -> Result<Value> {
    match &put.note {
        Some(nid) => http.note_update(&put.id, nid, body, token).await,
        None => http.note_add(&put.id, body, token).await,
    }
}

fn find_note<'a>(notes: &'a Value, nid: &str, id: &str) -> Result<&'a Value> {
    notes["notes"]
        .as_array()
        .and_then(|all| all.iter().find(|n| n["id"].as_str() == Some(nid)))
        .ok_or_else(|| anyhow!("no note {nid} on {id}"))
}

async fn get(
    http: &Http,
    tokens: &Tokens,
    id: &str,
    nid: &str,
    version: Option<u32>,
    generation: Option<u32>,
    out: &mut dyn Write,
) -> Result<()> {
    let text = match version {
        None => latest_text(http, id, nid, generation).await?,
        Some(n) => {
            let token = tokens.operator_or_control()?;
            let v = http.note_version(id, nid, n, generation, &token).await?;
            v["body"]
                .as_str()
                .ok_or_else(|| anyhow!("version {n} of {nid} is withheld"))?
                .to_string()
        }
    };
    out.write_all(text.as_bytes())?;
    Ok(())
}

/// The live note's text. A generation names history, so it needs a version.
async fn latest_text(http: &Http, id: &str, nid: &str, generation: Option<u32>) -> Result<String> {
    if generation.is_some() {
        return Err(anyhow!("--generation needs --version"));
    }
    let notes = http.note_list(id).await?;
    let note = find_note(&notes, nid, id)?;
    let kind = note["type"].as_str().unwrap_or("");
    if !is_diagram_type(kind) {
        return Err(anyhow!("note {nid} is a {kind} note, not a diagram"));
    }
    Ok(note["body"].as_str().unwrap_or("").to_string())
}

async fn versions(
    http: &Http,
    tokens: &Tokens,
    id: &str,
    nid: &str,
    generation: Option<u32>,
    as_json: bool,
    out: &mut dyn Write,
) -> Result<()> {
    let token = tokens.operator_or_control()?;
    let rows = http.note_versions(id, nid, generation, &token).await?;
    if as_json {
        writeln!(out, "{}", serde_json::to_string_pretty(&rows)?)?;
        return Ok(());
    }
    for line in version_lines(&rows) {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

/// The `versions` table: a header, then one line per version row.
fn version_lines(rows: &Value) -> Vec<String> {
    let rows = rows.as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return vec!["No earlier versions.".to_string()];
    }
    let mut out = vec![format!(
        "{:<8} {:<4} {:<9} {:<25} {:<10} {:>8}",
        "VERSION", "GEN", "KIND", "AT", "CALLER", "BYTES"
    )];
    for r in rows {
        let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
        let n = |k: &str| r[k].as_u64().map(|v| v.to_string()).unwrap_or_default();
        let mut flags = String::new();
        if r["duplicate"].as_bool() == Some(true) {
            flags.push_str(" (duplicate)");
        }
        if r["withheld"].as_bool() == Some(true) {
            flags.push_str(" (withheld)");
        }
        out.push(format!(
            "{:<8} {:<4} {:<9} {:<25} {:<10} {:>8}{flags}",
            n("version"),
            n("generation"),
            s("kind"),
            s("at"),
            s("caller"),
            n("bytes")
        ));
    }
    out
}

fn api_failure(e: &anyhow::Error) -> Option<&ApiFailure> {
    e.downcast_ref::<ApiFailure>()
}

fn is_sensitive(e: &anyhow::Error) -> bool {
    api_failure(e).and_then(ApiFailure::code) == Some("sensitive_content")
}

/// `sensitive content (category X, at Y)`: never the matched text, which
/// the daemon does not send.
fn sensitive_summary(e: &anyhow::Error) -> String {
    let body = api_failure(e).map(|f| &f.body);
    let field = |k: &str| {
        body.and_then(|b| b[k].as_str())
            .unwrap_or("unknown")
            .to_string()
    };
    format!(
        "sensitive content (category {}, at {})",
        field("category"),
        field("location")
    )
}

/// A failure as the user should read it: the daemon's message and code,
/// its details, and the next step where there is one.
fn describe(e: &anyhow::Error) -> String {
    let Some(f) = api_failure(e) else {
        return format!("{e:#}");
    };
    let mut lines = vec![match f.code() {
        Some(code) => format!("error: {f} [{code}]"),
        None => format!("error: {f} [HTTP {}]", f.status),
    }];
    for reason in f.body["reasons"].as_array().into_iter().flatten() {
        lines.push(format!("  - {}", reason.as_str().unwrap_or("")));
    }
    if let Some(hint) = hint(f) {
        lines.push(hint);
    }
    lines.join("\n")
}

fn hint(f: &ApiFailure) -> Option<String> {
    match (f.status, f.code()) {
        (_, Some("sensitive_content")) => Some(format!(
            "  category: {}, location: {}\n\
             To save it anyway, re-run `put` with --confirm-sensitive (needs the operator: \
             `sebenza-cli login`).",
            f.body["category"].as_str().unwrap_or("unknown"),
            f.body["location"].as_str().unwrap_or("unknown")
        )),
        (_, Some("operator_required")) => {
            Some("This needs the operator token: run `sebenza-cli login`, then retry.".to_string())
        }
        (401, _) => Some(
            "The daemon refused the token. If you signed in before the daemon restarted, \
             run `sebenza-cli login` again."
                .to_string(),
        ),
        (409, _) => Some("The note changed since it was read; run the command again.".to_string()),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod fake_daemon;
#[cfg(test)]
mod tests;
