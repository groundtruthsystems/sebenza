//! OpenCode through the real router (track `code_agent_support_20261230`).

use crate::opencode_test_support::stub::{self, Stub, eventually};
use crate::opencode_test_support::{Bench, CREATED_AT, CREATED_MS, Project, in_private_tmux};
use crate::operator_e2e_tests::{Daemon, TOKEN};
use common::domain::model::WorktreeTab;
use serde_json::json;
use std::path::PathBuf;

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

/// An extra tab as `meta.json` holds it.
fn agent_tab(id: &str, session: Option<&str>) -> WorktreeTab {
    serde_json::from_value(json!({
        "tabId": id, "kind": "agent", "label": id, "sessionId": session, "paneId": null,
        "agent": "opencode", "createdAt": CREATED_AT,
    }))
    .unwrap()
}

fn wt_path(b: &Bench, branch: &str) -> PathBuf {
    let list = b.p.app.git.list_worktrees(&b.p.app.path);
    let found = list.iter().find(|w| w.branch.as_deref() == Some(branch));
    PathBuf::from(&found.expect("worktree").path)
}

const OLD_UUID: &str = "b1946ac9-2b0c-4c1e-9b1e-0f7a4c5d6e7f";

// TS-06: every way of opening an OpenCode tab launches a session the service confirmed and
// `meta.json` already names.
#[tokio::test]
async fn ts06_every_launch_opens_a_saved_session() {
    if in_private_tmux("opencode_e2e_tests::ts06_every_launch_opens_a_saved_session").await {
        return;
    }
    let b = Bench::new().await;
    // Create, with the model on the session and not on the command line.
    let (code, v) = b
        .call(
            "POST",
            "worktrees",
            Some(json!({"mode": "new", "branch": "feat", "agent": "opencode",
                "agentModel": "xai/grok-4.5", "prompt": "hello",
                "reviewer": {"agent": "claude"}})),
        )
        .await;
    assert_eq!(code, 201, "{v}");
    let wt = wt_path(&b, "feat");
    let root = b.saved(&wt, "root").unwrap();
    assert_eq!(b.launched(1).await, [root.clone()]);
    let first = &b.stub.cli_calls(&["--session"])[0];
    assert_eq!(first.args, ["--session", &root, "--prompt", "hello"]);
    let made = b.stub.sessions();
    assert_eq!((made.len(), &made[0]["id"]), (1, &json!(root)));
    assert_eq!(made[0]["model"]["id"], "grok-4.5");
    assert_eq!(
        made[0]["location"]["directory"],
        json!(wt.to_string_lossy())
    );

    // A fresh agent tab gets a session of its own.
    let (code, tab) = b
        .call(
            "POST",
            "worktrees/feat/agent-tabs",
            Some(json!({"agent": "opencode"})),
        )
        .await;
    assert_eq!(code, 201, "{tab}");
    let tab_id = tab["tab"]["tabId"].as_str().unwrap().to_string();
    let second = b.saved(&wt, &tab_id).unwrap();
    assert_ne!(second, root);
    assert_eq!(b.launched(2).await, [root.clone(), second.clone()]);

    // Refresh and reopen resume both, and create nothing.
    let (code, v) = b
        .call("POST", "worktrees/feat/agent-terminal/refresh", None)
        .await;
    assert_eq!(code, 200, "{v}");
    let mut now = b.launched(4).await.split_off(2);
    now.sort();
    let mut both = vec![root.clone(), second.clone()];
    both.sort();
    assert_eq!(now, both);
    assert_eq!(b.call("POST", "worktrees/feat/close", None).await.0, 200);
    let (code, v) = b.call("POST", "worktrees/feat/open", Some(json!({}))).await;
    assert_eq!(code, 200, "{v}");
    b.launched(6).await;
    assert_eq!(b.stub.sessions().len(), 2);
    assert_eq!(b.saved(&wt, "root"), Some(root));
    assert_eq!(b.saved(&wt, &tab_id), Some(second));
}

// TS-06: an OpenCode reviewer beside another agent's worktree. The factory settings do not
// offer OpenCode as a reviewer, so this one comes from `meta.json`.
#[tokio::test]
async fn ts06_a_reviewer_tab_gets_a_session() {
    if in_private_tmux("opencode_e2e_tests::ts06_a_reviewer_tab_gets_a_session").await {
        return;
    }
    let b = Bench::new().await;
    let wt = b.p.worktree("feat", "claude", "host", None);
    b.p.edit_meta(&wt, |m| {
        m.reviewer =
            serde_json::from_value(json!({"agent": "opencode", "model": "xai/grok-4.5"})).unwrap();
    });
    for n in 1..=2 {
        assert_eq!(
            b.call("POST", "worktrees/feat/open", Some(json!({})))
                .await
                .0,
            200
        );
        let id = b.saved(&wt, "reviewer").unwrap();
        assert_eq!(b.launched(n).await[n - 1], id);
        assert_eq!(b.stub.sessions().len(), 1, "reopening reuses it");
    }
    assert_eq!(b.stub.sessions()[0]["model"]["id"], "grok-4.5");
}

// TS-07: only a reopened root tab adopts, and only this worktree's own later session.
#[tokio::test]
async fn ts07_a_reopened_root_adopts_and_other_tabs_do_not() {
    if in_private_tmux("opencode_e2e_tests::ts07_a_reopened_root_adopts_and_other_tabs_do_not")
        .await
    {
        return;
    }
    let b = Bench::new().await;
    let wt = b.p.worktree("feat", "opencode", "host", Some(OLD_UUID));
    b.p.edit_meta(&wt, |m| {
        let tabs = m.tabs.as_mut().unwrap();
        tabs.push(agent_tab("agent-held", Some("ses_held")));
        tabs.push(agent_tab("agent-old", Some(OLD_UUID)));
    });
    b.stub.add_session("ses_before", &wt, CREATED_MS - 1);
    b.stub.add_session("ses_mine", &wt, CREATED_MS + 1);
    b.stub.add_session("ses_held", &wt, CREATED_MS + 5);
    b.stub.add_session("ses_foreign", &b.p.root, CREATED_MS + 6);
    let mut child = stub::session_value("ses_child", &wt.to_string_lossy(), CREATED_MS + 7);
    child["parentID"] = json!("ses_mine");
    b.stub.add_session_value(child);

    let (code, v) = b.call("POST", "worktrees/feat/open", Some(json!({}))).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(b.saved(&wt, "root").unwrap(), "ses_mine");
    assert_eq!(b.saved(&wt, "agent-held").unwrap(), "ses_held");
    let made = b.saved(&wt, "agent-old").unwrap();
    assert!(!["ses_before", "ses_mine", "ses_held", OLD_UUID].contains(&made.as_str()));
    let mut launched = b.launched(3).await;
    launched.sort();
    let mut expected = vec!["ses_mine".to_string(), "ses_held".to_string(), made];
    expected.sort();
    assert_eq!(launched, expected);

    // Deleted in OpenCode, or belonging to another directory: replaced, never opened.
    b.stub.remove_session("ses_mine");
    b.p.edit_meta(&wt, |m| {
        for t in m
            .tabs
            .iter_mut()
            .flatten()
            .filter(|t| t.tab_id == "agent-held")
        {
            t.session_id = Some("ses_foreign".into());
        }
    });
    b.stub.remove_session("ses_held");
    assert_eq!(
        b.call("POST", "worktrees/feat/open", Some(json!({})))
            .await
            .0,
        200
    );
    b.launched(6).await;
    for tab in ["root", "agent-held"] {
        let id = b.saved(&wt, tab).unwrap();
        assert!(
            !["ses_mine", "ses_foreign", "ses_before", "ses_held"].contains(&id.as_str()),
            "{tab}: {id}"
        );
    }
}

// TS-07: a new worktree at a path used before does not pick up the earlier one's session.
#[tokio::test]
async fn ts07_a_new_worktree_never_adopts() {
    if in_private_tmux("opencode_e2e_tests::ts07_a_new_worktree_never_adopts").await {
        return;
    }
    let b = Bench::new().await;
    let body = json!({"mode": "new", "branch": "feat", "agent": "opencode"});
    assert_eq!(b.call("POST", "worktrees", Some(body.clone())).await.0, 201);
    let wt = wt_path(&b, "feat");
    let first = b.saved(&wt, "root").unwrap();
    assert_eq!(b.call("DELETE", "worktrees/feat", None).await.0, 200);
    // Newer than anything, as clock skew could make it.
    b.stub.add_session("ses_skew", &wt, 9_000_000_000_000);
    assert_eq!(b.call("POST", "worktrees", Some(body)).await.0, 201);
    let second = b.saved(&wt, "root").unwrap();
    assert!(second != first && second != "ses_skew", "{second}");
}

// TS-08: a failure refuses the root and is shown in the other tabs; nothing is lost.
#[tokio::test]
async fn ts08_a_failure_keeps_every_tab_and_id() {
    if in_private_tmux("opencode_e2e_tests::ts08_a_failure_keeps_every_tab_and_id").await {
        return;
    }
    let b = Bench::with(Stub::stopped()).await;
    b.stub.start_error("port in use");
    let root = b.p.worktree("root", "opencode", "host", Some("ses_root"));
    let other = b.p.worktree("other", "claude", "host", None);
    b.p.edit_meta(&other, |m| {
        m.tabs
            .as_mut()
            .unwrap()
            .push(agent_tab("agent-1", Some("ses_kept")))
    });

    let before = serde_json::to_value(b.p.meta(&root)).unwrap();
    let (code, v) = b.call("POST", "worktrees/root/open", Some(json!({}))).await;
    assert_eq!(code, 503, "{v}");
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("opencode service set port"),
        "{v}"
    );
    b.stub.set_version("1.18.18");
    let (code, v) = b.call("POST", "worktrees/root/open", Some(json!({}))).await;
    assert_eq!(code, 409, "{v}");
    assert!(v["error"].as_str().unwrap().contains("2.7.0"), "{v}");
    assert_eq!(serde_json::to_value(b.p.meta(&root)).unwrap(), before);
    // Creating is refused before anything exists.
    let (code, _) = b
        .call(
            "POST",
            "worktrees",
            Some(json!({"mode": "new", "branch": "new", "agent": "opencode"})),
        )
        .await;
    assert_eq!(code, 409);
    assert!(
        !b.p.app
            .git
            .list_local_branches(&b.p.app.path)
            .contains(&"new".to_string())
    );

    let (code, v) = b
        .call("POST", "worktrees/other/open", Some(json!({})))
        .await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(b.saved(&other, "agent-1").as_deref(), Some("ses_kept"));
    let pane =
        b.p.meta(&other)
            .tabs
            .unwrap()
            .into_iter()
            .find(|t| t.tab_id == "agent-1")
            .unwrap();
    let pane = pane.pane_id.unwrap();
    eventually("the reason", || {
        b.pane_text(&pane)
            .contains("Sebenza needs OpenCode 2.7.0 or later")
    })
    .await;
    // A new tab is refused, not opened on a message.
    let tabs = b.p.meta(&other).tabs.unwrap().len();
    let (code, _) = b
        .call(
            "POST",
            "worktrees/other/agent-tabs",
            Some(json!({"agent": "opencode"})),
        )
        .await;
    assert_eq!(code, 409);
    assert_eq!(b.p.meta(&other).tabs.unwrap().len(), tabs);
    assert!(b.stub.cli_calls(&["--session"]).is_empty());
}

// TS-38: racing requests share one session; the loser is told the worktree is busy.
#[tokio::test]
async fn ts38_racing_opens_create_one_session() {
    if in_private_tmux("opencode_e2e_tests::ts38_racing_opens_create_one_session").await {
        return;
    }
    let b = Bench::new().await;
    let wt = b.p.worktree("feat", "opencode", "host", Some(OLD_UUID));
    let (x, y, z) = tokio::join!(
        b.call("POST", "worktrees/feat/open", Some(json!({}))),
        b.call("POST", "worktrees/feat/open", Some(json!({}))),
        b.call("POST", "worktrees/feat/agent-terminal/refresh", None)
    );
    let mut codes = [x.0, y.0, z.0];
    codes.sort();
    assert_eq!(codes[0], 200, "{x:?} {y:?} {z:?}");
    assert!(
        codes[1..].iter().all(|c| [200, 409].contains(c)),
        "{codes:?}"
    );
    assert_eq!(b.stub.calls_with("POST").len(), 1);
    let id = b.saved(&wt, "root").unwrap();
    assert!(b.launched(1).await.iter().all(|l| *l == id));
}

// TS-27 (tab open): shell characters in a saved id reach neither the shell nor a request.
#[tokio::test]
async fn ts27_a_saved_id_that_is_not_an_id_is_never_used() {
    if in_private_tmux("opencode_e2e_tests::ts27_a_saved_id_that_is_not_an_id_is_never_used").await
    {
        return;
    }
    let b = Bench::new().await;
    let evil = "ses_x'; touch /tmp/sebenza-owned; '";
    let wt = b.p.worktree("feat", "opencode", "host", Some(evil));
    assert_eq!(
        b.call("POST", "worktrees/feat/open", Some(json!({})))
            .await
            .0,
        200
    );
    let id = b.saved(&wt, "root").unwrap();
    assert_eq!(b.launched(1).await, [id]);
    assert!(b.stub.calls_with("touch").is_empty());
}
