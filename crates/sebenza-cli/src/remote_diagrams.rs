//! `sebenza-cli diagrams … --remote`, `status`, `lock`, `unlock`,
//! `force-unlock` and `copy` (track `remote_diagram_storage_20261228`): the
//! diagrams a team keeps in its own bucket, one editor at a time.
//!
//! The daemon decides everything; this module keeps the lock token between
//! commands, and saves edits as a new diagram when theirs was deleted.
//!
//! What another machine wrote is printed as data: characters that could hide
//! or reorder text are removed, and longer texts are fenced.

mod changes;
mod lock_tokens;
#[cfg(test)]
mod scripted_daemon;
#[cfg(test)]
mod tests;

use std::io::{IsTerminal, Write};

use anyhow::{Result, anyhow};
use chrono::{DateTime, Utc};
use common::domain::note_codec::is_diagram;
use common::domain::remote_diagram::is_unsafe_char;
use common::services::brief::{fence, fence_reversible};
use serde_json::{Value, json};

use crate::diagram_library::{JSON_LABEL, LABEL, Options, code, describe};
use crate::diagrams::PutArgs;
use crate::http::Http;
use crate::inbox_diagram::Tokens;
use changes::hint;
use lock_tokens::LockTokens;

/// The subcommands that exist only for remote diagrams.
const REMOTE_ONLY: [&str; 5] = ["status", "lock", "unlock", "force-unlock", "copy"];

/// One remote subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteCommand {
    /// Whether remote diagrams can be used, and which bucket holds them.
    Status {
        json: bool,
    },
    List {
        json: bool,
    },
    Get {
        id: String,
        json: bool,
    },
    /// Save a JSON file: a new diagram, or over one this machine has locked.
    Put(PutArgs),
    Delete {
        id: String,
        expected_revision: String,
        /// Do not ask first.
        yes: bool,
    },
    Lock {
        id: String,
    },
    Unlock {
        id: String,
    },
    /// Remove a lock someone left behind, after showing whose it is.
    ForceUnlock {
        id: String,
    },
    /// Copy a local diagram to the bucket.
    Copy {
        id: String,
        confirm_sensitive: bool,
    },
}

/// The usage lines for remote diagrams.
pub fn usage() -> &'static str {
    "Remote diagrams, shared through a Google Cloud Storage bucket:
  sebenza-cli diagrams status [--json]    Show whether they can be used, and the bucket
  sebenza-cli diagrams list|get|put|delete ... --remote
                                          As above, on the remote diagrams. put with --id
                                          and delete need the lock; delete asks first,
                                          unless --yes is given
  sebenza-cli diagrams lock <id>          Lock a remote diagram to edit it
  sebenza-cli diagrams unlock <id>        Release your lock
  sebenza-cli diagrams force-unlock <id>  Show who holds the lock, and remove it once you
                                          confirm; the holder can then no longer save
  sebenza-cli diagrams copy <id> [--confirm-sensitive]
                                          Copy a local diagram to the bucket

To edit one: lock it, `get <id> --remote --json > file.json`, change the file,
`put file.json --id <id> --remote`, then unlock it."
}

/// Whether the arguments after `diagrams` are for this module.
pub fn is_remote(args: &[String]) -> bool {
    let first = args.first().map(String::as_str);
    first.is_some_and(|sub| REMOTE_ONLY.contains(&sub)) || args.iter().any(|a| a == "--remote")
}

/// Parse the arguments after `diagrams`.
pub fn parse(args: &[String]) -> Result<RemoteCommand> {
    let (sub, rest) = args
        .split_first()
        .ok_or_else(|| anyhow!("Missing a command"))?;
    let mut given = Options::parse(rest, &["--id", "--expected-revision"])?;
    given.flag("--remote");
    let command = match sub.as_str() {
        "status" => RemoteCommand::Status {
            json: given.flag("--json"),
        },
        "list" => RemoteCommand::List {
            json: given.flag("--json"),
        },
        "get" => RemoteCommand::Get {
            id: given.positional("diagram id")?,
            json: given.flag("--json"),
        },
        "put" => RemoteCommand::Put(PutArgs::parse(&mut given)?),
        "delete" => RemoteCommand::Delete {
            id: given.positional("diagram id")?,
            expected_revision: given
                .value("--expected-revision")
                .ok_or_else(|| anyhow!("delete needs --expected-revision (see `get`)"))?,
            yes: given.flag("--yes"),
        },
        "lock" => RemoteCommand::Lock {
            id: given.positional("diagram id")?,
        },
        "unlock" => RemoteCommand::Unlock {
            id: given.positional("diagram id")?,
        },
        "force-unlock" => RemoteCommand::ForceUnlock {
            id: given.positional("diagram id")?,
        },
        "copy" => RemoteCommand::Copy {
            id: given.positional("local diagram id")?,
            confirm_sensitive: given.flag("--confirm-sensitive"),
        },
        other => return Err(anyhow!("`{other}` does not work with --remote")),
    };
    given.finish()?;
    Ok(command)
}

/// What a command works with.
pub struct Session<'a> {
    pub http: Http,
    pub tokens: Tokens,
    pub locks: LockTokens,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    /// Ask the user a yes-or-no question.
    pub confirm: &'a mut dyn FnMut(&str) -> bool,
}

/// `sebenza-cli diagrams …` for remote diagrams; returns the exit code.
pub async fn run(args: &[String], port: u16) -> i32 {
    let command = match parse(args) {
        Ok(command) => command,
        Err(e) => {
            eprintln!("{e}\n\n{}", usage());
            return 1;
        }
    };
    let mut session = Session {
        http: Http::new(port),
        tokens: Tokens::from_home(),
        locks: LockTokens::from_home(),
        out: &mut std::io::stdout(),
        err: &mut std::io::stderr(),
        confirm: &mut ask,
    };
    session.execute(command).await
}

/// Ask on the terminal; anything but yes, or no terminal, is a no.
fn ask(question: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        eprintln!("{question} This needs an answer in a terminal.");
        return false;
    }
    eprint!("{question} [y/N] ");
    let mut line = String::new();
    let read = std::io::stdin().read_line(&mut line);
    read.is_ok() && matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

impl Session<'_> {
    /// Run `command`; a failure is explained on `err`. Returns the exit code.
    pub async fn execute(&mut self, command: RemoteCommand) -> i32 {
        let result = match command {
            RemoteCommand::Status { json } => self.status(json).await,
            RemoteCommand::List { json } => self.list(json).await,
            RemoteCommand::Get { id, json } => self.get(&id, json).await,
            RemoteCommand::Put(put) => self.put(&put).await,
            RemoteCommand::Delete {
                id,
                expected_revision,
                yes,
            } => self.delete(&id, &expected_revision, yes).await,
            RemoteCommand::Lock { id } => self.lock(&id).await,
            RemoteCommand::Unlock { id } => self.unlock(&id).await,
            RemoteCommand::ForceUnlock { id } => self.force_unlock(&id).await,
            RemoteCommand::Copy {
                id,
                confirm_sensitive,
            } => self.copy(&id, confirm_sensitive).await,
        };
        match result {
            Ok(()) => 0,
            Err(e) => {
                let _ = writeln!(self.err, "{}", explain(&e));
                1
            }
        }
    }

    async fn status(&mut self, as_json: bool) -> Result<()> {
        let status = self.http.remote_status().await?;
        if as_json {
            return self.print_json(&status);
        }
        let state = match status["enabled"].as_bool() {
            Some(true) => "ready",
            _ => "off",
        };
        writeln!(self.out, "Remote diagrams: {state}")?;
        if status["bucket"].is_string() {
            writeln!(self.out, "bucket: {}", line(&status["bucket"]))?;
        }
        if status["message"].is_string() {
            let (message, reason) = (line(&status["message"]), line(&status["reason"]));
            writeln!(self.out, "reason: {message} [{reason}]")?;
        }
        Ok(())
    }

    async fn list(&mut self, as_json: bool) -> Result<()> {
        let space = self.http.remote_diagrams().await?;
        if as_json {
            return self.print_json(&json!({
                JSON_LABEL: LABEL,
                "entries": space["entries"],
                "unreadable": space["unreadable"],
                "truncated": space["truncated"],
            }));
        }
        let rows = |key: &str| space[key].as_array().cloned().unwrap_or_default();
        let entries = rows("entries");
        writeln!(self.out, "Remote diagrams ({}), {LABEL}.", entries.len())?;
        for d in &entries {
            let tags = match tags(d) {
                t if t.is_empty() => t,
                t => format!("  [{t}]"),
            };
            let lock = match lock_line(d) {
                None => String::new(),
                Some(lock) => format!("  ({lock})"),
            };
            let (id, kind, title) = (line(&d["id"]), line(&d["type"]), line(&d["title"]));
            writeln!(self.out, "{id}  {kind:<7}  {title}{tags}{lock}")?;
        }
        for object in rows("unreadable") {
            let (id, reason) = (line(&object["id"]), line(&object["reason"]));
            writeln!(self.out, "unusable: {id} {reason}")?;
        }
        if space["truncated"] == true {
            writeln!(self.out, "There are more objects than a list shows.")?;
        }
        Ok(())
    }

    async fn get(&mut self, id: &str, as_json: bool) -> Result<()> {
        let d = self.http.remote_diagram(id).await?;
        if as_json {
            return self.print_json(&json!({ JSON_LABEL: LABEL, "diagram": d }));
        }
        writeln!(self.out, "Remote diagram {}, {LABEL}.", line(&d["id"]))?;
        for key in ["type", "title"] {
            writeln!(self.out, "{key}: {}", line(&d[key]))?;
        }
        writeln!(self.out, "tags: {}", tags(&d))?;
        writeln!(self.out, "updated: {}", line(&d["updatedAt"]))?;
        writeln!(self.out, "revision: {}", line(&d["revision"]))?;
        let lock = match self.holds(id, &d["lockId"]) {
            true => "you hold it on this machine".to_string(),
            false => lock_line(&d).unwrap_or_else(|| "none".into()),
        };
        writeln!(self.out, "lock: {lock}")?;
        let text = |key: &str| text(&d[key]);
        let body = match is_diagram(d["type"].as_str().unwrap_or("")) {
            true => fence_reversible("body", &text("body")),
            false => fence("body", &text("body")),
        };
        let description = fence("description", &text("description"));
        write!(self.out, "{description}{body}")?;
        Ok(())
    }

    /// Whether this machine's saved token is for the lock `lock_id`.
    fn holds(&self, id: &str, lock_id: &Value) -> bool {
        let saved = self.locks.read(id).ok().flatten();
        saved.is_some_and(|saved| Some(saved.lock_id.as_str()) == lock_id.as_str())
    }

    /// Print `value` so that it reads back the same, with no character that
    /// could hide or reorder text on a terminal.
    fn print_json(&mut self, value: &Value) -> Result<()> {
        let mut printed = String::new();
        for c in serde_json::to_string_pretty(value)?.chars() {
            if c == '\n' || !is_unsafe_char(c) {
                printed.push(c);
                continue;
            }
            for unit in c.encode_utf16(&mut [0; 2]) {
                printed.push_str(&format!("\\u{unit:04x}"));
            }
        }
        writeln!(self.out, "{printed}")?;
        Ok(())
    }
}

/// A failure as the user should read it.
fn explain(e: &anyhow::Error) -> String {
    let what = clean(&describe(e), "\n");
    match code(e).and_then(|code| hint(code, e)) {
        Some(hint) => format!("{what}\n{hint}"),
        None => what,
    }
}

/// `text` with every character that could hide or reorder it blanked, but
/// for those in `kept`.
fn clean(text: &str, kept: &str) -> String {
    text.chars()
        .map(|c| match is_unsafe_char(c) && !kept.contains(c) {
            true => ' ',
            false => c,
        })
        .collect()
}

/// `value` as one line of text.
fn line(value: &Value) -> String {
    clean(value.as_str().unwrap_or(""), "")
}

/// `value` as text of several lines, to be fenced.
fn text(value: &Value) -> String {
    clean(value.as_str().unwrap_or(""), "\n\t")
}

fn tags(diagram: &Value) -> String {
    let tags = diagram["tags"].as_array().into_iter().flatten();
    tags.map(line).collect::<Vec<_>>().join(", ")
}

/// Who holds a diagram's lock and since when; none when it is unlocked.
fn lock_line(diagram: &Value) -> Option<String> {
    match diagram["lockState"].as_str() {
        Some("unlocked") => None,
        Some("locked") => Some(format!("locked by {}", holder_line(diagram))),
        _ => Some("lock damaged, holder unknown".into()),
    }
}

/// `holder since time (age)`.
fn holder_line(lock: &Value) -> String {
    let (holder, started) = (line(&lock["lockHolder"]), line(&lock["lockStartedAt"]));
    format!("{holder} since {started} ({})", age(&started, Utc::now()))
}

fn age(started: &str, now: DateTime<Utc>) -> String {
    let Ok(started) = DateTime::parse_from_rfc3339(started) else {
        return "age unknown".into();
    };
    match now.signed_duration_since(started).num_minutes() {
        ..0 => "started in the future by this clock".into(),
        0 => "under a minute ago".into(),
        m @ 1..60 => format!("{m} min ago"),
        m @ 60..2880 => format!("{} h {} min ago", m / 60, m % 60),
        m => format!("{} days ago", m / 1440),
    }
}
