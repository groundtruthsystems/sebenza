//! OpenCode through the real router (track `code_agent_support_20261230`).

use crate::opencode_test_support::stub::{self, Stub, eventually};
use crate::opencode_test_support::{Bench, CREATED_AT, CREATED_MS, Project, in_private_tmux};
use crate::operator_e2e_tests::{Daemon, TOKEN};
use crate::services::agent_stream::StreamEvent;
use common::domain::model::{AgentLifecycle, WorktreeTab};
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
    assert_eq!(b.launched(1).await, std::slice::from_ref(&root));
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

// TS-08: an answer that cannot be read replaces no saved session.
#[tokio::test]
async fn ts08_an_unreadable_answer_keeps_the_saved_session() {
    if in_private_tmux("opencode_e2e_tests::ts08_an_unreadable_answer_keeps_the_saved_session")
        .await
    {
        return;
    }
    let b = Bench::new().await;
    let wt = b.p.worktree("feat", "opencode", "host", Some("ses_mine"));
    b.stub.add_session("ses_mine", &wt, CREATED_MS);
    for (end, body) in [
        ("/ses_mine", "{}"),
        ("/ses_mine", "<html>"),
        ("/active", "[]"),
    ] {
        b.stub.garble(end, body);
        let (code, v) = b.call("POST", "worktrees/feat/open", Some(json!({}))).await;
        assert_eq!(code, 503, "{end} {body} {v}");
        assert_eq!(b.saved(&wt, "root").as_deref(), Some("ses_mine"));
    }
    assert_eq!(b.stub.sessions().len(), 1, "none was created");
}

// TS-11: a different `opencode` first on the pane's PATH is not the one launched.
#[tokio::test]
async fn ts11_the_checked_opencode_is_the_one_launched() {
    if in_private_tmux("opencode_e2e_tests::ts11_the_checked_opencode_is_the_one_launched").await {
        return;
    }
    let b = Bench::new().await;
    let on_path = std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join("bin/opencode");
    std::fs::remove_file(&on_path).unwrap();
    let used = b.stub.dir.join("wrong-one");
    std::fs::write(&on_path, format!("#!/bin/sh\n: > '{}'\n", used.display())).unwrap();
    crate::opencode_test_support::stub::chmod(&on_path, 0o755);
    b.opened("a", "ses_a").await;
    assert_eq!(b.launched(1).await, ["ses_a"]);
    assert!(!used.exists());
}

// TS-27 (chat stream): a saved id of another worktree, or none, shows no live chat.
#[tokio::test]
async fn ts27_a_foreign_session_is_never_streamed() {
    use futures_util::StreamExt;
    let stub = Stub::start().await;
    let d = Daemon::start_with(Default::default(), Some(stub.client())).await;
    let p = Project::new(&d);
    let mine = p.worktree("mine", "opencode", "host", Some("ses_other"));
    let other = p.worktree("other", "opencode", "host", Some("ses_other"));
    p.worktree("box", "opencode", "lxc", Some("ses_other"));
    stub.add_session("ses_other", &other, CREATED_MS);
    let first = async |branch: &str| -> serde_json::Value {
        let url = format!(
            "ws://127.0.0.1:{}/{}/ws/agents/worktrees/{branch}",
            d.port, p.app.prefix
        );
        let mut ws = tokio_tungstenite::connect_async(url).await.unwrap().0;
        let next = tokio::time::timeout(std::time::Duration::from_secs(10), ws.next());
        let text = next.await.expect("a frame").unwrap().unwrap();
        serde_json::from_str(text.to_text().unwrap()).unwrap()
    };
    for saved in [Some("ses_other"), Some("ses_gone"), None] {
        p.edit_meta(&mine, |m| {
            m.tabs.as_mut().unwrap()[0].session_id = saved.map(str::to_string)
        });
        let v = first("mine").await;
        assert_eq!(v["type"], "error", "{saved:?} {v}");
        assert!(v.to_string().contains("reopen the worktree"), "{v}");
    }
    assert_eq!(first("box").await["type"], "error");
    stub.stop_service();
    assert_eq!(first("other").await["type"], "error");
    assert_eq!(d.state.agent_stream.opencode_listeners("ses_other"), 0);
}

/// A daemon with the stub service, following its events; no terminals.
async fn followed() -> (Stub, Daemon, Project) {
    let stub = Stub::start().await;
    let d = Daemon::start_with(Default::default(), Some(stub.client())).await;
    let p = Project::new(&d);
    d.state.manager.follow_opencode();
    (stub, d, p)
}

/// Mark a worktree's terminal open, as reconciliation does when tmux has its window.
fn open(p: &Project, branch: &str) {
    let mut runtime = p.app.runtime.lock().unwrap();
    runtime.set_session_state(&format!("id-{branch}"), true, None, 1);
}

fn status(p: &Project, branch: &str) -> (AgentLifecycle, Option<String>) {
    let runtime = p.app.runtime.lock().unwrap();
    let state = runtime.get_worktree_by_branch(branch).unwrap();
    (state.agent.lifecycle, state.agent.last_error)
}

async fn becomes(p: &Project, branch: &str, want: AgentLifecycle) {
    eventually(&format!("{branch} to be {want:?}"), || {
        status(p, branch).0 == want
    })
    .await;
}

// TS-12: the status rule, for the root session only.
#[tokio::test]
async fn ts12_only_the_root_session_sets_the_status() {
    use AgentLifecycle::*;
    let (stub, _d, p) = followed().await;
    let oc = p.worktree("oc", "opencode", "host", Some("ses_root"));
    let cl = p.worktree("cl", "claude", "host", None);
    let _box = p.worktree("box", "opencode", "lxc", Some("ses_box"));
    let _none = p.worktree("none", "opencode", "host", Some(OLD_UUID));
    for wt in [&oc, &cl] {
        p.edit_meta(wt, |m| {
            let id = if m.agent == "claude" {
                "ses_incl"
            } else {
                "ses_tab"
            };
            m.tabs
                .as_mut()
                .unwrap()
                .push(agent_tab("agent-1", Some(id)));
        });
    }
    for branch in ["oc", "cl", "box", "none"] {
        open(&p, branch);
    }
    let claude = status(&p, "cl");
    becomes(&p, "oc", Idle).await;
    for (event, want) in [
        ("session.execution.started", Running),
        ("permission.asked", AwaitingPermission),
        ("permission.replied", Running),
        ("session.execution.succeeded", Idle),
        ("session.execution.started", Running),
        ("session.execution.interrupted", Idle),
    ] {
        // Nobody else's event changes anything; these arrive first.
        for other in ["ses_tab", "ses_incl", "ses_box", "ses_child", "ses_unknown"] {
            stub.emit("session.execution.failed", other);
        }
        stub.emit(event, "ses_root");
        becomes(&p, "oc", want).await;
    }
    // An error stays through a reread and ends with the next turn.
    stub.emit_raw(&format!(
        "data: {}\n\n",
        json!({"type": "session.execution.failed", "data": {"sessionID": "ses_root",
            "error": {"type": "provider.auth", "message": format!("no login {}", stub::PASSWORD)}}})
    ));
    becomes(&p, "oc", Error).await;
    assert_eq!(status(&p, "oc").1.as_deref(), Some("no login [removed]"));
    p.app.opencode.as_ref().unwrap().request_reread("ses_root");
    let reads = stub.calls_with("/api/session/active").len();
    eventually("a reread", || {
        stub.calls_with("/api/session/active").len() > reads
    })
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(status(&p, "oc").0, Error);
    stub.emit("session.execution.started", "ses_root");
    becomes(&p, "oc", Running).await;
    assert_eq!(status(&p, "oc").1, None);

    assert_eq!(status(&p, "cl"), claude);
    assert_eq!(status(&p, "box").0, Unknown);
    assert_eq!(status(&p, "none").0, Unknown);
    assert_eq!(stub.listeners(), 1, "one connection for all worktrees");
}

// TS-15: a stopped service makes every status unknown; it is found again on a new port and
// the state is read, not guessed.
#[tokio::test]
async fn ts15_status_is_unknown_without_the_service_and_recovers() {
    use AgentLifecycle::*;
    let (stub, _d, p) = followed().await;
    for (branch, session) in [
        ("a", "ses_a"),
        ("b", "ses_b"),
        ("c", "ses_c"),
        ("e", "ses_e"),
    ] {
        let wt = p.worktree(branch, "opencode", "host", Some(session));
        stub.add_session(session, &wt, CREATED_MS);
    }
    stub.set_active("ses_a", false);
    stub.set_active("ses_b", true);
    for branch in ["a", "b", "c", "e"] {
        open(&p, branch);
    }
    becomes(&p, "a", Running).await;
    becomes(&p, "b", AwaitingPermission).await;
    becomes(&p, "c", Idle).await;
    becomes(&p, "e", Idle).await;
    stub.emit("session.execution.failed", "ses_e");
    becomes(&p, "e", Error).await;

    stub.stop_service();
    for branch in ["a", "b", "c", "e"] {
        becomes(&p, branch, Unknown).await;
    }
    // While it was away, one turn ended and another began.
    stub.set_inactive("ses_a");
    stub.set_active("ses_c", false);
    stub.run_service().await;
    becomes(&p, "a", Idle).await;
    becomes(&p, "b", AwaitingPermission).await;
    becomes(&p, "c", Running).await;
    becomes(&p, "e", Error).await;

    // A service too old to use is not guessed at either.
    stub.patch_service_file(|v| v["version"] = json!("2.6.9"));
    stub.emit_close();
    becomes(&p, "b", Unknown).await;
    // Nothing started the service.
    assert!(stub.cli_calls(&["service"]).is_empty());
    // With no open OpenCode worktree there is no connection.
    stub.patch_service_file(|v| v["version"] = json!("2.7.0"));
    becomes(&p, "b", AwaitingPermission).await;
    for branch in ["a", "b", "c", "e"] {
        let mut runtime = p.app.runtime.lock().unwrap();
        runtime.set_session_state(&format!("id-{branch}"), false, None, 0);
    }
    eventually("the connection to close", || stub.listeners() == 0).await;
}

fn export_of(id: &str, directory: &str) -> String {
    let export = json!({"info": {"id": id, "location": {"directory": directory}}, "messages": [
        {"id": "msg_1", "type": "user", "time": {"created": 1}, "text": "question"},
        {"id": "msg_2", "type": "assistant", "time": {"created": 2},
            "content": [{"type": "text", "text": format!("answer {}", stub::PASSWORD)}]}]});
    format!("cat <<'EOF'\n{export}\nEOF\n")
}

// TS-30: history is the root tab's session, whichever tab is selected.
#[tokio::test]
async fn ts30_history_is_the_root_tabs_session() {
    let (stub, d, p) = followed().await;
    let wt = p.worktree("oc", "opencode", "host", Some("ses_root"));
    p.edit_meta(&wt, |m| {
        m.tabs
            .as_mut()
            .unwrap()
            .push(agent_tab("agent-1", Some("ses_tab")));
        m.active_tab_id = Some("agent-1".to_string());
    });
    stub.add_session("ses_root", &wt, CREATED_MS);
    stub.add_session("ses_tab", &wt, CREATED_MS);
    stub.on_export(&export_of("ses_root", &wt.to_string_lossy()));
    let (code, v) = d
        .send(d.spa("GET", &p.path("agents/worktrees/oc/history"), TOKEN))
        .await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["conversation"]["conversationId"], "ses_root");
    let texts: Vec<_> = v["conversation"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["question", "answer [removed]"]);
    let calls = stub.cli_calls(&["session"]);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].args, ["session", "export", "ses_root"]);
    assert!(calls[0].env.keys().all(|k| !k.starts_with("SEBENZA_")));
}

// TS-31: each reason history is unavailable is said, and nothing is started.
#[tokio::test]
async fn ts31_unavailable_history_says_why_and_starts_nothing() {
    let (stub, d, p) = followed().await;
    let wt = p.worktree("oc", "opencode", "host", Some("ses_root"));
    let _none = p.worktree("none", "opencode", "host", Some(OLD_UUID));
    stub.on_export(&export_of("ses_root", &wt.to_string_lossy()));
    let history = async |branch: &str, want: u16, says: &str| {
        let path = p.path(&format!("agents/worktrees/{branch}/history"));
        let (code, v) = d.send(d.spa("GET", &path, TOKEN)).await;
        assert_eq!(code, want, "{v}");
        assert!(v.to_string().contains(says), "{says}: {v}");
        assert!(!v.to_string().contains(stub::PASSWORD), "{v}");
    };
    history("none", 409, "no saved OpenCode session").await;
    history("oc", 409, "no longer has").await;
    stub.add_session("ses_root", &p.root, CREATED_MS);
    history("oc", 409, "no longer has").await;
    stub.remove_session("ses_root");
    stub.add_session("ses_root", &wt, CREATED_MS);

    stub.set_version("1.18.18");
    history("oc", 409, "2.7.0").await;
    stub.set_version("opencode v2.7.0");
    assert!(stub.cli_calls(&["session"]).is_empty());

    stub.on_export(&format!("echo 'broken {}' >&2; exit 3", stub::PASSWORD));
    history("oc", 503, "broken [removed]").await;
    // The export of another session or directory is never shown.
    stub.on_export(&export_of("ses_other", &wt.to_string_lossy()));
    history("oc", 503, "could not be read").await;
    stub.on_export(&export_of("ses_root", "/elsewhere"));
    history("oc", 503, "could not be read").await;

    let exports = stub.cli_calls(&["session"]).len();
    stub.stop_service();
    history("oc", 503, "Opening an OpenCode tab starts it").await;
    assert_eq!(stub.cli_calls(&["session"]).len(), exports);
    assert!(stub.cli_calls(&["service"]).is_empty());
}

/// Shell printing a turn that answers `text` and ends normally.
fn answer(text: &str) -> String {
    format!(
        r#"cat <<EOF
{{"type":"step_start","sessionID":"$SESSION","part":{{}}}}
{{"type":"text","sessionID":"$SESSION","part":{{"id":"prt_$$","text":"{text}"}}}}
{{"type":"step_finish","sessionID":"$SESSION","part":{{"reason":"stop"}}}}
EOF
"#
    )
}

/// Shell of a turn that works until it is interrupted, then ends as OpenCode's does.
const UNTIL_INTERRUPTED: &str = r#"
echo "{\"type\":\"text\",\"sessionID\":\"$SESSION\",\"part\":{\"id\":\"p\",\"text\":\"working\"}}"
while [ ! -e "$D/interrupted-$SESSION" ] && [ ! -e "$D/finish-$SESSION" ]; do sleep 0.02; done
if [ -e "$D/finish-$SESSION" ]; then
  echo "{\"type\":\"step_finish\",\"sessionID\":\"$SESSION\",\"part\":{\"reason\":\"stop\"}}"; exit 0
fi
echo "{\"type\":\"error\",\"sessionID\":\"$SESSION\",\"error\":{\"type\":\"aborted\",\"message\":\"Session interrupted: user\"}}"; exit 1
"#;

type Events = tokio::sync::broadcast::Receiver<StreamEvent>;

fn listen(b: &Bench, session: &str) -> Events {
    b.d.state.agent_stream.subscribe_opencode(session).receiver
}

/// The turn's agent messages and errors, once it is over.
async fn turn(events: &mut Events) -> (Vec<String>, Vec<String>) {
    let (mut said, mut errors) = (Vec::new(), Vec::new());
    loop {
        let event = tokio::time::timeout(std::time::Duration::from_secs(20), events.recv());
        match event.await.expect("the turn ends").unwrap() {
            StreamEvent::Upsert { message, .. } if message.role == "assistant" => {
                said.push(message.text)
            }
            StreamEvent::Error { message } => errors.push(message),
            StreamEvent::Status { running: false, .. } => return (said, errors),
            _ => {}
        }
    }
}

// TS-18, TS-19: the message reaches the root session as text, whatever it looks like, and
// the process gets only the variables it may have.
#[tokio::test]
async fn ts18_ts19_chat_text_goes_to_the_root_session_on_stdin() {
    if in_private_tmux("opencode_e2e_tests::ts18_ts19_chat_text_goes_to_the_root_session_on_stdin")
        .await
    {
        return;
    }
    let b = Bench::new().await;
    let wt = b.opened("a", "ses_a").await;
    std::fs::write(wt.join(".env.local"), "MINE=1\nSEBENZA_CONTROL_TOKEN=x\n").unwrap();
    b.stub.on_run(&answer("hello $(id)"));
    let hostile = "--auto\n--session ses_b $(touch /tmp/x) '\"; {\"a\":1}";
    let mut events = listen(&b, "ses_a");
    for bypass in [false, true] {
        let mut config = (*b.p.app.config()).clone();
        config.profiles.get_mut("default").unwrap().yolo = Some(bypass);
        b.p.app.set_config(config);
        let (code, v) = b.chat("a", hostile).await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["conversationId"], "ses_a");
        assert!(v.get("note").is_none());
        let (said, errors) = turn(&mut events).await;
        assert_eq!((said.len(), errors), (1, vec![]));
        let call = b.stub.cli_calls(&["run"]).pop().unwrap();
        let mut args = vec!["run", "--format", "json", "--session", "ses_a"];
        if bypass {
            args.push("--auto");
        }
        assert_eq!(call.args, args);
        assert_eq!(call.stdin, hostile);
        let env = call.env;
        assert_eq!(env["SEBENZA_BRANCH"], "a");
        assert_eq!(env["MINE"], "1");
        assert!(
            !env.keys().any(|k| k.starts_with("SEBENZA_CONTROL")),
            "{env:?}"
        );
        // Set for the test process, but neither basic nor a pane variable.
        assert!(!env.contains_key("SEBENZA_TEST_PRIVATE_TMUX"));
    }
    assert!(b.stub.cli_calls(&["service"]).is_empty());
}

// TS-14 (chat), TS-21, TS-40, TS-27 (chat, interrupt): what is refused, and what is not.
#[tokio::test]
async fn ts21_ts40_chat_refuses_what_it_cannot_do() {
    if in_private_tmux("opencode_e2e_tests::ts21_ts40_chat_refuses_what_it_cannot_do").await {
        return;
    }
    let b = Bench::new().await;
    let wt = b.opened("a", "ses_a").await;
    b.stub.on_run(UNTIL_INTERRUPTED);
    let runs = || b.stub.cli_calls(&["run"]).len();
    assert_eq!(b.chat("a", "  \n").await.0, 400);
    b.stub.set_version("1.18.18");
    let (code, v) = b.chat("a", "x").await;
    assert_eq!(code, 409);
    assert!(v.to_string().contains("2.7.0"), "{v}");
    b.stub.set_version("opencode v2.7.0");
    let elsewhere = "ses_elsewhere";
    b.stub.add_session(elsewhere, &b.p.root, CREATED_MS);
    for saved in [
        None,
        Some("ses_x; touch y"),
        Some("ses_gone"),
        Some(elsewhere),
    ] {
        b.p.edit_meta(&wt, |m| {
            m.tabs.as_mut().unwrap()[0].session_id = saved.map(str::to_string)
        });
        for (code, v) in [b.chat("a", "x").await, b.interrupt("a").await] {
            assert_eq!(code, 409, "{saved:?} {v}");
            assert!(v.to_string().contains("reopen the worktree"), "{v}");
        }
    }
    assert!(
        b.stub
            .calls()
            .iter()
            .all(|c| !c.contains("touch") && !c.starts_with("POST"))
    );
    b.p.edit_meta(&wt, |m| {
        m.tabs.as_mut().unwrap()[0].session_id = Some("ses_a".into())
    });
    assert_eq!(runs(), 0);

    // A terminal turn is running: accepted, with a note.
    b.stub.set_active("ses_a", false);
    let mut events = listen(&b, "ses_a");
    let (code, v) = b.chat("a", "first").await;
    assert_eq!(code, 200, "{v}");
    assert!(
        v["note"]
            .as_str()
            .unwrap()
            .contains("both messages together"),
        "{v}"
    );
    // Sebenza's own turn is: refused.
    let (code, v) = b.chat("a", "second").await;
    assert_eq!(code, 409, "{v}");
    std::fs::write(b.stub.dir.join("finish-ses_a"), "").unwrap();
    assert_eq!(
        turn(&mut events).await,
        (vec!["working".to_string()], vec![])
    );
    assert_eq!(runs(), 1);

    // A stopped service is started once for a message, and not for an interrupt.
    b.stub.stop_service();
    assert_eq!(b.interrupt("a").await.0, 503);
    assert!(b.stub.cli_calls(&["service"]).is_empty());
    b.stub.start_error("no");
    assert_eq!(b.chat("a", "x").await.0, 503);
    assert_eq!((b.stub.cli_calls(&["service"]).len(), runs()), (1, 1));
    b.stub.startable().await;
    assert_eq!(b.chat("a", "x").await.0, 200);
    assert_eq!(b.stub.cli_calls(&["service"]).len(), 2);
    turn(&mut events).await;
    assert_eq!(runs(), 2);
}

/// Everything logged by this process.
#[derive(Clone, Default)]
struct Logged(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
impl std::io::Write for Logged {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// TS-16, TS-22, TS-39, TS-33: every abnormal end is an error, is not retried, and leaks
// neither the password nor the conversation.
#[tokio::test]
async fn ts16_ts22_ts33_a_turn_that_goes_wrong_ends_with_an_error() {
    if in_private_tmux(
        "opencode_e2e_tests::ts16_ts22_ts33_a_turn_that_goes_wrong_ends_with_an_error",
    )
    .await
    {
        return;
    }
    let log = Logged::default();
    let writer = log.clone();
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .init();
    let mut stub = Stub::start().await;
    stub.limits.silence = std::time::Duration::from_millis(1500);
    stub.limits.total = std::time::Duration::from_secs(4);
    stub.limits.line = 200_000;
    stub.limits.output = 400_000;
    stub.limits.grace = std::time::Duration::from_millis(500);
    let b = Bench::with(stub).await;
    let wt = b.opened("a", "ses_a").await;
    let mut events = listen(&b, "ses_a");
    let secret = "marker-transcript";
    let say = r#"echo "{\"type\":\"text\",\"sessionID\":\"$SESSION\",\"part\":{\"id\":\"p\",\"text\":\"marker-transcript\"}}"; "#;
    let foreign = say.replace("$SESSION", "ses_other") + "sleep 60";
    let password = stub::PASSWORD;
    // Script, what the error says, and whether the turn had to be interrupted.
    let cases = [
        (
            format!("{say} echo 'bad {password}' >&2; exit 3"),
            "exit code 3): bad [removed]",
            false,
        ),
        (say.to_string(), "before finishing", false),
        (
            format!("echo garbage {secret}; exit 0"),
            "before finishing",
            false,
        ),
        (foreign, "another session", false),
        (format!("{say} sleep 60"), "silent for too long", true),
        (
            format!("while :; do {say} sleep 0.1; done"),
            "longer than",
            true,
        ),
        (
            "head -c 250000 /dev/zero | tr '\\0' x; sleep 60".to_string(),
            "printed more",
            true,
        ),
        (
            "while :; do head -c 90000 /dev/zero | tr '\\0' x; echo; done".to_string(),
            "printed more",
            true,
        ),
    ];
    for (n, (script, says, interrupted)) in cases.iter().enumerate() {
        b.stub.on_run(script);
        b.stub.set_active("ses_a", false);
        let interrupts = b.stub.calls_with("/interrupt").len();
        let (code, v) = b.chat("a", secret).await;
        assert_eq!(code, 200, "{v}");
        let (said, errors) = turn(&mut events).await;
        assert_eq!(errors.len(), 1, "{says}: {errors:?}");
        assert!(errors[0].contains(says), "{says}: {errors:?}");
        assert!(!errors[0].contains(password));
        assert_eq!(
            said.is_empty(),
            !script.starts_with(say) && !script.contains("do echo"),
            "{says}"
        );
        let now = b.stub.calls_with("/api/session/ses_a/interrupt").len();
        assert_eq!(now - interrupts, usize::from(*interrupted), "{says}");
        assert_eq!(
            b.stub.cli_calls(&["run"]).len(),
            n + 1,
            "nothing is sent twice"
        );
        b.stub.set_inactive("ses_a");
    }

    // The service dies in the middle: an error, unknown status, and no second attempt.
    b.d.state.manager.follow_opencode();
    b.stub.on_run(&format!(
        "{say} touch \"$D/up\"; while [ ! -e \"$D/down\" ]; do sleep 0.02; done; exit 1"
    ));
    assert_eq!(b.chat("a", secret).await.0, 200);
    eventually("the turn to begin", || b.stub.dir.join("up").exists()).await;
    b.stub.stop_service();
    std::fs::write(b.stub.dir.join("down"), "").unwrap();
    let (_, errors) = turn(&mut events).await;
    assert!(errors[0].contains("service is not running"), "{errors:?}");
    becomes(&b.p, "a", AgentLifecycle::Unknown).await;
    assert_eq!(b.stub.cli_calls(&["run"]).len(), cases.len() + 1);

    let log = String::from_utf8_lossy(&log.0.lock().unwrap()).to_string();
    assert!(!log.is_empty());
    assert!(
        !log.contains(password) && !log.contains(secret),
        "leaked to the log"
    );
    for dir in [&wt, &b.p.root] {
        let found = std::process::Command::new("grep")
            .args(["-rl", password])
            .arg(dir)
            .output();
        assert!(found.unwrap().stdout.is_empty(), "written to {dir:?}");
    }
    for call in b.stub.cli_calls(&[]) {
        assert!(!call.args.join(" ").contains(password));
        assert!(!call.env.values().any(|v| v.contains(password)));
    }
}

// TS-24, TS-25, TS-26: an interrupt stops one session through the service, whoever started
// its turn.
#[tokio::test]
async fn ts24_ts25_ts26_interrupt_stops_only_its_own_session() {
    if in_private_tmux("opencode_e2e_tests::ts24_ts25_ts26_interrupt_stops_only_its_own_session")
        .await
    {
        return;
    }
    use AgentLifecycle::*;
    let b = Bench::new().await;
    b.d.state.manager.follow_opencode();
    b.opened("a", "ses_a").await;
    b.opened("b", "ses_b").await;
    b.stub.on_run(UNTIL_INTERRUPTED);
    let (mut a, mut other) = (listen(&b, "ses_a"), listen(&b, "ses_b"));
    // Idle: the service says nothing runs.
    assert_eq!(b.interrupt("a").await.0, 409);
    for branch in ["a", "b"] {
        assert_eq!(b.chat(branch, "go").await.0, 200);
        b.stub.set_active(&format!("ses_{branch}"), false);
        b.stub
            .emit("session.execution.started", &format!("ses_{branch}"));
        becomes(&b.p, branch, Running).await;
    }
    // A page opened now sees the turn from its beginning.
    let replay = b.d.state.agent_stream.subscribe_opencode("ses_b").replay;
    assert!(matches!(
        replay[0],
        StreamEvent::Status { running: true, .. }
    ));

    let (code, v) = b.interrupt("a").await;
    assert_eq!(code, 200, "{v}");
    assert!(v["turnId"].as_str().unwrap().starts_with("opencode-turn:"));
    assert_eq!(turn(&mut a).await, (vec!["working".to_string()], vec![]));
    becomes(&b.p, "a", Idle).await;
    assert_eq!(status(&b.p, "b").0, Running);
    assert!(b.d.state.agent_stream.has_active_run("ses_b"));
    std::fs::write(b.stub.dir.join("finish-ses_b"), "").unwrap();
    assert_eq!(turn(&mut other).await.1, Vec::<String>::new());
    // Its process is gone but the session works on, as after a restart of Sebenza: the
    // service's word counts, and it can still be stopped.
    let reads = b.stub.calls_with("/api/session/active").len();
    eventually("a reread", || {
        b.stub.calls_with("/api/session/active").len() > reads
    })
    .await;
    assert_eq!(status(&b.p, "b").0, Running);
    let (code, v) = b.interrupt("b").await;
    assert_eq!(
        (code, v["turnId"].as_str()),
        (200, Some("opencode-turn:terminal"))
    );
    becomes(&b.p, "b", Idle).await;
    assert_eq!(
        b.stub.calls_with("/interrupt"),
        ["ses_a", "ses_a", "ses_b"].map(|s| format!("POST /api/session/{s}/interrupt"))
    );
    assert_eq!(b.stub.cli_calls(&["run"]).len(), 2);

    // TS-13: a refused password is not guessed around.
    b.stub.set_active("ses_a", false);
    b.stub
        .patch_service_file(|v| v["password"] = json!("wrong"));
    let (code, v) = b.interrupt("a").await;
    assert_eq!(code, 503, "{v}");
    b.stub.emit_close();
    becomes(&b.p, "a", Unknown).await;
    assert!(b.stub.cli_calls(&["service"]).is_empty());
}

// TS-18 (in the browser's place): one connection shows turn after turn, and a page opened
// during a turn gets it from the stream and not twice.
#[tokio::test]
async fn ts18_one_connection_carries_every_turn() {
    if in_private_tmux("opencode_e2e_tests::ts18_one_connection_carries_every_turn").await {
        return;
    }
    use futures_util::StreamExt;
    let b = Bench::new().await;
    let wt = b.opened("a", "ses_a").await;
    let connect = async || {
        let url = format!(
            "ws://127.0.0.1:{}/{}/ws/agents/worktrees/a",
            b.d.port, b.p.app.prefix
        );
        tokio_tungstenite::connect_async(url).await.unwrap().0
    };
    // Frames until the turn is over, without the user's own message.
    async fn frames<S>(ws: &mut S) -> Vec<serde_json::Value>
    where
        S: StreamExt<
                Item = Result<
                    tokio_tungstenite::tungstenite::Message,
                    tokio_tungstenite::tungstenite::Error,
                >,
            > + Unpin,
    {
        let mut out = Vec::new();
        loop {
            let next = tokio::time::timeout(std::time::Duration::from_secs(10), ws.next());
            let text = next.await.expect("a frame").unwrap().unwrap();
            let v: serde_json::Value = serde_json::from_str(text.to_text().unwrap()).unwrap();
            let over = v["type"] == "conversationStatus" && v["running"] == false;
            if v["message"]["role"] != "user" {
                out.push(v);
            }
            if over {
                return out;
            }
        }
    }
    let mut page = connect().await;
    eventually("the page to be connected", || {
        b.d.state.agent_stream.opencode_listeners("ses_a") == 1
    })
    .await;
    let mut last_order = 0;
    for text in ["one", "two"] {
        b.stub.on_run(&answer(text));
        assert_eq!(b.chat("a", "hi").await.0, 200);
        let seen = frames(&mut page).await;
        let said = seen.iter().find(|v| v["type"] == "messageUpsert").unwrap();
        assert_eq!(said["message"]["text"], text);
        assert_eq!(said["conversationId"], "ses_a");
        assert!(said["message"]["order"].as_u64().unwrap() > last_order);
        last_order = said["message"]["order"].as_u64().unwrap();
    }

    // A second page opens while a turn runs.
    b.stub.on_run(UNTIL_INTERRUPTED);
    assert_eq!(b.chat("a", "three").await.0, 200);
    let now = chrono::Utc::now().timestamp_millis() + 1000;
    let export = json!({"info": {"id": "ses_a", "location": {"directory": wt.to_string_lossy()}},
        "messages": [
            {"id": "msg_1", "type": "user", "time": {"created": 1}, "text": "earlier"},
            {"id": "msg_2", "type": "user", "time": {"created": now}, "text": "three"}]});
    b.stub.on_export(&format!("cat <<'EOF'\n{export}\nEOF\n"));
    let (_, v) = b.call("POST", "agents/worktrees/a/attach", None).await;
    let conversation = &v["conversation"];
    assert_eq!(conversation["running"], true, "{v}");
    assert_eq!(conversation["messages"].as_array().unwrap().len(), 1);
    assert_eq!(conversation["messages"][0]["text"], "earlier");
    let mut second = connect().await;
    let first = second.next().await.unwrap().unwrap();
    let first: serde_json::Value = serde_json::from_str(first.to_text().unwrap()).unwrap();
    assert_eq!(first["running"], true, "{first}");
    std::fs::write(b.stub.dir.join("finish-ses_a"), "").unwrap();
    assert!(
        frames(&mut second)
            .await
            .iter()
            .any(|v| v["message"]["text"] == "working")
    );
    // Once it is over, history has it and a new connection does not repeat it.
    assert!(
        b.d.state
            .agent_stream
            .subscribe_opencode("ses_a")
            .replay
            .is_empty()
    );
}

async fn fork(b: &Bench, branch: &str, source: Option<&str>) -> (u16, serde_json::Value) {
    let body = source.map(|id| json!({"sourceTabId": id}));
    b.call("POST", &format!("worktrees/{branch}/tabs"), body)
        .await
}

// TS-28, TS-34: a fork copies the root's or the chosen tab's session and opens on the copy,
// also from an OpenCode tab beside another agent.
#[tokio::test]
async fn ts28_a_fork_opens_on_a_copy_of_the_chosen_session() {
    if in_private_tmux("opencode_e2e_tests::ts28_a_fork_opens_on_a_copy_of_the_chosen_session")
        .await
    {
        return;
    }
    let b = Bench::new().await;
    let wt = b.opened("a", "ses_a").await;
    b.stub.give_messages("ses_a");
    // No body, an empty one and the root's own id all fork the root.
    for (n, body) in [None, Some(json!({})), Some(json!({"sourceTabId": "root"}))]
        .into_iter()
        .enumerate()
    {
        let (code, v) = b.call("POST", "worktrees/a/tabs", body).await;
        assert_eq!(code, 201, "{v}");
        let id = v["tab"]["sessionId"].as_str().unwrap().to_string();
        assert!(id.starts_with("ses_fork"), "{v}");
        assert_eq!(v["tab"]["kind"], "fork");
        assert_eq!(v["tab"]["label"], format!("Fork {}", n + 1));
        assert_eq!(b.launched(n + 2).await[n + 1], id);
        assert_eq!(b.saved(&wt, &format!("fork-{}", n + 1)), Some(id));
    }
    assert_eq!(b.saved(&wt, "root").as_deref(), Some("ses_a"));
    assert_eq!(
        b.stub.calls_with("/fork"),
        vec!["POST /api/session/ses_a/fork"; 3]
    );

    // A Claude worktree with an OpenCode tab.
    let claude = b.p.worktree("c", "claude", "host", None);
    let open = b.call("POST", "worktrees/c/open", Some(json!({}))).await;
    assert_eq!(open.0, 200, "{}", open.1);
    let (code, v) = b
        .call(
            "POST",
            "worktrees/c/agent-tabs",
            Some(json!({"agent": "opencode"})),
        )
        .await;
    assert_eq!(code, 201, "{v}");
    let source = v["tab"]["tabId"].as_str().unwrap();
    let session = v["tab"]["sessionId"].as_str().unwrap();
    b.stub.give_messages(session);
    let (code, v) = fork(&b, "c", Some(source)).await;
    assert_eq!(code, 201, "{v}");
    assert_eq!(v["tab"]["agent"], "opencode");
    let copy = v["tab"]["sessionId"].as_str().unwrap();
    assert_ne!(copy, session);
    assert_eq!(b.launched(6).await[5], copy);
    assert_eq!(b.saved(&claude, source).as_deref(), Some(session));

    // Without a tab id that worktree's root is forked by its own agent's rules.
    let forks = b.stub.calls_with("/fork").len();
    let (code, v) = fork(&b, "c", None).await;
    assert_eq!(code, 409, "{v}");
    assert!(v.to_string().contains("root session"), "{v}");
    let (code, v) = fork(&b, "c", Some("root")).await;
    assert_eq!(code, 409, "{v}");
    assert_eq!(b.stub.calls_with("/fork").len(), forks);
}

// TS-29, TS-14, TS-27, TS-10 (fork): a refused fork creates no tab and copies nothing.
#[tokio::test]
async fn ts29_a_refused_fork_creates_no_tab() {
    if in_private_tmux("opencode_e2e_tests::ts29_a_refused_fork_creates_no_tab").await {
        return;
    }
    let b = Bench::new().await;
    let wt = b.opened("a", "ses_a").await;
    b.opened("other", "ses_other").await;
    b.stub.give_messages("ses_other");
    let refused = async |source: Option<&str>, want: u16, says: &str| {
        let panes = || {
            let out = std::process::Command::new("tmux")
                .args(["list-panes", "-a", "-F", "#{pane_id}"])
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let before = (serde_json::to_value(b.p.meta(&wt)).unwrap(), panes());
        let (code, v) = fork(&b, "a", source).await;
        assert_eq!(code, want, "{v}");
        assert!(v.to_string().contains(says), "{v}");
        assert_eq!(
            (serde_json::to_value(b.p.meta(&wt)).unwrap(), panes()),
            before
        );
    };
    refused(None, 409, "no messages yet").await;
    b.stub.give_messages("ses_a");
    refused(Some("fork-9"), 404, "no tab").await;
    // A body that does not say it is JSON, as another site's page could send, is refused.
    let mut c = b.d.spa("POST", &b.p.path("worktrees/a/tabs"), TOKEN);
    c.extra = vec![("Content-Type", "text/plain".to_string())];
    assert_eq!(b.d.send(c).await.0, 415);
    for saved in [
        None,
        Some("ses_x; touch y"),
        Some("ses_gone"),
        Some("ses_other"),
    ] {
        b.p.edit_meta(&wt, |m| {
            m.tabs.as_mut().unwrap()[0].session_id = saved.map(str::to_string)
        });
        refused(None, 409, "no saved OpenCode session").await;
    }
    b.p.edit_meta(&wt, |m| {
        m.tabs.as_mut().unwrap()[0].session_id = Some("ses_a".into())
    });
    b.stub.set_version("1.18.18");
    refused(None, 409, "2.7.0").await;
    b.stub.set_version("opencode v2.7.0");
    b.stub.stop_service();
    b.stub.start_error(&format!(
        "port in use {}",
        crate::opencode_test_support::stub::PASSWORD
    ));
    refused(None, 503, "opencode service set port").await;
    let (_, v) = fork(&b, "a", None).await;
    assert!(
        !v.to_string()
            .contains(crate::opencode_test_support::stub::PASSWORD),
        "{v}"
    );
    assert_eq!(b.stub.cli_calls(&["service", "start"]).len(), 2);
    assert!(b.stub.calls_with("/fork").is_empty());
    assert!(b.stub.calls_with("touch").is_empty());
    assert_eq!(b.launched(2).await.len(), 2);

    // Started once when it can be, and then forked.
    b.stub.startable().await;
    // The copy is made but its tab does not open.
    let wrapper = PathBuf::from(std::env::var_os("HOME").unwrap()).join("bin/tmux");
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v tmux"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap();
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in *\" swap-pane \"*) echo broken >&2; exit 1;; esac\nexec {} \"$@\"\n",
        real.trim()
    );
    std::fs::write(&wrapper, script).unwrap();
    crate::opencode_test_support::stub::chmod(&wrapper, 0o755);
    refused(None, 422, "broken").await;
    assert_eq!(b.stub.calls_with("/fork").len(), 1);
    std::fs::remove_file(&wrapper).unwrap();
    assert_eq!(fork(&b, "a", None).await.0, 201);
    assert_eq!(b.stub.cli_calls(&["service", "start"]).len(), 3);
}
