//! A stand-in for OpenCode 2.7: its loopback service, and a CLI that records how it was
//! called. Shapes follow the recorded fixtures and the service's own API description.

use crate::services::agent_stream::opencode::TurnLimits;
use crate::services::opencode_service::{OpencodeClient, OpencodeOptions};
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Looked for everywhere it must not appear.
pub(crate) const PASSWORD: &str = "marker-password-7f3a";
static SEQ: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
struct Inner {
    sessions: Vec<Value>,
    with_messages: HashSet<String>,
    /// Active session → whether it waits for a permission.
    active: HashMap<String, bool>,
    calls: Vec<String>,
    /// Requests that carried an authorization header, right or wrong.
    authorized: usize,
    /// Answer every request with this status.
    fail: Option<u16>,
    /// Answer known requests whose path ends with this with 200 and this body.
    garble: Option<(String, String)>,
    /// Answer every request with a redirect to this address.
    redirect: Option<String>,
    next: usize,
}

#[derive(Clone)]
struct Shared {
    inner: Arc<Mutex<Inner>>,
    /// `None` closes every open event stream.
    events: tokio::sync::broadcast::Sender<Option<Bytes>>,
    dir: PathBuf,
}

pub(crate) struct Stub {
    pub(crate) dir: PathBuf,
    /// Limits for one chat turn; change them before the client is made.
    pub(crate) limits: TurnLimits,
    shared: Shared,
    listener: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

/// One recorded CLI call.
#[derive(Debug, Clone)]
pub(crate) struct CliCall {
    pub(crate) args: Vec<String>,
    pub(crate) env: HashMap<String, String>,
    pub(crate) stdin: String,
}

impl Stub {
    /// Service running, CLI 2.7.0, no sessions.
    pub(crate) async fn start() -> Stub {
        let stub = Stub::stopped();
        stub.run_service().await;
        stub
    }

    /// The CLI only. `opencode service start` fails until [`Stub::startable`].
    pub(crate) fn stopped() -> Stub {
        let dir = std::env::temp_dir().join(format!(
            "sebenza-oc-stub-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("calls")).unwrap();
        std::fs::write(dir.join("version"), "opencode v2.7.0\n").unwrap();
        let script = CLI.replace("@DIR@", &dir.to_string_lossy());
        std::fs::write(dir.join("opencode"), script).unwrap();
        chmod(&dir.join("opencode"), 0o755);
        Stub {
            limits: Default::default(),
            shared: Shared {
                dir: dir.clone(),
                inner: Default::default(),
                events: tokio::sync::broadcast::channel(256).0,
            },
            listener: Mutex::new(None),
            dir,
        }
    }

    async fn listen(&self) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = axum::Router::new()
            .fallback(handle)
            .with_state(self.shared.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        if let Some(old) = self.listener.lock().unwrap().replace(task) {
            old.abort();
        }
        port
    }

    /// Start, or start again on a new port.
    pub(crate) async fn run_service(&self) {
        let port = self.listen().await;
        self.write_service_file(self.service_info(port));
    }

    /// Let `opencode service start` start the service.
    pub(crate) async fn startable(&self) {
        let port = self.listen().await;
        std::fs::write(
            self.dir.join("service.next"),
            self.service_info(port).to_string(),
        )
        .unwrap();
    }

    /// The service dies, leaving its file behind as a crash does.
    pub(crate) fn stop_service(&self) {
        if let Some(task) = self.listener.lock().unwrap().take() {
            task.abort();
        }
        let mut info = self.service_info(1);
        info["pid"] = json!(dead_pid());
        self.write_service_file(info);
        let _ = self.shared.events.send(None);
    }

    pub(crate) fn service_info(&self, port: u16) -> Value {
        json!({"id": "stub", "version": "2.7.0", "url": format!("http://127.0.0.1:{port}"),
               "pid": std::process::id(), "password": PASSWORD})
    }

    pub(crate) fn service_file(&self) -> PathBuf {
        self.dir.join("service.json")
    }

    pub(crate) fn write_service_file(&self, info: Value) {
        std::fs::write(self.service_file(), info.to_string()).unwrap();
        chmod(&self.service_file(), 0o600);
    }

    /// Change fields of the current `service.json`.
    pub(crate) fn patch_service_file(&self, change: impl FnOnce(&mut Value)) {
        let mut info: Value =
            serde_json::from_slice(&std::fs::read(self.service_file()).unwrap()).unwrap();
        change(&mut info);
        self.write_service_file(info);
    }

    pub(crate) fn options(&self) -> OpencodeOptions {
        OpencodeOptions {
            service_file: self.service_file(),
            binary: self.dir.join("opencode").to_string_lossy().to_string(),
            request_timeout: Duration::from_secs(5),
            start_timeout: Duration::from_secs(5),
            retry_min: Duration::from_millis(20),
            retry_max: Duration::from_millis(200),
            poll: Duration::from_millis(20),
            turn: self.limits.clone(),
            ..OpencodeOptions::default()
        }
    }

    pub(crate) fn client(&self) -> Arc<OpencodeClient> {
        Arc::new(OpencodeClient::new(self.options()))
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.shared.inner.lock().unwrap()
    }

    pub(crate) fn add_session(&self, id: &str, directory: &Path, created_ms: i64) {
        self.add_session_value(session_value(id, &directory.to_string_lossy(), created_ms));
    }

    pub(crate) fn add_session_value(&self, session: Value) {
        self.inner().sessions.push(session);
    }

    pub(crate) fn remove_session(&self, id: &str) {
        self.inner().sessions.retain(|s| s["id"] != id);
    }

    pub(crate) fn sessions(&self) -> Vec<Value> {
        self.inner().sessions.clone()
    }

    pub(crate) fn give_messages(&self, id: &str) {
        self.inner().with_messages.insert(id.to_string());
    }

    pub(crate) fn set_active(&self, id: &str, asking: bool) {
        self.inner().active.insert(id.to_string(), asking);
    }

    pub(crate) fn set_inactive(&self, id: &str) {
        self.inner().active.remove(id);
    }

    pub(crate) fn fail_with(&self, status: Option<u16>) {
        self.inner().fail = status;
    }

    pub(crate) fn garble(&self, path_end: &str, body: &str) {
        self.inner().garble = Some((path_end.to_string(), body.to_string()));
    }

    pub(crate) fn redirect_to(&self, url: &str) {
        self.inner().redirect = Some(url.to_string());
    }

    pub(crate) fn authorized(&self) -> usize {
        self.inner().authorized
    }

    /// `METHOD path`, in order.
    pub(crate) fn calls(&self) -> Vec<String> {
        self.inner().calls.clone()
    }

    pub(crate) fn calls_with(&self, needle: &str) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|c| c.contains(needle))
            .collect()
    }

    pub(crate) fn emit(&self, kind: &str, session: &str) {
        self.emit_raw(&format!(
            "data: {}\n\n",
            json!({"id": "evt_1", "type": kind, "data": {"sessionID": session}})
        ));
    }

    pub(crate) fn emit_raw(&self, text: &str) {
        let _ = self
            .shared
            .events
            .send(Some(Bytes::copy_from_slice(text.as_bytes())));
    }

    /// End every event connection; the service stays up.
    pub(crate) fn emit_close(&self) {
        let _ = self.shared.events.send(None);
    }

    /// Open event connections.
    pub(crate) fn listeners(&self) -> usize {
        self.shared.events.receiver_count()
    }

    pub(crate) fn set_version(&self, printed: &str) {
        std::fs::write(self.dir.join("version"), format!("{printed}\n")).unwrap();
    }

    /// What `service start` prints before it fails.
    pub(crate) fn start_error(&self, stderr: &str) {
        std::fs::write(self.dir.join("start-error"), stderr).unwrap();
    }

    /// Shell run by `opencode run`, after its input was recorded. `$SESSION` is the id.
    pub(crate) fn on_run(&self, script: &str) {
        std::fs::write(self.dir.join("run.sh"), script).unwrap();
    }

    /// Shell run by `opencode session export <id>`.
    pub(crate) fn on_export(&self, script: &str) {
        std::fs::write(self.dir.join("export.sh"), script).unwrap();
    }

    /// Recorded CLI calls whose first arguments are `prefix`, oldest first.
    pub(crate) fn cli_calls(&self, prefix: &[&str]) -> Vec<CliCall> {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(self.dir.join("calls"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("done").exists())
            .collect();
        dirs.sort_by_key(|p| {
            std::fs::metadata(p.join("done"))
                .unwrap()
                .modified()
                .unwrap()
        });
        let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
        dirs.into_iter()
            .map(|d| CliCall {
                args: read(d.join("args")).lines().map(str::to_string).collect(),
                env: read(d.join("env"))
                    .lines()
                    .filter_map(|l| l.split_once('='))
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                stdin: read(d.join("stdin")),
            })
            .filter(|c| c.args.iter().zip(prefix).filter(|(a, b)| a == *b).count() == prefix.len())
            .collect()
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        if let Some(task) = self.listener.lock().unwrap().take() {
            task.abort();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(crate) fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// The id of a process that has ended.
pub(crate) fn dead_pid() -> u32 {
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

pub(crate) fn session_value(id: &str, directory: &str, created_ms: i64) -> Value {
    json!({"id": id, "projectID": "p", "title": "t", "location": {"directory": directory},
           "time": {"created": created_ms, "updated": created_ms}})
}

pub(crate) async fn eventually(what: &str, check: impl Fn() -> bool) {
    for _ in 0..500 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never happened: {what}");
}

const CLI: &str = r#"#!/bin/sh
D='@DIR@'
if [ "$1" = --version ]; then env > "$D/version-env"; cat "$D/version"; exit 0; fi
C=$(mktemp -d "$D/calls/c.XXXXXX")
for a in "$@"; do printf '%s\n' "$a"; done > "$C/args"
env > "$C/env"
case "$1 $2" in
"service start")
  : > "$C/done"
  if [ -f "$D/service.next" ]; then
    (umask 077; cat "$D/service.next" > "$D/service.tmp"); mv "$D/service.tmp" "$D/service.json"; exit 0
  fi
  cat "$D/start-error" >&2 2>/dev/null; exit 1;;
"session export") : > "$C/done"; . "$D/export.sh";;
"run "*)
  cat > "$C/stdin"; : > "$C/done"
  while [ $# -gt 0 ]; do [ "$1" = --session ] && SESSION=$2; shift; done
  . "$D/run.sh";;
*) : > "$C/done";;
esac
"#;

fn reply(status: u16, body: Value) -> Response {
    (
        StatusCode::from_u16(status).unwrap(),
        [(header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

async fn handle(
    State(shared): State<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = uri.path().to_string();
    if path == "/api/event" {
        let mut inner = shared.inner.lock().unwrap();
        inner.calls.push("GET /api/event".to_string());
        inner.authorized += usize::from(headers.contains_key(header::AUTHORIZATION));
        if inner.fail.is_some() || !authorized(&headers) {
            return reply(inner.fail.unwrap_or(401), json!({}));
        }
        let events = shared.events.subscribe();
        let first = Bytes::from_static(b"data: {\"type\":\"server.connected\",\"data\":{}}\n\n");
        let stream =
            futures_util::stream::unfold((Some(first), events), |(first, mut events)| async move {
                let next = match first {
                    Some(first) => first,
                    None => events.recv().await.ok()??,
                };
                Some((Ok::<_, std::io::Error>(next), (None, events)))
            });
        return Response::builder()
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(Body::from_stream(stream))
            .unwrap();
    }
    let mut inner = shared.inner.lock().unwrap();
    inner.calls.push(format!("{method} {uri}"));
    inner.authorized += usize::from(headers.contains_key(header::AUTHORIZATION));
    if let Some(to) = &inner.redirect {
        return (
            StatusCode::TEMPORARY_REDIRECT,
            [(header::LOCATION, to.clone())],
        )
            .into_response();
    }
    if !authorized(&headers) {
        return reply(401, json!({"message": format!("not {PASSWORD}")}));
    }
    if let Some(status) = inner.fail {
        return reply(status, json!({"message": PASSWORD}));
    }
    if let Some((_, garbled)) = inner.garble.as_ref().filter(|(end, _)| path.ends_with(end)) {
        return (StatusCode::OK, garbled.clone()).into_response();
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let parts: Vec<&str> = path.trim_start_matches("/api/session").split('/').collect();
    let id = parts.get(1).copied().unwrap_or("").to_string();
    let known = inner.sessions.iter().find(|s| s["id"] == *id).cloned();
    match (method.as_str(), id.as_str(), parts.get(2).copied()) {
        ("GET", "", _) => {
            // The real filter is exact; the client checks the directory again anyway.
            let mut list = inner.sessions.clone();
            list.sort_by_key(|s| -s["time"]["created"].as_i64().unwrap_or(0));
            reply(200, json!({"data": list, "cursor": {}}))
        }
        ("POST", "", _) => {
            inner.next += 1;
            let id = body["id"].as_str().map(str::to_string);
            let id = id.unwrap_or(format!("ses_made{}", inner.next));
            let directory = body["location"]["directory"].as_str().unwrap_or("");
            let mut session = session_value(&id, directory, now_ms());
            session["model"] = body["model"].clone();
            inner.sessions.push(session.clone());
            reply(200, json!({"data": session}))
        }
        ("GET", "active", _) => {
            let map: serde_json::Map<String, Value> = inner
                .active
                .keys()
                .map(|k| (k.clone(), json!({"type": "running"})))
                .collect();
            reply(200, json!({"data": map}))
        }
        _ if known.is_none() => reply(404, json!({"message": "not found"})),
        ("GET", _, None) => reply(200, json!({"data": known})),
        ("GET", _, Some("message")) => {
            let list = if inner.with_messages.contains(&id) {
                vec![json!({"type": "user", "text": "hi"})]
            } else {
                vec![]
            };
            reply(200, json!({"data": list, "cursor": {}}))
        }
        ("GET", _, Some("permission")) => {
            let asking = inner.active.get(&id).copied().unwrap_or(false);
            let list = if asking {
                vec![json!({"id": "per_1"})]
            } else {
                vec![]
            };
            reply(200, json!({"data": list}))
        }
        ("POST", _, Some("fork")) => {
            inner.next += 1;
            let mut copy = known.unwrap();
            copy["id"] = json!(format!("ses_fork{}", inner.next));
            copy["fork"] = json!({"sessionID": id});
            copy["time"]["created"] = json!(now_ms());
            inner.sessions.push(copy.clone());
            reply(200, json!({"data": copy}))
        }
        ("POST", _, Some("interrupt")) => {
            let was = inner.active.remove(&id).is_some();
            drop(inner);
            if was {
                // `run` scripts wait for this to end as an interrupted turn does.
                std::fs::write(shared.dir.join(format!("interrupted-{id}")), "").unwrap();
                let event =
                    json!({"type": "session.execution.interrupted", "data": {"sessionID": id}});
                let _ = shared
                    .events
                    .send(Some(Bytes::from(format!("data: {event}\n\n"))));
            }
            reply(200, json!({"interrupted": was}))
        }
        _ => reply(404, json!({})),
    }
}

/// HTTP Basic for user `opencode` and [`PASSWORD`].
fn authorized(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .is_some_and(|v| v == "Basic b3BlbmNvZGU6bWFya2VyLXBhc3N3b3JkLTdmM2E=")
}

pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
