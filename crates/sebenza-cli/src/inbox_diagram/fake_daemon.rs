//! A fake Sebenza daemon for the `inbox diagram` tests.
//!
//! `sebenza-server` is a binary crate, so the CLI tests cannot link it. This
//! serves the note routes the diagram commands call, on a loopback port in
//! the test process, with the daemon's contract (application-architecture.md,
//! Interfaces): control token on plain writes, the operator token for
//! `confirm_sensitive` and version bodies (403 `operator_required` for the
//! control token), 422 `{error, code}` refusals, snake_case version rows.
//! It records every request so tests can assert what the CLI sent.
//!
//! Its validator and scan are stand-ins: a body without `<bpmn:definitions`
//! is `schema_invalid`, and one containing [`SENSITIVE_MARKER`] is
//! `sensitive_content`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The control token the fake accepts on plain writes.
pub const CONTROL: &str = "test-control-token";
/// The operator token the fake accepts on operator routes.
pub const OPERATOR: &str = "test-operator-token";
/// A synthetic label the fake's scan treats as sensitive.
pub const SENSITIVE_MARKER: &str = "SYNTHETIC-SENSITIVE-LABEL";

/// One request as the fake received it.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Value,
}

impl Recorded {
    /// The bearer token, if any.
    pub fn bearer(&self) -> Option<&str> {
        self.headers.get("authorization")?.strip_prefix("Bearer ")
    }
}

#[derive(Debug, Clone)]
struct Note {
    id: String,
    note_type: String,
    title: String,
    body: String,
    hash: String,
}

#[derive(Default)]
struct State {
    notes: Vec<Note>,
    /// `(note id, version row, old body)`.
    versions: Vec<(String, Value, String)>,
    requests: Vec<Recorded>,
    next: u32,
}

/// A running fake daemon; it stops with the test's runtime.
pub struct FakeDaemon {
    pub port: u16,
    state: Arc<Mutex<State>>,
}

impl FakeDaemon {
    /// Serve on an ephemeral loopback port, with item `item` holding one
    /// empty text note `n1` (as a new draft does).
    pub async fn start() -> FakeDaemon {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let state = Arc::new(Mutex::new(State::default()));
        {
            let mut s = state.lock().unwrap();
            let hash = next_hash(&mut s);
            s.notes.push(Note {
                id: "n1".into(),
                note_type: "text".into(),
                title: "Notes".into(),
                body: String::new(),
                hash,
            });
        }
        let shared = state.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let st = shared.clone();
                tokio::spawn(async move { serve(stream, st).await });
            }
        });
        FakeDaemon { port, state }
    }

    /// Every request received so far, oldest first.
    pub fn requests(&self) -> Vec<Recorded> {
        self.state.lock().unwrap().requests.clone()
    }

    /// The requests that changed (or tried to change) something.
    pub fn writes(&self) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| r.method != "GET")
            .collect()
    }

    /// The stored body of note `id`.
    pub fn body_of(&self, id: &str) -> Option<String> {
        let s = self.state.lock().unwrap();
        s.notes.iter().find(|n| n.id == id).map(|n| n.body.clone())
    }

    /// The type of note `id`.
    pub fn type_of(&self, id: &str) -> Option<String> {
        let s = self.state.lock().unwrap();
        s.notes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.note_type.clone())
    }

    /// How many notes the item holds.
    pub fn note_count(&self) -> usize {
        self.state.lock().unwrap().notes.len()
    }
}

fn next_hash(s: &mut State) -> String {
    s.next += 1;
    format!("hash-{}", s.next)
}

async fn serve(mut stream: TcpStream, state: Arc<Mutex<State>>) {
    let Some(req) = read_request(&mut stream).await else {
        return;
    };
    let (status, body) = {
        let mut s = state.lock().unwrap();
        s.requests.push(req.clone());
        route(&mut s, &req)
    };
    let text = body.to_string();
    let head = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        text.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(text.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// The next request on `stream`; `None` when it closes first.
pub async fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while buf.len() < head_end + len {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let raw = &buf[head_end..(head_end + len).min(buf.len())];
    let body = serde_json::from_slice(raw).unwrap_or(Value::Null);
    Some(Recorded {
        method,
        path,
        headers,
        body,
    })
}

type Reply = (u16, Value);

fn error(status: u16, code: &str, message: &str) -> Reply {
    (status, json!({ "error": message, "code": code }))
}

fn route(s: &mut State, req: &Recorded) -> Reply {
    let (path, query) = req.path.split_once('?').unwrap_or((&req.path, ""));
    let seg: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if seg.len() < 4 || seg[0] != "api" || seg[1] != "inbox" || seg[2] != "item" {
        return error(404, "not_found", "no such item");
    }
    match (req.method.as_str(), &seg[3..]) {
        ("GET", ["notes"]) => (200, notes_json(s)),
        ("POST", ["notes", "diagram", "validate"]) => validate(s, req),
        ("POST", ["notes"]) => add(s, req),
        ("PUT", ["notes", nid]) => update(s, req, nid),
        ("GET", ["notes", nid, "versions"]) => {
            operator_only(req).unwrap_or_else(|| (200, version_rows(s, nid)))
        }
        ("GET", ["notes", nid, "versions", n]) => version_body(s, req, nid, n),
        _ => {
            let _ = query;
            error(404, "not_found", "no such route")
        }
    }
}

fn notes_json(s: &State) -> Value {
    let notes: Vec<Value> = s
        .notes
        .iter()
        .map(|n| {
            json!({ "id": n.id, "type": n.note_type, "title": n.title,
                    "body": n.body, "hash": n.hash })
        })
        .collect();
    let list_hash: Vec<&str> = s.notes.iter().map(|n| n.hash.as_str()).collect();
    json!({ "notes": notes, "listHash": list_hash.join(",") })
}

fn list_hash(s: &State) -> String {
    notes_json(s)["listHash"].as_str().unwrap_or("").to_string()
}

/// The note-write guard: control token for a plain write; with
/// `confirm_sensitive`, the operator token (control → 403).
fn authorise(req: &Recorded, confirm: bool) -> Result<(), Reply> {
    let token = req.bearer().unwrap_or("");
    match (confirm, token) {
        (false, CONTROL) | (true, OPERATOR) => Ok(()),
        (true, CONTROL) => Err(error(
            403,
            "operator_required",
            "This action needs the operator: sign in from the dashboard, or run `sebenza-cli login`.",
        )),
        _ => Err((401, json!({ "error": "Unauthorized" }))),
    }
}

/// The note's body as its type is checked: BPMN by schema and scan, any
/// other type by the scan alone.
fn check_body(note_type: &str, body: &str, confirm: bool) -> Result<(), Reply> {
    match note_type {
        "diagram" => check_xml(body, confirm),
        _ => check_scan(body, confirm),
    }
}

/// The stand-in pipeline: schema, then the scan.
fn check_xml(xml: &str, confirm: bool) -> Result<(), Reply> {
    if !xml.contains("<bpmn:definitions") {
        return Err((
            422,
            json!({ "error": "the diagram does not match the BPMN schema",
                    "code": "schema_invalid",
                    "reasons": ["line 1 (model): no bpmn:definitions root"] }),
        ));
    }
    check_scan(xml, confirm)
}

fn check_scan(text: &str, confirm: bool) -> Result<(), Reply> {
    if text.contains(SENSITIVE_MARKER) && !confirm {
        return Err((
            422,
            json!({ "error": "the note's body looks like it contains sensitive content (likely PHI: SSN); the operator must confirm it",
                    "code": "sensitive_content",
                    "category": "phi", "location": "body line 3" }),
        ));
    }
    Ok(())
}

fn validate(s: &State, req: &Recorded) -> Reply {
    if let Err(r) = authorise(req, false) {
        return r;
    }
    let Some(obj) = req.body.as_object() else {
        return error(400, "bad_request", "not an object");
    };
    if obj.keys().any(|k| k != "xml" && k != "replaces_note_id") {
        return error(422, "bad_request", "unknown field");
    }
    if let Some(r) = obj.get("replaces_note_id").and_then(Value::as_str)
        && !s.notes.iter().any(|n| n.id == r)
    {
        return error(404, "note_not_found", "no such note on this item");
    }
    match check_xml(obj.get("xml").and_then(Value::as_str).unwrap_or(""), false) {
        Ok(()) => (200, json!({ "ok": true })),
        Err(r) => r,
    }
}

fn confirm_flag(req: &Recorded) -> bool {
    req.body["confirm_sensitive"].as_bool().unwrap_or(false)
}

fn add(s: &mut State, req: &Recorded) -> Reply {
    let confirm = confirm_flag(req);
    let b = &req.body;
    let body = b["body"].as_str().unwrap_or("").to_string();
    let kind = b["type"].as_str().unwrap_or("");
    if let Err(r) = authorise(req, confirm).and_then(|_| check_body(kind, &body, confirm)) {
        return r;
    }
    if b["expectedListHash"].as_str() != Some(list_hash(s).as_str()) {
        return (
            409,
            json!({ "error": "the note changed since you read it" }),
        );
    }
    let hash = next_hash(s);
    let note = Note {
        id: format!("n{}", s.notes.len() + 1),
        note_type: b["type"].as_str().unwrap_or("").into(),
        title: b["title"].as_str().unwrap_or("").into(),
        body,
        hash,
    };
    s.notes.push(note.clone());
    written(s, &note, 201)
}

fn update(s: &mut State, req: &Recorded, nid: &str) -> Reply {
    let confirm = confirm_flag(req);
    let b = &req.body;
    let body = b["body"].as_str().unwrap_or("").to_string();
    let current = s.notes.iter().find(|n| n.id == nid);
    let kind = b["type"]
        .as_str()
        .or(current.map(|n| n.note_type.as_str()))
        .unwrap_or("");
    if let Err(r) = authorise(req, confirm).and_then(|_| check_body(kind, &body, confirm)) {
        return r;
    }
    let Some(i) = s.notes.iter().position(|n| n.id == nid) else {
        return error(404, "note_not_found", "no such note");
    };
    if b["expectedHash"].as_str() != Some(s.notes[i].hash.as_str()) {
        return (
            409,
            json!({ "error": "the note changed since you read it" }),
        );
    }
    let old = s.notes[i].clone();
    let version = s.versions.iter().filter(|v| v.0 == nid).count() + 1;
    let row = json!({ "version": version, "generation": 1, "note_hash": old.hash,
        "sha256": "0".repeat(64), "at": "2026-12-11T00:00:00Z", "author": "operator",
        "caller": "cli", "bytes": old.body.len(), "kind": "replaced",
        "duplicate": false, "withheld": false });
    s.versions.push((nid.to_string(), row, old.body.clone()));
    let hash = next_hash(s);
    let note = &mut s.notes[i];
    note.body = body;
    note.hash = hash;
    if let Some(t) = b["type"].as_str() {
        note.note_type = t.into();
    }
    if let Some(t) = b["title"].as_str() {
        note.title = t.into();
    }
    let note = note.clone();
    written(s, &note, 200)
}

fn written(s: &State, note: &Note, status: u16) -> Reply {
    let mut v = notes_json(s);
    v["note"] = json!({ "id": note.id, "type": note.note_type, "title": note.title,
                        "body": note.body, "hash": note.hash });
    (status, v)
}

fn version_rows(s: &State, nid: &str) -> Value {
    Value::Array(
        s.versions
            .iter()
            .filter(|v| v.0 == nid)
            .map(|v| v.1.clone())
            .collect(),
    )
}

/// The daemon's refusal when `req` lacks the operator token, as the real
/// version routes answer.
fn operator_only(req: &Recorded) -> Option<Reply> {
    match req.bearer().unwrap_or("") {
        OPERATOR => None,
        CONTROL => Some(error(
            403,
            "operator_required",
            "This action needs the operator: sign in from the dashboard, or run `sebenza-cli login`.",
        )),
        _ => Some((401, json!({ "error": "Unauthorized" }))),
    }
}

fn version_body(s: &State, req: &Recorded, nid: &str, n: &str) -> Reply {
    if let Some(refused) = operator_only(req) {
        return refused;
    }
    let found = s
        .versions
        .iter()
        .find(|v| v.0 == nid && v.1["version"].as_u64() == n.parse().ok());
    match found {
        Some((_, row, body)) => {
            let mut v = row.clone();
            v["note_id"] = json!(nid);
            v["note_type"] = json!("diagram");
            v["title"] = json!("Flow");
            v["body"] = json!(body);
            (200, v)
        }
        None => error(404, "version_not_found", "no such version"),
    }
}
