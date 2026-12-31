//! Chat turns through `opencode run --format json`.
//!
//! The command joins the session the terminal also shows, so a turn belongs to OpenCode's
//! service and not to this child: it is stopped through the service, and what the child
//! printed is only a live view that history replaces once the turn is over.

use super::*;
use crate::services::opencode_service::OpencodeClient;
use common::services::opencode_service::{OpencodeError, basic_env};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::time::Instant;

pub struct OpencodeTurn {
    pub client: Arc<OpencodeClient>,
    /// The worktree's root session. Also the conversation id.
    pub session: String,
    pub cwd: String,
    pub prompt: String,
    /// The variables the worktree's panes get.
    pub pane_env: HashMap<String, String>,
    /// Pass `--auto`: the worktree's profile bypasses permissions.
    pub bypass: bool,
}

/// How long and how much one turn may take.
#[derive(Clone, Debug)]
pub struct TurnLimits {
    pub silence: Duration,
    pub total: Duration,
    pub line: usize,
    pub output: usize,
    /// How long an interrupted child may take to leave before it is killed.
    pub grace: Duration,
}

impl Default for TurnLimits {
    fn default() -> Self {
        TurnLimits {
            silence: Duration::from_secs(15 * 60),
            total: Duration::from_secs(2 * 60 * 60),
            line: 8 * 1024 * 1024,
            output: 64 * 1024 * 1024,
            grace: Duration::from_secs(10),
        }
    }
}

impl AgentStreamManager {
    /// Start a turn. `Err` when Sebenza already has one open in this session.
    pub fn start_opencode(&self, turn: OpencodeTurn) -> Result<String, String> {
        let tx = self.opencode_channel(&turn.session);
        let run = self.begin("opencode", &turn.session, &turn.prompt, tx)?;
        let turn_id = run.turn_id.clone();
        tokio::spawn(async move {
            let (client, session) = (turn.client.clone(), turn.session.clone());
            if let Err(message) = run_turn(turn, &run).await {
                let message = client.redact(&message);
                run.outcome.lock().unwrap().error = Some(message.clone());
                let _ = run.tx.send(StreamEvent::Error { message });
            }
            // Before the panel hears that the turn is over, and in case an event was lost.
            client.request_reread(&session);
            finish_run(&run, "completed");
        });
        Ok(turn_id)
    }

    /// This session's events, for as long as anyone listens. Unlike [`Self::subscribe`] it
    /// outlives a turn, and a finished turn is not replayed: history already has it.
    pub fn subscribe_opencode(&self, session: &str) -> Subscription {
        let receiver = self.opencode_channel(session).subscribe();
        let replay = match self.has_active_run(session) {
            true => self.subscribe(session).map(|s| s.replay),
            false => None,
        };
        Subscription {
            replay: replay.unwrap_or_default(),
            receiver,
        }
    }

    fn opencode_channel(&self, session: &str) -> broadcast::Sender<StreamEvent> {
        let mut channels = self.opencode.lock().unwrap();
        // Sessions nobody watches or runs a turn in are dropped here.
        channels.retain(|id, tx| id == session || tx.receiver_count() > 0 || tx.strong_count() > 1);
        channels
            .entry(session.to_string())
            .or_insert_with(|| broadcast::channel(1024).0)
            .clone()
    }

    #[cfg(test)]
    pub fn opencode_listeners(&self, session: &str) -> usize {
        self.opencode_channel(session).receiver_count()
    }

    /// The open turn's id and when it began, in milliseconds.
    pub fn active_turn(&self, conversation_id: &str) -> Option<(String, i64)> {
        let run = self.runs.lock().unwrap().get(conversation_id).cloned()?;
        (!run.completed.load(Ordering::Relaxed)).then(|| (run.turn_id.clone(), run.started_ms))
    }
}

/// What one line of output says.
#[derive(Debug, PartialEq)]
pub(super) enum Line {
    Messages(Vec<Said>),
    Nothing,
    Malformed,
    /// It belongs to another session, and must not be shown.
    Foreign,
}

/// A decoded message, before it is given its turn.
#[derive(Debug, PartialEq, Clone)]
pub(super) struct Said {
    pub id: String,
    pub kind: &'static str,
    pub text: String,
    pub status: &'static str,
    pub tool: Option<(String, String)>,
}

pub(super) struct Decoder {
    session: String,
    /// Why the last step ended; `None` while one is open.
    finished: Option<String>,
    /// Type and message of the error OpenCode reported.
    pub error: Option<(String, String)>,
}

impl Decoder {
    pub fn new(session: &str) -> Self {
        Decoder {
            session: session.to_string(),
            finished: None,
            error: None,
        }
    }

    pub fn line(&mut self, line: &str) -> Line {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return Line::Malformed;
        };
        match v["sessionID"].as_str() {
            None => return Line::Malformed,
            Some(id) if id != self.session => return Line::Foreign,
            _ => {}
        }
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let part = &v["part"];
        let id = text(&part["id"]);
        let said = |kind| {
            let text = text(&part["text"]).trim().to_string();
            match text.is_empty() {
                true => Line::Nothing,
                false => Line::Messages(vec![Said {
                    id: id.clone(),
                    kind,
                    text,
                    status: "completed",
                    tool: None,
                }]),
            }
        };
        match v["type"].as_str().unwrap_or_default() {
            "text" => said("text"),
            "reasoning" => said("thinking"),
            "tool_use" => {
                let state = &part["state"];
                let status = match state["status"].as_str() {
                    Some("error") => "failed",
                    Some("completed") => "completed",
                    _ => "inProgress",
                };
                let tool = Some((text(&part["tool"]), id.clone()));
                let input = &state["input"];
                let mut out = vec![Said {
                    id: format!("{id}:use"),
                    kind: "toolUse",
                    text: input["command"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| input.to_string()),
                    status,
                    tool: tool.clone(),
                }];
                if let Some(output) = state["error"].as_str().or(state["output"].as_str()) {
                    out.push(Said {
                        id: format!("{id}:result"),
                        kind: "toolResult",
                        text: output.to_string(),
                        status,
                        tool,
                    });
                }
                Line::Messages(out)
            }
            "step_start" => {
                self.finished = None;
                Line::Nothing
            }
            "step_finish" => {
                self.finished = Some(text(&part["reason"]));
                Line::Nothing
            }
            "error" => {
                let e = &v["error"];
                // 1.x says `name` and `data.message`.
                let kind = e["type"].as_str().or(e["name"].as_str());
                let message = e["message"].as_str().or(e["data"]["message"].as_str());
                self.error = Some((
                    kind.unwrap_or("unknown").to_string(),
                    message.unwrap_or("OpenCode reported an error").to_string(),
                ));
                Line::Nothing
            }
            _ => Line::Nothing,
        }
    }

    pub fn interrupted(&self) -> bool {
        self.error
            .as_ref()
            .is_some_and(|(kind, _)| kind == "aborted")
    }

    /// How the turn ended, once the process has: `Err` with what to tell the user.
    pub fn verdict(&self, exit: Option<i32>, stderr: &str) -> Result<(), String> {
        if self.interrupted() {
            return Ok(());
        }
        if let Some((_, message)) = &self.error {
            return Err(message.clone());
        }
        if exit == Some(0) && self.finished.as_deref() == Some("stop") {
            return Ok(());
        }
        let code = exit.map_or("killed".to_string(), |c| format!("exit code {c}"));
        let mut message = format!("OpenCode stopped before finishing its answer ({code})");
        let lines: Vec<&str> = stderr.trim().lines().collect();
        let tail = lines[lines.len().saturating_sub(5)..].join("\n");
        if !tail.is_empty() {
            let skip = tail.chars().count().saturating_sub(500);
            message.push_str(": ");
            message.extend(tail.chars().skip(skip));
        }
        Err(message)
    }
}

/// `run`'s environment: the basic one and the pane's, never the server's own address or key.
fn turn_env(pane: &HashMap<String, String>) -> HashMap<String, String> {
    let mut env = basic_env();
    env.extend(pane.clone());
    env.retain(|k, _| k != "SEBENZA_CONTROL_URL" && k != "SEBENZA_CONTROL_TOKEN");
    env
}

async fn run_turn(turn: OpencodeTurn, run: &RunState) -> Result<(), String> {
    let limits = turn.client.options.turn.clone();
    let mut command = tokio::process::Command::new(&turn.client.options.binary);
    command.args(["run", "--format", "json", "--session", &turn.session]);
    if turn.bypass {
        command.arg("--auto");
    }
    command
        .current_dir(&turn.cwd)
        .env_clear()
        .envs(turn_env(&turn.pane_env))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = spawn_retrying(&mut command)
        .await
        .map_err(|e| format!("`opencode run` could not be started: {e}"))?;
    let group = child.id();
    let stderr = child.stderr.take().map(|e| tokio::spawn(drain_stderr(e)));
    let mut stdin = child.stdin.take().expect("piped");
    let prompt = turn.prompt.clone();
    // Apart from reading: a child that never reads it must not hold the turn open.
    tokio::spawn(async move {
        let _ = stdin.write_all(prompt.as_bytes()).await;
    });

    let mut stdout = child.stdout.take().expect("piped");
    let mut decoder = Decoder::new(&turn.session);
    let end = Instant::now() + limits.total;
    let mut last = Instant::now();
    let (mut buffer, mut chunk) = (Vec::new(), vec![0u8; 64 * 1024]);
    let mut seen = 0usize;
    let stopped = 'read: loop {
        let read = tokio::time::timeout_at(end.min(last + limits.silence), stdout.read(&mut chunk));
        let n = match read.await {
            Err(_) if Instant::now() >= end => break Some("it ran longer than Sebenza allows"),
            Err(_) => break Some("it was silent for too long"),
            Ok(Ok(0)) | Ok(Err(_)) => {
                // A last line may have no newline.
                if !show(&buffer, &turn.client, &mut decoder, run) {
                    return conflict(&mut child, group).await;
                }
                break None;
            }
            Ok(Ok(n)) => n,
        };
        last = Instant::now();
        seen += n;
        if seen > limits.output || buffer.len() + n > limits.line {
            break Some("it printed more than Sebenza accepts");
        }
        buffer.extend_from_slice(&chunk[..n]);
        while let Some(at) = buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=at).collect();
            if !show(&line, &turn.client, &mut decoder, run) {
                break 'read Some("");
            }
        }
    };
    match stopped {
        Some("") => return conflict(&mut child, group).await,
        Some(why) => {
            drop(stdout);
            let stopped = turn.client.interrupt_of(&turn.session).await;
            leave(&mut child, group, limits.grace).await;
            let mut message = format!("Sebenza ended this OpenCode turn because {why}");
            if let Err(e) = stopped {
                message.push_str(&format!(
                    ". It may still be running in OpenCode: {}",
                    e.message()
                ));
            }
            return Err(message);
        }
        None => {}
    }
    // Output has ended, so the process is about to; one that is not is no longer useful.
    let status = tokio::time::timeout(limits.grace, child.wait()).await;
    if status.is_err() {
        leave(&mut child, group, Duration::ZERO).await;
    }
    collect_stderr(run, stderr).await;
    let exit = status.ok().and_then(Result::ok).and_then(|s| s.code());
    let stderr = {
        let mut outcome = run.outcome.lock().unwrap();
        outcome.exit_code = exit;
        outcome.stderr_tail.clone().unwrap_or_default()
    };
    match decoder.verdict(exit, &stderr) {
        // The service may be what failed; saying so helps more than an exit code.
        Err(message) => match turn.client.activity_of(&turn.session).await {
            Err(OpencodeError::Unavailable(why)) => Err(format!("{message}. {why}")),
            _ => Err(message),
        },
        ok => ok,
    }
}

/// Show one line's messages. `false` when it came from another session.
fn show(line: &[u8], client: &OpencodeClient, decoder: &mut Decoder, run: &RunState) -> bool {
    let line = String::from_utf8_lossy(line);
    let line = line.trim();
    if line.is_empty() {
        return true;
    }
    match decoder.line(&client.redact(line)) {
        Line::Foreign => return false,
        Line::Nothing => {}
        // Counted only: the text is part of a conversation.
        Line::Malformed => run.outcome.lock().unwrap().unparsed_lines += 1,
        Line::Messages(said) => {
            for m in said {
                let (tool_name, tool_call_id) = m.tool.unzip();
                let message = DraftMessage {
                    id: m.id.clone(),
                    turn_id: run.turn_id.clone(),
                    role: "assistant".to_string(),
                    kind: m.kind.to_string(),
                    text: m.text,
                    status: m.status.to_string(),
                    created_at: None,
                    tool_name,
                    tool_call_id,
                };
                emit_upsert(run, message, m.id);
            }
        }
    }
    true
}

async fn conflict(child: &mut tokio::process::Child, group: Option<u32>) -> Result<(), String> {
    leave(child, group, Duration::ZERO).await;
    Err("OpenCode answered from another session, so its output is not shown".to_string())
}

/// Give the child `grace` to end by itself, then kill it and all it started.
async fn leave(child: &mut tokio::process::Child, group: Option<u32>, grace: Duration) {
    if tokio::time::timeout(grace, child.wait()).await.is_err() {
        kill_group(group);
        let _ = child.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(fixture: &str) -> (Decoder, Vec<Line>) {
        let first: Value = serde_json::from_str(fixture.lines().next().unwrap()).unwrap();
        let mut d = Decoder::new(first["sessionID"].as_str().unwrap());
        let lines = fixture
            .lines()
            .map(|l| d.line(l))
            .filter(|l| *l != Line::Nothing)
            .collect();
        (d, lines)
    }

    /// Kind, status and the start of the text of every message.
    fn shown(lines: &[Line]) -> Vec<(&str, &str, &str)> {
        lines
            .iter()
            .flat_map(|l| match l {
                Line::Messages(m) => m.iter(),
                other => panic!("{other:?}"),
            })
            .map(|m| (m.kind, m.status, m.text.get(..12).unwrap_or(&m.text)))
            .collect()
    }

    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!(
                "../../../../common/src/adapters/testdata/v0/opencode_",
                $name,
                ".jsonl"
            ))
        };
    }

    // TS-20: the recorded 2.7.0 turns, and the 1.18.18 error.
    #[test]
    fn ts20_every_recorded_turn_decodes_to_what_happened() {
        let (d, lines) = decode(fixture!("2.7.0_run_success"));
        assert!(shown(&lines).iter().all(|m| m.0 != "toolUse"));
        assert_eq!(d.verdict(Some(0), ""), Ok(()));

        let (d, lines) = decode(fixture!("2.7.0_run_tool"));
        assert_eq!(
            shown(&lines),
            [
                ("text", "completed", "I'll read `n"),
                ("toolUse", "completed", "{\"path\":\"/wo"),
                ("toolResult", "completed", "Read file /w"),
                ("text", "completed", "teal"),
            ]
        );
        assert_eq!(d.verdict(Some(0), ""), Ok(()));

        let (d, lines) = decode(fixture!("2.7.0_run_denied"));
        assert_eq!(
            shown(&lines)[1..3],
            [
                ("toolUse", "failed", "python3 -c \""),
                ("toolResult", "failed", "This non-int"),
            ]
        );
        assert_eq!(d.verdict(Some(0), ""), Ok(()));

        let (d, lines) = decode(fixture!("2.7.0_run_interrupted"));
        assert_eq!(shown(&lines).last().unwrap().1, "failed");
        assert!(d.interrupted());
        assert_eq!(d.verdict(Some(1), ""), Ok(()));

        let (d, _) = decode(fixture!("2.7.0_run_error"));
        assert_eq!(
            d.verdict(Some(1), "noise"),
            Err("Model unavailable: xai/no-such-model".to_string())
        );
        let (d, _) = decode(fixture!("1.18.18_run_provider_error"));
        assert!(
            d.verdict(Some(1), "")
                .unwrap_err()
                .contains("refresh failed")
        );
    }

    // TS-39: nothing that is not a finished answer of this session counts as one.
    #[test]
    fn ts39_only_a_finished_answer_is_a_success() {
        let success = fixture!("2.7.0_run_success");
        let (mut d, _) = decode(success);
        assert_eq!(
            d.line(r#"{"type":"text","sessionID":"ses_other","part":{"text":"x"}}"#),
            Line::Foreign
        );
        for bad in ["not json", "{}", r#"{"type":"text"}"#] {
            assert_eq!(d.line(bad), Line::Malformed);
        }
        assert!(d.verdict(Some(3), "").is_err());
        assert!(d.verdict(None, "").is_err());
        // Another step began and never ended.
        let start = success.lines().find(|l| l.contains("step_start")).unwrap();
        d.line(start);
        let e = d
            .verdict(Some(0), &format!("{}\nlast words\n", "x".repeat(900)))
            .unwrap_err();
        assert!(e.ends_with("last words") && e.len() < 600, "{e}");

        // An overlapped turn may hold no reply of its own; both recordings end normally and
        // the reload shows the rest.
        for f in [
            fixture!("2.7.0_run_overlap_first"),
            fixture!("2.7.0_run_overlap_second"),
        ] {
            assert_eq!(decode(f).0.verdict(Some(0), ""), Ok(()));
        }
    }

    #[test]
    fn a_turn_never_gets_the_servers_address_or_key() {
        let pane = [
            "SEBENZA_CONTROL_TOKEN",
            "SEBENZA_CONTROL_URL",
            "SEBENZA_BRANCH",
            "PORT",
        ];
        let env = turn_env(
            &pane
                .iter()
                .map(|k| (k.to_string(), "v".to_string()))
                .collect(),
        );
        assert!(!env.keys().any(|k| k.starts_with("SEBENZA_CONTROL")));
        assert!(env.contains_key("SEBENZA_BRANCH") && env.contains_key("PORT"));
    }
}
