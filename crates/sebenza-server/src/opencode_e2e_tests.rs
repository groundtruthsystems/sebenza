//! OpenCode through the real router (track `code_agent_support_20261230`).

use crate::opencode_test_support::Project;
use crate::operator_e2e_tests::{Daemon, TOKEN};

// TS-41: outside the host, chat, interrupt and fork are refused for every agent when
// requested directly, and nothing is created.
#[tokio::test]
async fn ts41_containers_refuse_chat_interrupt_and_fork_for_every_agent() {
    let d = Daemon::start().await;
    let p = Project::new(&d);
    for agent in ["claude", "grok", "codex", "opencode"] {
        for runtime in ["docker", "lxc", "apple"] {
            let branch = format!("{agent}-{runtime}");
            let wt = p.worktree(&branch, agent, runtime, Some("ses_a"));
            let before = serde_json::to_value(p.meta(&wt)).unwrap();
            for (action, body) in [
                (
                    format!("agents/worktrees/{branch}/messages"),
                    Some(serde_json::json!({"text": "hi"})),
                ),
                (format!("agents/worktrees/{branch}/interrupt"), None),
                (format!("worktrees/{branch}/tabs"), None),
            ] {
                let mut c = d.spa("POST", &p.path(&action), TOKEN);
                c.body = body;
                let (code, v) = d.send(c).await;
                assert_eq!(code, 409, "{action}: {v}");
            }
            let (code, v) = d
                .send(d.spa(
                    "GET",
                    &p.path(&format!("agents/worktrees/{branch}/history")),
                    TOKEN,
                ))
                .await;
            assert_eq!(code, if agent == "opencode" { 409 } else { 200 }, "{v}");
            assert_eq!(serde_json::to_value(p.meta(&wt)).unwrap(), before);
        }
    }
}
