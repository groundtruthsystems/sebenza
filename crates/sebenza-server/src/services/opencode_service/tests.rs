//! The client against the stub service: what it trusts, what it sends, how it reconnects.

use super::follow::{EventSink, follow};
use super::*;
use crate::opencode_test_support::stub::{PASSWORD, Stub, chmod, dead_pid, eventually};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Run a blocking client call as the server does.
async fn on<T: Send + 'static>(
    client: &Arc<OpencodeClient>,
    f: impl FnOnce(&OpencodeClient) -> T + Send + 'static,
) -> T {
    let client = client.clone();
    tokio::task::spawn_blocking(move || f(&client))
        .await
        .unwrap()
}

#[tokio::test]
async fn sessions_are_created_read_forked_and_interrupted() {
    let stub = Stub::start().await;
    let c = stub.client();
    let dir = stub.dir.to_string_lossy().to_string();
    let made = on(&c, {
        let dir = dir.clone();
        move |c| c.create("ses_a", &dir, Some("xai/grok-4.5"))
    })
    .await
    .unwrap();
    assert_eq!(made.id, "ses_a");
    assert_eq!(stub.sessions()[0]["model"]["providerID"], "xai");
    assert_eq!(on(&c, |c| c.session("ses_a")).await.unwrap(), Some(made));
    assert_eq!(on(&c, |c| c.session("ses_missing")).await.unwrap(), None);
    assert!(!on(&c, |c| c.has_messages("ses_a")).await.unwrap());
    stub.give_messages("ses_a");
    assert!(on(&c, |c| c.has_messages("ses_a")).await.unwrap());
    let copy = on(&c, |c| c.fork("ses_a")).await.unwrap().unwrap();
    assert_ne!(copy.id, "ses_a");
    assert_eq!(on(&c, |c| c.fork("ses_missing")).await.unwrap(), None);

    assert!(!on(&c, |c| c.interrupt("ses_a")).await.unwrap());
    stub.set_active("ses_a", false);
    assert_eq!(
        on(&c, |c| c.activity("ses_a")).await.unwrap(),
        SessionActivity::Running
    );
    stub.set_active("ses_a", true);
    assert_eq!(
        on(&c, |c| c.activity("ses_a")).await.unwrap(),
        SessionActivity::AwaitingPermission
    );
    assert!(on(&c, |c| c.interrupt("ses_a")).await.unwrap());
    assert_eq!(
        on(&c, |c| c.activity("ses_a")).await.unwrap(),
        SessionActivity::Inactive
    );
}

#[tokio::test]
async fn only_this_directorys_top_level_sessions_are_listed() {
    let stub = Stub::start().await;
    let here = stub.dir.clone();
    stub.add_session("ses_here", &here, 1);
    stub.add_session("ses_nested", &here.join("calls"), 2);
    let mut child = stub.sessions()[0].clone();
    child["id"] = json!("ses_child");
    child["parentID"] = json!("ses_here");
    stub.add_session_value(child);
    let c = stub.client();
    let list = on(&c, move |c| c.sessions_in(&here.to_string_lossy()))
        .await
        .unwrap();
    assert_eq!(
        list.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["ses_here"]
    );
}

/// A running process of another user, if there is one.
fn foreign_pid() -> Option<u64> {
    let out = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,uid="])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).lines().find_map(|l| {
        let (pid, uid) = l.trim().split_once(char::is_whitespace)?;
        let pid = pid.parse().ok()?;
        (uid.trim().parse() != Ok(own_uid()) && process_owner(pid).is_some()).then_some(pid)
    })
}

// TS-32: only a live process of this very user is accepted.
#[test]
fn ts32_the_service_process_must_be_this_users() {
    assert!(is_own_process(Some(1000), 1000));
    assert!(!is_own_process(Some(0), 1000));
    assert!(!is_own_process(None, 1000));
}

// A 200 Sebenza cannot read is a failure, never "no such session", "idle" or "no messages".
#[tokio::test]
async fn an_unreadable_answer_is_never_taken_for_an_empty_one() {
    let stub = Stub::start().await;
    stub.add_session("ses_a", &stub.dir, 1);
    stub.set_active("ses_a", false);
    let c = stub.client();
    let dir = stub.dir.to_string_lossy().to_string();
    for body in ["", "<html>", "{}", "[]", r#"{"data":7}"#] {
        let failed = |what: &str, r: Result<(), OpencodeError>| {
            assert_eq!(r.expect_err(what).status(), 503, "{what} {body:?}");
        };
        stub.garble("/ses_a", body);
        failed("session", on(&c, |c| c.session("ses_a").map(|_| ())).await);
        stub.garble("/api/session", body);
        let d = dir.clone();
        failed("list", on(&c, move |c| c.sessions_in(&d).map(|_| ())).await);
        stub.garble("/active", body);
        failed("check", on(&c, |c| c.check()).await);
        failed(
            "activity",
            on(&c, |c| c.activity("ses_a").map(|_| ())).await,
        );
        stub.garble("/permission", body);
        failed(
            "permission",
            on(&c, |c| c.activity("ses_a").map(|_| ())).await,
        );
        stub.garble("/message", body);
        failed(
            "messages",
            on(&c, |c| c.has_messages("ses_a").map(|_| ())).await,
        );
        stub.garble("/fork", body);
        failed("fork", on(&c, |c| c.fork("ses_a").map(|_| ())).await);
        stub.garble("/interrupt", body);
        failed(
            "interrupt",
            on(&c, |c| c.interrupt("ses_a").map(|_| ())).await,
        );
    }
    stub.garble("/nowhere", "");
    assert_eq!(
        on(&c, |c| c.session("ses_gone")).await.unwrap(),
        None,
        "a 404 is an answer"
    );
}

// TS-19: the version check gets no more of the server's environment than other calls.
#[tokio::test]
async fn ts19_the_version_check_has_a_bare_environment() {
    let stub = Stub::stopped();
    on(&stub.client(), |c| c.check_cli()).await.unwrap();
    let env = std::fs::read_to_string(stub.dir.join("version-env")).unwrap();
    assert!(env.contains("PATH="));
    for line in env.lines() {
        let key = line.split('=').next().unwrap();
        // The shell sets the last three itself.
        assert!(
            matches!(
                key,
                "PATH" | "HOME" | "LANG" | "LANGUAGE" | "PWD" | "SHLVL" | "_"
            ) || key.starts_with("LC_")
                || key.starts_with("XDG_"),
            "{key}"
        );
    }
}

// TS-32: whatever is wrong with `service.json`, nothing is sent to the port it names.
#[tokio::test]
async fn ts32_an_untrustworthy_service_file_never_gets_the_password() {
    type Change = Box<dyn FnOnce(&mut Value)>;
    let mut cases: Vec<(&str, Change)> = vec![
        ("dead process", Box::new(|v| v["pid"] = json!(dead_pid()))),
        ("no process", Box::new(|v| v["pid"] = Value::Null)),
        ("no password", Box::new(|v| v["password"] = json!(""))),
        ("old version", Box::new(|v| v["version"] = json!("2.6.9"))),
        (
            "unreadable version",
            Box::new(|v| v["version"] = json!("next")),
        ),
        (
            "not loopback",
            Box::new(|v| {
                let port = v["url"]
                    .as_str()
                    .unwrap()
                    .rsplit(':')
                    .next()
                    .unwrap()
                    .to_string();
                v["url"] = json!(format!("http://localhost:{port}"));
            }),
        ),
    ];
    // In some containers every process is this user's.
    if let Some(pid) = foreign_pid() {
        cases.push((
            "another user's process",
            Box::new(move |v| v["pid"] = json!(pid)),
        ));
    }
    for (name, change) in cases {
        let stub = Stub::start().await;
        stub.patch_service_file(change);
        let c = stub.client();
        let error = on(&c, |c| c.check()).await.expect_err(name);
        assert!(c.events().await.is_err(), "{name}");
        assert!(!error.message().contains(PASSWORD), "{name}");
        assert_eq!(stub.calls(), Vec::<String>::new(), "{name}");
        let old = name.contains("version");
        assert_eq!(error.status(), if old { 409 } else { 503 }, "{name}");
        assert_eq!(error.message().contains("2.7.0"), old, "{name}: {error:?}");
    }
    let stub = Stub::start().await;
    let c = stub.client();
    chmod(&stub.service_file(), 0o644);
    assert!(on(&c, |c| c.check()).await.is_err(), "readable by others");
    chmod(&stub.service_file(), 0o600);
    let real = stub.dir.join("real.json");
    std::fs::rename(stub.service_file(), &real).unwrap();
    std::os::unix::fs::symlink(&real, stub.service_file()).unwrap();
    assert!(on(&c, |c| c.check()).await.is_err(), "a link");
    assert!(stub.calls().is_empty());
}

// TS-32: a redirect is not followed.
#[tokio::test]
async fn ts32_a_redirect_is_refused() {
    let stub = Stub::start().await;
    let other = Stub::start().await;
    let other_url = serde_json::from_slice::<Value>(&std::fs::read(other.service_file()).unwrap())
        .unwrap()["url"]
        .as_str()
        .unwrap()
        .to_string();
    stub.redirect_to(&format!("{other_url}/api/session/active"));
    let c = stub.client();
    assert!(on(&c, |c| c.check()).await.is_err());
    assert!(other.calls().is_empty());
}

// TS-32: a proxy in the environment is ignored. The proxy is set only for a child run of
// this test, because the environment is shared by every test in the process.
#[tokio::test]
async fn ts32_a_proxy_is_not_used() {
    const CHILD: &str = "SEBENZA_TEST_PROXY_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let stub = Stub::start().await;
        let c = stub.client();
        on(&c, |c| c.check()).await.unwrap();
        assert_eq!(stub.authorized(), 1);
        return;
    }
    let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", proxy.local_addr().unwrap());
    let out = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "services::opencode_service::tests::ts32_a_proxy_is_not_used",
        ])
        .env(CHILD, "1")
        .envs(["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"].map(|k| (k, url.clone())))
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    let used = tokio::time::timeout(Duration::from_millis(50), proxy.accept()).await;
    assert!(used.is_err(), "the proxy was contacted");
}

#[tokio::test]
async fn a_refused_password_or_a_failure_shows_no_service_text() {
    let stub = Stub::start().await;
    let c = stub.client();
    stub.fail_with(Some(500));
    let failed = on(&c, |c| c.check()).await.unwrap_err();
    stub.fail_with(None);
    stub.patch_service_file(|v| v["password"] = json!("wrong"));
    let refused = on(&c, |c| c.check()).await.unwrap_err();
    assert!(refused.message().contains("refused its password"));
    for e in [failed, refused] {
        assert_eq!(e.status(), 503);
        assert!(!format!("{e:?}").contains(PASSWORD));
    }
}

// TS-14 (client half): the service is started once, and only when it is not running.
#[tokio::test]
async fn a_stopped_service_is_started_once() {
    let stub = Stub::stopped();
    stub.startable().await;
    let c = stub.client();
    let (a, b) = tokio::join!(
        on(&c, |c| c.ensure_running()),
        on(&c, |c| c.ensure_running())
    );
    assert_eq!((a, b), (Ok(()), Ok(())));
    on(&c, |c| c.ensure_running()).await.unwrap();
    let starts = stub.cli_calls(&["service", "start"]);
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].args, ["service", "start"]);
    assert!(starts[0].env.keys().all(|k| !k.starts_with("SEBENZA")));
}

#[tokio::test]
async fn a_failed_start_says_what_to_do_without_the_password() {
    let stub = Stub::stopped();
    stub.write_service_file(json!({"password": PASSWORD}));
    stub.start_error(&format!("port in use, password {PASSWORD}"));
    let c = stub.client();
    let e = on(&c, |c| c.ensure_running()).await.unwrap_err();
    assert_eq!(e.status(), 503);
    assert!(e.message().contains("port in use"), "{e:?}");
    assert!(e.message().contains("opencode service set port"));
    assert!(!e.message().contains(PASSWORD));
    assert_eq!(stub.cli_calls(&["service", "start"]).len(), 1);
}

#[tokio::test]
async fn an_old_cli_is_refused() {
    let stub = Stub::stopped();
    let c = stub.client();
    assert_eq!(on(&c, |c| c.check_cli()).await, Ok(()));
    stub.set_version("1.18.18");
    let e = on(&c, |c| c.check_cli()).await.unwrap_err();
    assert_eq!(e.status(), 409);
    assert!(e.message().contains("2.7.0") && e.message().contains("1.18.18"));
}

#[derive(Default)]
struct Recorder {
    wanted: AtomicBool,
    connected: AtomicUsize,
    lost: AtomicUsize,
    events: std::sync::Mutex<Vec<String>>,
}

impl EventSink for Recorder {
    fn wanted(&self) -> bool {
        self.wanted.load(Ordering::SeqCst)
    }
    async fn connected(&self) {
        self.connected.fetch_add(1, Ordering::SeqCst);
    }
    async fn event(&self, event: Value) {
        let kind = event["type"].as_str().unwrap_or("").to_string();
        self.events.lock().unwrap().push(kind);
    }
    fn lost(&self) {
        self.lost.fetch_add(1, Ordering::SeqCst);
    }
}

/// Drops the loop with the test.
struct Following(tokio::task::JoinHandle<()>);
impl Drop for Following {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn following(client: Arc<OpencodeClient>) -> (Arc<Recorder>, Following) {
    let sink = Arc::new(Recorder::default());
    sink.wanted.store(true, Ordering::SeqCst);
    let task = tokio::spawn(follow(client, sink.clone()));
    (sink, Following(task))
}

#[tokio::test]
async fn events_are_followed_across_a_restart_on_a_new_port() {
    let stub = Stub::start().await;
    let (sink, _task) = following(stub.client());
    eventually("connect", || sink.connected.load(Ordering::SeqCst) == 1).await;
    stub.emit_raw("data: not json\n\n: heartbeat\n\n");
    stub.emit("session.execution.started", "ses_a");
    eventually("event", || {
        sink.events
            .lock()
            .unwrap()
            .contains(&"session.execution.started".to_string())
    })
    .await;
    stub.stop_service();
    eventually("lost", || sink.lost.load(Ordering::SeqCst) >= 1).await;
    stub.run_service().await;
    eventually("reconnect", || sink.connected.load(Ordering::SeqCst) == 2).await;
    sink.wanted.store(false, Ordering::SeqCst);
    eventually("let go", || stub.listeners() == 0).await;
}

// TS-23: an oversized line and a silent stream both end the connection, and retries slow
// down.
#[tokio::test]
async fn ts23_an_oversized_line_or_silence_drops_the_connection_and_backs_off() {
    let stub = Stub::start().await;
    let mut options = stub.options();
    options.max_event = 1000;
    let (sink, _task) = following(Arc::new(OpencodeClient::new(options)));
    eventually("connect", || stub.listeners() == 1).await;
    stub.emit_raw(&"x".repeat(5000));
    eventually("dropped", || sink.lost.load(Ordering::SeqCst) == 1).await;

    let quiet = Stub::start().await;
    let mut options = quiet.options();
    options.event_silence = Duration::from_millis(60);
    options.retry_min = Duration::from_millis(50);
    options.retry_max = Duration::from_secs(10);
    let (sink, _task) = following(Arc::new(OpencodeClient::new(options)));
    let start = Instant::now();
    eventually("four connections", || {
        sink.connected.load(Ordering::SeqCst) == 4
    })
    .await;
    // 3 silences of 60 ms, and delays of 50, 100 and 200 ms.
    assert!(
        start.elapsed() >= Duration::from_millis(500),
        "{:?}",
        start.elapsed()
    );
}
