//! What every role but the diagram helper launches with, and how its replies
//! are read, captured before the helper's confined profile was added (TS-32).
//! The helper's flags must never leak into another role's launch.
//!
//! `UPDATE_GOLDENS=1 cargo test -p sebenza-server launch_goldens` rewrites the
//! file; do that only for an intended change to those roles.

use super::output::parse_role_output;
use super::*;
use crate::services::agent_stream::{claude_args, codex_args, grok_args};
use crate::services::chat::gate::{ChatRun, chat_run_input};
use serde_json::{Value, json};

const OTHER_ROLES: [Role; 5] = [
    Role::Coordinator,
    Role::SystemAnalyst,
    Role::SolutionsArchitect,
    Role::SolutionReviewer,
    Role::ProjectReviewer,
];

fn parent_env() -> Vec<(String, String)> {
    [
        "PATH",
        "HOME",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_BASE_URL",
        "AWS_REGION",
        "CLAUDE_CODE_USE_BEDROCK",
        "CODEX_HOME",
        "XAI_API_KEY",
        // Never inherited by these roles.
        "AWS_ACCESS_KEY_ID",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "ANTHROPIC_BEDROCK_BASE_URL",
        "SEBENZA_CONTROL_TOKEN",
        "GITHUB_TOKEN",
    ]
    .iter()
    .map(|k| (k.to_string(), format!("value-of-{k}")))
    .collect()
}

fn launch_of(input: &StartRunInput) -> Value {
    let args = match input.provider {
        StreamProvider::Claude => claude_args(input),
        StreamProvider::Codex => codex_args(input),
        StreamProvider::Grok => grok_args(input),
    };
    let system = input.system_prompt.clone().unwrap_or_default();
    let args: Vec<String> = args
        .iter()
        .map(|a| a.replace(&system, "<system prompt>"))
        .collect();
    let mut env: Vec<_> = input.env.keys().cloned().collect();
    env.sort();
    json!({
        "args": args,
        "env": env,
        "isolated": input.isolated,
        "timeoutSecs": input.timeout.map(|t| t.as_secs()),
    })
}

fn launches() -> Value {
    let mut out = serde_json::Map::new();
    for role in OTHER_ROLES {
        for agent in ["claude", "codex", "grok"] {
            let job = RoleJob {
                item_id: "01ITEM".into(),
                role,
                profile: AgentProfile::new(agent, Some("some-model")),
                prompt: "Do the work.".into(),
                acknowledged_unverified: true,
                cwd: None,
                code: Vec::new(),
                budget: None,
            };
            let timeout = match role.lane() {
                Lane::Chat => CHAT_TIMEOUT,
                Lane::Batch => BATCH_TIMEOUT,
            };
            let input =
                build_launch(&job, "/scratch".as_ref(), timeout, None, parent_env()).unwrap();
            out.insert(format!("{} on {agent}", role.as_str()), launch_of(&input));
        }
    }
    let mut chat = launch_of(&chat_run_input(ChatRun {
        binary: "claude".into(),
        cwd: "/scratch".into(),
        conversation_id: "chat".into(),
        prompt: "Hello".into(),
        system_prompt: "You answer questions.".into(),
        model: None,
        timeout: CHAT_TIMEOUT,
    }));
    // Chat reads the real environment, which differs per machine.
    chat["env"] = Value::Null;
    out.insert("handover chat".into(), chat);
    Value::Object(out)
}

fn replies() -> Value {
    let field = |role: Role| match role {
        Role::Coordinator => json!({"reply": "Noted."}),
        Role::SystemAnalyst => {
            json!({"documents": [{"name": "requirements.md", "content": "FR-1"}]})
        }
        Role::SolutionsArchitect => {
            json!({"documents": [{"name": "solution-design.md", "content": "One part"}]})
        }
        _ => json!({"verdict": "agreed"}),
    };
    let mut out = serde_json::Map::new();
    for role in OTHER_ROLES {
        let mut good = field(role);
        good["role"] = role.as_str().into();
        good["schema_version"] = 1.into();
        let mut unknown_key = good.clone();
        unknown_key["proposals"] = json!([]);
        let mut read = |name: &str, text: &str| {
            let result = match parse_role_output(role, text, &[]) {
                Ok(o) => format!("ok: {}", serde_json::to_string(&o).unwrap()),
                Err(e) => format!("{} (repairable: {})", e, e.repairable()),
            };
            out.insert(format!("{}: {name}", role.as_str()), result.into());
        };
        read("good", &good.to_string());
        read("unknown key", &unknown_key.to_string());
        read("not json", "I could not do it.");
        read("too large", &"x".repeat(256 * 1024 + 1));
    }
    Value::Object(out)
}

#[test]
fn ts32_other_roles_launch_and_reply_as_before() {
    let path = format!(
        "{}/src/services/role_runner/testdata/launch_goldens.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let now = json!({"launches": launches(), "replies": replies()});
    if std::env::var("UPDATE_GOLDENS").as_deref() == Ok("1") {
        std::fs::write(&path, serde_json::to_string_pretty(&now).unwrap() + "\n").unwrap();
    }
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for part in ["launches", "replies"] {
        for (name, value) in now[part].as_object().unwrap() {
            assert_eq!(value, &golden[part][name], "{name}");
        }
        assert_eq!(
            now[part].as_object().unwrap().len(),
            golden[part].as_object().unwrap().len()
        );
    }
}
