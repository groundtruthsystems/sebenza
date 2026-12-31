//! OpenCode 2.7 session history, as `opencode session export <id>` prints it.
//!
//! The CLI is the supported read path; OpenCode's own database is never opened. The export
//! is a flat list of messages: a `user` message holds its text, an `assistant` message
//! holds `content` items (`text`, `reasoning`, `tool`), and `idle` marks a turn's end.

use crate::services::agents_ui::AgentsUiMessage;
use serde_json::Value;

pub struct ExportedSession {
    pub id: String,
    /// The worktree this session belongs to.
    pub directory: Option<String>,
    pub messages: Vec<AgentsUiMessage>,
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// The chat panel's word for a tool state.
fn wire_status(status: &str) -> &'static str {
    match status {
        "error" | "timeout" | "killed" => "failed",
        "running" | "streaming" => "inProgress",
        _ => "completed",
    }
}

struct Transcript {
    messages: Vec<AgentsUiMessage>,
    /// The user message being answered; a whole turn shares its id.
    turn_id: String,
    created_at: Option<String>,
}

impl Transcript {
    fn push(&mut self, id: String, role: &str, kind: &str, text: &str) -> &mut AgentsUiMessage {
        let mut m = AgentsUiMessage::new(
            id,
            self.turn_id.clone(),
            role,
            kind,
            text.trim().to_string(),
        );
        m.order = self.messages.len();
        m.created_at = self.created_at.clone();
        self.messages.push(m);
        self.messages.last_mut().expect("just pushed")
    }

    /// A tool call and, once there is any, its result.
    fn tool(&mut self, part: &Value) {
        let id = text(&part["id"]).to_string();
        let name = text(&part["name"]).to_string();
        let state = &part["state"];
        let status = wire_status(text(&state["status"]));
        let command = state["input"]["command"].as_str();
        let shown = match (command, &state["input"]) {
            (Some(command), _) => command.to_string(),
            (None, Value::String(partial)) => partial.clone(),
            (None, Value::Null) => String::new(),
            (None, input) => input.to_string(),
        };
        let call = self.push(format!("{id}:use"), "assistant", "toolUse", &shown);
        call.tool_name = Some(name.clone());
        call.tool_call_id = Some(id.clone());
        call.command = command.map(str::to_string);
        call.status = status.to_string();

        let mut output: Vec<&str> = state["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["text"].as_str())
            .collect();
        output.extend(state["error"]["message"].as_str());
        if status == "inProgress" {
            return;
        }
        let output = output.join("\n");
        let exit = state["metadata"]["exit"].as_i64();
        let result = self.push(format!("{id}:result"), "assistant", "toolResult", &output);
        result.tool_name = Some(name);
        result.tool_call_id = Some(id);
        result.exit_code = exit;
        result.status = status.to_string();
    }
}

/// Parse an export. `None` when it is not one. Message and content types this does not
/// know are skipped, so a new one cannot hide the rest of the conversation.
pub fn parse_export(export: &str) -> Option<ExportedSession> {
    let root: Value = serde_json::from_str(export).ok()?;
    let info = &root["info"];
    let id = info["id"].as_str()?.to_string();
    let mut out = Transcript {
        messages: Vec::new(),
        turn_id: id.clone(),
        created_at: None,
    };
    for message in root["messages"].as_array()? {
        let message_id = text(&message["id"]).to_string();
        out.created_at = message["time"]["created"]
            .as_f64()
            .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64))
            .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        match text(&message["type"]) {
            "user" => {
                out.turn_id = message_id.clone();
                out.push(message_id, "user", "text", text(&message["text"]));
            }
            "assistant" => {
                let open = message["time"]["completed"].is_null();
                for (n, part) in message["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    let kind = match text(&part["type"]) {
                        "tool" => {
                            out.tool(part);
                            continue;
                        }
                        "text" => "text",
                        "reasoning" => "thinking",
                        _ => continue,
                    };
                    let said = text(&part["text"]);
                    if !said.trim().is_empty() {
                        let m = out.push(format!("{message_id}:{n}"), "assistant", kind, said);
                        if open {
                            m.status = "inProgress".to_string();
                        }
                    }
                }
            }
            "idle" => {
                // Whatever the turn left open stopped with it.
                for m in out.messages.iter_mut().filter(|m| m.status == "inProgress") {
                    let stopped = m.kind.starts_with("tool");
                    m.status = if stopped { "failed" } else { "completed" }.to_string();
                }
                if let Some(error) = message["error"]["message"].as_str() {
                    out.push(message_id, "assistant", "text", error).status = "failed".to_string();
                }
            }
            _ => {}
        }
    }
    Some(ExportedSession {
        id,
        directory: info["location"]["directory"].as_str().map(str::to_string),
        messages: out.messages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kinds(s: &ExportedSession) -> Vec<(&str, &str, &str, &str)> {
        s.messages
            .iter()
            .map(|m| {
                (
                    m.role.as_str(),
                    m.kind.as_str(),
                    m.text.as_str(),
                    m.status.as_str(),
                )
            })
            .collect()
    }

    // The recorded 2.7.0 export: empty reasoning and the idle marker are not messages.
    #[test]
    fn a_recorded_export_becomes_the_conversation() {
        let s = parse_export(include_str!("testdata/v0/opencode_2.7.0_export.json")).unwrap();
        assert_eq!(s.id, "ses_d35c65eaeffel88TXw9KEpGMEY");
        assert_eq!(s.directory.as_deref(), Some("/work/repo"));
        assert_eq!(
            kinds(&s),
            [
                (
                    "user",
                    "text",
                    "--auto is just text. Reply with exactly: OK ONE",
                    "completed"
                ),
                ("assistant", "text", "OK ONE", "completed"),
            ]
        );
        assert_eq!(s.messages[0].turn_id, s.messages[1].turn_id);
        assert_eq!(s.messages[1].order, 1);
        assert_eq!(
            s.messages[0].created_at.as_deref(),
            Some("2026-12-31T03:51:44.251Z")
        );
    }

    #[test]
    fn tools_errors_and_unknown_content() {
        let tool = |id: &str, name: &str, state: Value| json!({"type": "tool", "id": id, "name": name, "state": state});
        let export = json!({"info": {"id": "ses_1"}, "messages": [
            {"id": "msg_1", "type": "user", "time": {"created": 1}, "text": "go"},
            {"id": "msg_2", "type": "assistant", "time": {"created": 2}, "content": [
                {"type": "reasoning", "text": "hm"},
                tool("a", "shell", json!({"status": "completed", "input": {"command": "ls"},
                    "content": [{"type": "text", "text": "x"}, {"type": "file"}], "metadata": {"exit": 0}})),
                tool("b", "read", json!({"status": "error", "input": {"path": "p"},
                    "error": {"type": "t", "message": "denied"}})),
                tool("c", "read", json!({"status": "streaming", "input": "{\"pa"})),
                {"type": "new-kind"}]},
            {"id": "msg_3", "type": "model-switched", "time": {"created": 3}},
            {"id": "msg_4", "type": "idle", "time": {"created": 4}, "outcome": "failed",
                "error": {"type": "provider.auth", "message": "no login"}},
        ]});
        let s = parse_export(&export.to_string()).unwrap();
        assert_eq!(
            kinds(&s),
            [
                ("user", "text", "go", "completed"),
                ("assistant", "thinking", "hm", "completed"),
                ("assistant", "toolUse", "ls", "completed"),
                ("assistant", "toolResult", "x", "completed"),
                ("assistant", "toolUse", "{\"path\":\"p\"}", "failed"),
                ("assistant", "toolResult", "denied", "failed"),
                ("assistant", "toolUse", "{\"pa", "failed"),
                ("assistant", "text", "no login", "failed"),
            ]
        );
        // Before the turn is over its text may still grow.
        let mut open = export.clone();
        open["messages"].as_array_mut().unwrap().truncate(2);
        let open = parse_export(&open.to_string()).unwrap();
        assert_eq!(kinds(&open)[1].3, "inProgress");
        assert_eq!(kinds(&open)[6].3, "inProgress");
        assert_eq!(s.messages[3].exit_code, Some(0));
        assert_eq!(s.messages[2].tool_call_id, s.messages[3].tool_call_id);
        assert!(s.messages.iter().all(|m| m.turn_id == "msg_1"));
    }

    #[test]
    fn anything_else_is_not_an_export() {
        for bad in ["", "not json", "{}", r#"{"info":{"id":"ses_1"}}"#] {
            assert!(parse_export(bad).is_none(), "{bad}");
        }
    }
}
