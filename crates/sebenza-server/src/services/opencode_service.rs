//! The OpenCode service over loopback HTTP.
//!
//! The service's password gives full control of every OpenCode session of this user. It is
//! read from `service.json` for each request, held in memory only, and sent only to
//! `127.0.0.1` in the authorization header. Errors are fixed text or text it was removed
//! from, so it cannot reach a log, a route or the browser.

pub(crate) mod follow;
pub(crate) mod status;
#[cfg(test)]
mod tests;

use common::adapters::git::canonical_path;
use common::services::opencode_service::{
    OpencodeError, OpencodeService, OpencodeSession, SessionActivity, basic_env, is_session_id,
    opencode_binary, opencode_version, same_directory,
};
use common::util::cli_version::opencode_version_problem;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAX_SERVICE_FILE: u64 = 64 * 1024;
const PASSWORD_REMOVED: &str = "[removed]";

/// A password that cannot be printed by accident.
#[derive(Clone)]
struct Password(String);

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(PASSWORD_REMOVED)
    }
}

/// Where the running service is, from its `service.json`.
#[derive(Debug, Clone)]
struct Endpoint {
    base: String,
    password: Password,
}

#[derive(Clone, Debug)]
pub struct OpencodeOptions {
    pub service_file: PathBuf,
    pub binary: String,
    /// Limit for one ordinary request.
    pub request_timeout: Duration,
    /// How long `service start`, and the wait for the service after it, may take.
    pub start_timeout: Duration,
    /// Largest JSON response read into memory.
    pub max_body: usize,
    /// Limits for one `session export`: a whole conversation, tool output included.
    pub export_timeout: Duration,
    pub max_export: usize,
    pub turn: crate::services::agent_stream::opencode::TurnLimits,
    /// Largest single event line.
    pub max_event: usize,
    /// The service sends a heartbeat every 15 s; silence beyond this is a dead stream.
    pub event_silence: Duration,
    pub retry_min: Duration,
    pub retry_max: Duration,
    /// How often the event loop looks for worktrees to follow.
    pub poll: Duration,
}

impl Default for OpencodeOptions {
    fn default() -> Self {
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| {
                Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
            });
        OpencodeOptions {
            service_file: state.join("opencode/service.json"),
            binary: opencode_binary(),
            request_timeout: Duration::from_secs(10),
            start_timeout: Duration::from_secs(20),
            max_body: 8 * 1024 * 1024,
            export_timeout: Duration::from_secs(30),
            max_export: 32 * 1024 * 1024,
            turn: Default::default(),
            max_event: 4 * 1024 * 1024,
            event_silence: Duration::from_secs(45),
            retry_min: Duration::from_secs(1),
            retry_max: Duration::from_secs(30),
            poll: Duration::from_secs(1),
        }
    }
}

pub struct OpencodeClient {
    pub(crate) options: OpencodeOptions,
    http: reqwest::Client,
    runtime: tokio::runtime::Handle,
    /// One `service start` at a time.
    starting: std::sync::Mutex<()>,
    /// Sessions whose status should be read again.
    rereads: std::sync::Mutex<std::collections::HashSet<String>>,
}

fn unavailable<T>(message: &str) -> Result<T, OpencodeError> {
    Err(OpencodeError::Unavailable(message.to_string()))
}

const NOT_RUNNING: &str = "The OpenCode service is not running. Opening an OpenCode tab starts it";
/// A 2xx answer Sebenza cannot read says nothing about a session, so it is never taken for
/// "not found" or "idle".
const UNREADABLE: &str = "The OpenCode service sent an answer Sebenza cannot read";
const UNREACHABLE: &str = "The OpenCode service did not answer";

impl OpencodeClient {
    /// Must be called inside a tokio runtime, whose handle the blocking methods use.
    pub fn new(options: OpencodeOptions) -> Self {
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .build()
            .expect("the HTTP client builds");
        OpencodeClient {
            options,
            http,
            runtime: tokio::runtime::Handle::current(),
            starting: std::sync::Mutex::new(()),
            rereads: Default::default(),
        }
    }

    /// The service's address and password, or why the file cannot be trusted.
    fn endpoint(&self) -> Result<Endpoint, OpencodeError> {
        use std::os::unix::fs::MetadataExt;
        let untrusted = "OpenCode's service file is not private to you, so it is not used";
        let Ok(meta) = std::fs::symlink_metadata(&self.options.service_file) else {
            return unavailable(NOT_RUNNING);
        };
        let own_uid = own_uid();
        if !meta.is_file() || meta.uid() != own_uid || meta.mode() & 0o077 != 0 {
            return unavailable(untrusted);
        }
        if meta.len() > MAX_SERVICE_FILE {
            return unavailable("OpenCode's service file could not be read");
        }
        let Some(file) = std::fs::read(&self.options.service_file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        else {
            return unavailable("OpenCode's service file could not be read");
        };
        let text = |key: &str| file.get(key).and_then(Value::as_str);
        let Some(port) = text("url").and_then(loopback_port) else {
            return unavailable("OpenCode's service is not on 127.0.0.1, so it is not used");
        };
        let alive = file
            .get("pid")
            .and_then(Value::as_u64)
            .is_some_and(|pid| is_own_process(process_owner(pid), own_uid));
        if !alive {
            return unavailable(NOT_RUNNING);
        }
        if let Some(problem) = opencode_version_problem(text("version")) {
            return Err(OpencodeError::Unsupported(format!(
                "The running OpenCode service cannot be used. {problem}"
            )));
        }
        let Some(password) = text("password").filter(|p| !p.is_empty()) else {
            return unavailable("OpenCode's service password is missing");
        };
        Ok(Endpoint {
            base: format!("http://127.0.0.1:{port}"),
            password: Password(password.to_string()),
        })
    }

    async fn send(
        &self,
        endpoint: &Endpoint,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<(StatusCode, Option<Value>), OpencodeError> {
        let mut request = self
            .http
            .request(method, format!("{}{path}", endpoint.base))
            .basic_auth("opencode", Some(&endpoint.password.0))
            .timeout(self.options.request_timeout);
        if let Some(body) = body {
            request = request.json(&body);
        }
        // The transport's own error text can hold the address; it is never passed on.
        let Ok(mut response) = request.send().await else {
            return unavailable(UNREACHABLE);
        };
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return unavailable("The OpenCode service refused its password");
        }
        let mut bytes = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if bytes.len() + chunk.len() <= self.options.max_body => {
                    bytes.extend_from_slice(&chunk)
                }
                Ok(None) => break,
                Ok(Some(_)) => return unavailable("The OpenCode service sent too much data"),
                Err(_) => return unavailable(UNREACHABLE),
            }
        }
        // Every answer the service gives is an object.
        let answer = serde_json::from_slice(&bytes).ok().filter(Value::is_object);
        Ok((status, answer))
    }

    /// One request; `None` for a 404.
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Option<Value>, OpencodeError> {
        let endpoint = self.endpoint()?;
        let (status, value) = self.send(&endpoint, method, path, body).await?;
        match status {
            s if s.is_success() => match value {
                Some(value) => Ok(Some(value)),
                None => unavailable(UNREADABLE),
            },
            StatusCode::NOT_FOUND => Ok(None),
            s => unavailable(&format!(
                "The OpenCode service refused the request (HTTP {})",
                s.as_u16()
            )),
        }
    }

    fn call_blocking(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Option<Value>, OpencodeError> {
        self.runtime.block_on(self.call(method, path, body))
    }

    /// Open the event stream.
    pub(crate) async fn events(&self) -> Result<EventStream, OpencodeError> {
        let endpoint = self.endpoint()?;
        let request = self
            .http
            .get(format!("{}/api/event", endpoint.base))
            .basic_auth("opencode", Some(&endpoint.password.0))
            .send();
        match tokio::time::timeout(self.options.request_timeout, request).await {
            Ok(Ok(response)) if response.status().is_success() => Ok(EventStream {
                response,
                buffer: Vec::new(),
                max: self.options.max_event,
                silence: self.options.event_silence,
                last_data: tokio::time::Instant::now(),
            }),
            Ok(Ok(response)) if response.status() == StatusCode::UNAUTHORIZED => {
                unavailable("The OpenCode service refused its password")
            }
            _ => unavailable(UNREACHABLE),
        }
    }

    pub(crate) async fn activity_of(&self, id: &str) -> Result<SessionActivity, OpencodeError> {
        if self.active().await?.get(id).is_none() {
            return Ok(SessionActivity::Inactive);
        }
        let open = self
            .call(Method::GET, &format!("/api/session/{id}/permission"), None)
            .await?;
        match open.as_ref().map(|v| v["data"].as_array()) {
            Some(Some(list)) if !list.is_empty() => Ok(SessionActivity::AwaitingPermission),
            Some(None) => unavailable(UNREADABLE),
            _ => Ok(SessionActivity::Running),
        }
    }

    /// The sessions running a turn, by id.
    async fn active(&self) -> Result<Value, OpencodeError> {
        match self
            .call(Method::GET, "/api/session/active", None)
            .await?
            .map(|mut v| v["data"].take())
        {
            Some(map) if map.is_object() => Ok(map),
            _ => unavailable(UNREADABLE),
        }
    }

    /// Have the status follower read this session's state again soon.
    pub(crate) fn request_reread(&self, id: &str) {
        self.rereads.lock().unwrap().insert(id.to_string());
    }

    fn take_rereads(&self) -> std::collections::HashSet<String> {
        std::mem::take(&mut *self.rereads.lock().unwrap())
    }

    async fn export_of(&self, id: &str, directory: &str) -> Result<String, OpencodeError> {
        use tokio::io::AsyncReadExt;
        let failed = "OpenCode could not export this conversation";
        let Ok(mut child) = tokio::process::Command::new(&self.options.binary)
            .args(["session", "export", id])
            .current_dir(directory)
            .env_clear()
            .envs(basic_env())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
        else {
            return unavailable(&format!("{failed}: `opencode` could not be run"));
        };
        let limit = self.options.max_export as u64;
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let stdout = child.stdout.take().expect("piped");
        let stderr = child.stderr.take().expect("piped");
        let work = async {
            // One byte over the limit tells a full export from a cut one.
            let mut stdout = stdout.take(limit + 1);
            let mut stderr = stderr.take(64 * 1024);
            let _ = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
            if out.len() as u64 > limit {
                return None;
            }
            child.wait().await.ok()
        };
        let Ok(status) = tokio::time::timeout(self.options.export_timeout, work).await else {
            return unavailable(&format!("{failed} in time"));
        };
        match status {
            None => unavailable(&format!("{failed}: it is too large")),
            Some(status) if status.success() => Ok(self.redact(&String::from_utf8_lossy(&out))),
            Some(_) => {
                let detail = self.redact(&String::from_utf8_lossy(&err));
                let detail: String = detail.trim().chars().take(400).collect();
                unavailable(&format!("{failed}: {detail}"))
            }
        }
    }

    pub(crate) async fn interrupt_of(&self, id: &str) -> Result<bool, OpencodeError> {
        match self
            .call(Method::POST, &format!("/api/session/{id}/interrupt"), None)
            .await?
        {
            None => Ok(false),
            Some(v) => match v["interrupted"].as_bool() {
                Some(stopped) => Ok(stopped),
                None => unavailable(UNREADABLE),
            },
        }
    }

    fn start_service(&self) -> Result<(), OpencodeError> {
        let failed = "The OpenCode service could not be started";
        let Ok(mut child) = Command::new(&self.options.binary)
            .args(["service", "start"])
            .env_clear()
            .envs(basic_env())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
        else {
            return unavailable(&format!("{failed}: `opencode` could not be run"));
        };
        // Read apart from the wait: the service may keep the pipe open.
        let (tx, rx) = std::sync::mpsc::channel();
        if let Some(mut stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                use std::io::Read;
                let mut chunk = [0u8; 4096];
                while let Ok(n @ 1..) = stderr.read(&mut chunk) {
                    if tx.send(chunk[..n].to_vec()).is_err() {
                        break;
                    }
                }
            });
        }
        let deadline = Instant::now() + self.options.start_timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return unavailable(&format!("{failed} in time"));
                }
            }
        };
        if status.success() {
            return Ok(());
        }
        let mut stderr = Vec::new();
        while let Ok(part) = rx.recv_timeout(Duration::from_millis(200)) {
            stderr.extend(part);
            if stderr.len() > 8 * 1024 {
                break;
            }
        }
        let detail = self.redact(&String::from_utf8_lossy(&stderr));
        let detail: String = detail.trim().chars().take(400).collect();
        unavailable(&format!(
            "{failed}: {detail}. If another program holds its port, choose one with `opencode service set port`"
        ))
    }

    /// `text` without the service password, for anything OpenCode printed.
    pub fn redact(&self, text: &str) -> String {
        let password = std::fs::read(&self.options.service_file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["password"].as_str().map(str::to_string))
            .filter(|p| !p.is_empty());
        match password {
            Some(p) => text.replace(&p, PASSWORD_REMOVED),
            None => text.to_string(),
        }
    }
}

/// Lines of the service's event stream, each within a size limit.
pub(crate) struct EventStream {
    response: reqwest::Response,
    buffer: Vec<u8>,
    max: usize,
    silence: Duration,
    last_data: tokio::time::Instant,
}

impl EventStream {
    /// The next event. `None` when the stream ended, went silent, or sent a line over the
    /// limit; the caller reconnects. Safe to cancel: nothing read is lost, and the silence
    /// limit runs on.
    pub(crate) async fn next(&mut self) -> Option<Value> {
        loop {
            while let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=end).collect();
                let event = std::str::from_utf8(&line)
                    .ok()
                    .and_then(|l| l.trim().strip_prefix("data:"))
                    .and_then(|data| serde_json::from_str(data.trim()).ok());
                if event.is_some() {
                    return event;
                }
            }
            let chunk =
                tokio::time::timeout_at(self.last_data + self.silence, self.response.chunk()).await;
            let Ok(Ok(Some(chunk))) = chunk else {
                return None;
            };
            self.last_data = tokio::time::Instant::now();
            if self.buffer.len() + chunk.len() > self.max {
                return None;
            }
            self.buffer.extend_from_slice(&chunk);
        }
    }
}

/// The port of exactly `http://127.0.0.1:<port>`.
fn loopback_port(url: &str) -> Option<u16> {
    let port = url.strip_prefix("http://127.0.0.1:")?;
    let port = port.strip_suffix('/').unwrap_or(port);
    (port.bytes().all(|b| b.is_ascii_digit()))
        .then(|| port.parse().ok())
        .flatten()
        .filter(|p| *p != 0)
}

fn own_uid() -> u32 {
    static UID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *UID.get_or_init(|| common::services::sandbox::host_user_ids().0)
}

/// The user running `pid`, or `None` when it is not running.
fn is_own_process(owner: Option<u32>, own_uid: u32) -> bool {
    owner == Some(own_uid)
}

fn process_owner(pid: u64) -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(format!("/proc/{pid}"))
            .ok()
            .map(|m| m.uid())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let out = Command::new("ps")
            .args(["-o", "uid=", "-p", &pid.to_string()])
            .output()
            .ok()?;
        String::from_utf8(out.stdout).ok()?.trim().parse().ok()
    }
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn parse_session(v: &Value) -> Option<OpencodeSession> {
    let time = |key: &str| v["time"][key].as_f64().unwrap_or(0.0) as i64;
    Some(OpencodeSession {
        id: v["id"].as_str().filter(|id| is_session_id(id))?.to_string(),
        directory: v["location"]["directory"].as_str()?.to_string(),
        parent_id: v["parentID"].as_str().map(str::to_string),
        created_ms: time("created"),
        updated_ms: time("updated"),
    })
}

/// `provider/model` or `provider/model#variant` as the API's model reference.
fn model_ref(model: &str) -> Option<Value> {
    let (provider, rest) = model.trim().split_once('/')?;
    let (id, variant) = match rest.split_once('#') {
        Some((id, variant)) => (id, Some(variant)),
        None => (rest, None),
    };
    if provider.is_empty() || id.is_empty() {
        return None;
    }
    let mut value = json!({"providerID": provider, "id": id});
    if let Some(variant) = variant {
        value["variant"] = json!(variant);
    }
    Some(value)
}

impl OpencodeService for OpencodeClient {
    fn binary(&self) -> String {
        self.options.binary.clone()
    }

    fn check_cli(&self) -> Result<(), OpencodeError> {
        match opencode_version_problem(opencode_version(&self.options.binary).as_deref()) {
            Some(problem) => Err(OpencodeError::Unsupported(problem)),
            None => Ok(()),
        }
    }

    fn check(&self) -> Result<(), OpencodeError> {
        self.runtime.block_on(self.active()).map(|_| ())
    }

    fn ensure_running(&self) -> Result<(), OpencodeError> {
        match self.check() {
            Err(OpencodeError::Unavailable(_)) => {}
            other => return other,
        }
        let _one = self.starting.lock().unwrap_or_else(|e| e.into_inner());
        // Another request may have started it while this one waited.
        if self.check().is_ok() {
            return Ok(());
        }
        self.start_service()?;
        let deadline = Instant::now() + self.options.start_timeout;
        loop {
            match self.check() {
                Err(OpencodeError::Unavailable(_)) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100))
                }
                other => return other,
            }
        }
    }

    fn session(&self, id: &str) -> Result<Option<OpencodeSession>, OpencodeError> {
        if !is_session_id(id) {
            return Ok(None);
        }
        match self.call_blocking(Method::GET, &format!("/api/session/{id}"), None)? {
            None => Ok(None),
            Some(v) => match parse_session(&v["data"]).filter(|s| s.id == id) {
                Some(session) => Ok(Some(session)),
                None => unavailable(UNREADABLE),
            },
        }
    }

    fn sessions_in(&self, directory: &str) -> Result<Vec<OpencodeSession>, OpencodeError> {
        let path = format!(
            "/api/session?limit=200&order=desc&parentID=null&directory={}",
            percent_encode(&canonical_path(directory))
        );
        let list = self
            .call_blocking(Method::GET, &path, None)?
            .unwrap_or_default();
        let Some(list) = list["data"].as_array() else {
            return unavailable(UNREADABLE);
        };
        // One entry that is not a usable session does not hide the others.
        Ok(list
            .iter()
            .filter_map(parse_session)
            .filter(|s| s.parent_id.is_none() && same_directory(&s.directory, directory))
            .collect())
    }

    fn create(
        &self,
        id: &str,
        directory: &str,
        model: Option<&str>,
    ) -> Result<OpencodeSession, OpencodeError> {
        let mut body = json!({"id": id, "location": {"directory": canonical_path(directory)}});
        if let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) {
            let Some(model) = model_ref(model) else {
                return Err(OpencodeError::Unsupported(
                    "OpenCode models are named provider/model".to_string(),
                ));
            };
            body["model"] = model;
        }
        self.call_blocking(Method::POST, "/api/session", Some(body))?
            .and_then(|v| parse_session(&v["data"]))
            .filter(|s| s.id == id && same_directory(&s.directory, directory))
            .ok_or_else(|| {
                OpencodeError::Unavailable("The OpenCode service did not create the session".into())
            })
    }

    fn fork(&self, id: &str) -> Result<Option<OpencodeSession>, OpencodeError> {
        if !is_session_id(id) {
            return Ok(None);
        }
        let path = format!("/api/session/{id}/fork");
        match self.call_blocking(Method::POST, &path, Some(json!({})))? {
            None => Ok(None),
            Some(v) => match parse_session(&v["data"]).filter(|s| s.id != id) {
                Some(copy) => Ok(Some(copy)),
                None => unavailable(UNREADABLE),
            },
        }
    }

    fn has_messages(&self, id: &str) -> Result<bool, OpencodeError> {
        if !is_session_id(id) {
            return Ok(false);
        }
        let list = self.call_blocking(
            Method::GET,
            &format!("/api/session/{id}/message?limit=1&type=user"),
            None,
        )?;
        match list.as_ref().map(|v| v["data"].as_array()) {
            None => Ok(false),
            Some(Some(list)) => Ok(!list.is_empty()),
            Some(None) => unavailable(UNREADABLE),
        }
    }

    fn interrupt(&self, id: &str) -> Result<bool, OpencodeError> {
        if !is_session_id(id) {
            return Ok(false);
        }
        self.runtime.block_on(self.interrupt_of(id))
    }

    fn activity(&self, id: &str) -> Result<SessionActivity, OpencodeError> {
        if !is_session_id(id) {
            return Ok(SessionActivity::Inactive);
        }
        self.runtime.block_on(self.activity_of(id))
    }

    fn export(&self, id: &str, directory: &str) -> Result<String, OpencodeError> {
        if !is_session_id(id) {
            return unavailable("OpenCode could not export this conversation");
        }
        self.runtime.block_on(self.export_of(id, directory))
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn only_a_plain_loopback_address_is_accepted() {
        assert_eq!(loopback_port("http://127.0.0.1:49374"), Some(49374));
        assert_eq!(loopback_port("http://127.0.0.1:80/"), Some(80));
        for bad in [
            "https://127.0.0.1:1",
            "http://localhost:1",
            "http://127.0.0.1.evil.test:1",
            "http://127.0.0.1:1@evil.test",
            "http://127.0.0.1:0",
            "http://0.0.0.0:1",
            "http://127.0.0.1:",
        ] {
            assert_eq!(loopback_port(bad), None, "{bad}");
        }
    }

    #[test]
    fn models_become_references_and_paths_are_encoded() {
        assert_eq!(
            model_ref("xai/grok-4.5#high"),
            Some(json!({"providerID": "xai", "id": "grok-4.5", "variant": "high"}))
        );
        assert_eq!(model_ref("grok-4.5"), None);
        assert_eq!(percent_encode("/a b&c"), "/a%20b%26c");
    }

    #[test]
    fn the_password_does_not_print() {
        let e = Endpoint {
            base: "http://127.0.0.1:1".into(),
            password: Password("hunter2".into()),
        };
        assert!(!format!("{e:?}").contains("hunter2"));
    }
}
