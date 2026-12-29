//! A fake daemon for the `diagrams` tests: the shared diagram routes over
//! the real `common` service, and just enough of the note routes to import.
//! `sebenza-server` is a binary crate, so it cannot be linked here.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::adapters::diagram_space_store::{DiagramStore, DiagramSummary};
use common::domain::shared_diagram::{DiagramFields, SharedDiagram};
use common::services::content_scan::note_scan_findings;
use common::services::diagram_space::{DiagramSpaceError, DiagramSpaceService};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

use crate::inbox_diagram::fake_daemon::{CONTROL, OPERATOR, Recorded, read_request};

const SPA_HTML: &str = "<!doctype html><html><body>Sebenza</body></html>";
/// The list hash of the fake's inbox item.
pub const LIST_HASH: &str = "list-hash-1";

struct Shared {
    space: Option<DiagramSpaceService>,
    requests: Mutex<Vec<Recorded>>,
    /// What every diagram chat route answers.
    chat: Mutex<(u16, Value)>,
}

/// A running fake daemon; it stops with the test's runtime.
pub struct FakeSpace {
    pub port: u16,
    pub dir: PathBuf,
    shared: Arc<Shared>,
}

impl FakeSpace {
    /// A daemon with no diagrams.
    pub async fn start(name: &str) -> FakeSpace {
        Self::serve(name, true).await
    }

    /// A daemon from before shared diagrams: every path is the dashboard.
    pub async fn older(name: &str) -> FakeSpace {
        Self::serve(name, false).await
    }

    async fn serve(name: &str, supported: bool) -> FakeSpace {
        let base =
            std::env::temp_dir().join(format!("sebenza-cli-space-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let dir = base.join("diagrams");
        let store = DiagramStore::with_dir(dir.clone());
        let shared = Arc::new(Shared {
            space: supported.then(|| DiagramSpaceService::new(store)),
            requests: Mutex::default(),
            chat: Mutex::default(),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = shared.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream, state.clone()));
            }
        });
        FakeSpace { port, dir, shared }
    }

    /// Every request received so far, oldest first.
    pub fn requests(&self) -> Vec<Recorded> {
        self.shared.requests.lock().unwrap().clone()
    }

    /// Answer the diagram chat routes with this from now on.
    pub fn answer_chat(&self, status: u16, body: Value) {
        *self.shared.chat.lock().unwrap() = (status, body);
    }

    /// The stored diagrams, whole.
    pub fn diagrams(&self) -> Vec<SharedDiagram> {
        let space = self.shared.space.as_ref().unwrap();
        let entries = space.list().unwrap().entries;
        entries.iter().map(|d| space.get(&d.id).unwrap()).collect()
    }
}

async fn answer(mut stream: TcpStream, shared: Arc<Shared>) {
    let Some(req) = read_request(&mut stream).await else {
        return;
    };
    shared.requests.lock().unwrap().push(req.clone());
    let (status, kind, text) = match &shared.space {
        None => (200, "text/html", SPA_HTML.to_string()),
        Some(_) if req.path.starts_with("/api/diagram-chat") => {
            let (status, body) = shared.chat.lock().unwrap().clone();
            (status, "application/json", body.to_string())
        }
        Some(space) => match route(space, &req) {
            (204, _) => (204, "application/json", String::new()),
            (status, body) => (status, "application/json", body.to_string()),
        },
    };
    let head = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        text.len()
    );
    let _ = stream.write_all(format!("{head}{text}").as_bytes()).await;
    let _ = stream.shutdown().await;
}

fn route(space: &DiagramSpaceService, req: &Recorded) -> (u16, Value) {
    let (path, query) = req.path.split_once('?').unwrap_or((&req.path, ""));
    if path.starts_with("/api/inbox/") {
        return note_route(req);
    }
    let id = path
        .strip_prefix("/api/diagrams")
        .unwrap_or_else(|| panic!("unexpected path {path}"))
        .trim_start_matches('/');
    if req.method != "GET" {
        match req.bearer() {
            Some(OPERATOR) => {}
            Some(CONTROL) => return error(403, "operator_required", "needs the operator"),
            _ => return (401, json!({ "error": "Unauthorized" })),
        }
    }
    let confirmed = req.body["confirmSensitive"] == true;
    let expected = req.body["expectedRevision"].as_str().unwrap_or("");
    let result = match req.method.as_str() {
        "GET" if id.is_empty() => space.list().map(|l| {
            let entries: Vec<Value> = l.entries.iter().map(summary).collect();
            let unreadable = l.unreadable.iter();
            let unreadable: Vec<Value> = unreadable
                .map(|u| json!({ "id": u.id, "reason": u.reason }))
                .collect();
            (200, json!({ "entries": entries, "unreadable": unreadable }))
        }),
        "GET" => space.get(id).map(|d| (200, wire(&d))),
        "POST" => space
            .create(fields(&req.body), confirmed)
            .map(|s| (201, wire(&s.diagram))),
        "PUT" => space
            .update(id, expected, fields(&req.body), confirmed)
            .map(|s| (200, wire(&s.diagram))),
        "DELETE" => space
            .delete(id, query.strip_prefix("expectedRevision=").unwrap_or(""))
            .map(|()| (204, Value::Null)),
        other => panic!("unexpected method {other}"),
    };
    result.unwrap_or_else(refusal)
}

/// An item with one note, whose scan and tokens act as the daemon's do.
fn note_route(req: &Recorded) -> (u16, Value) {
    if req.method == "GET" {
        return (200, json!({ "notes": [], "listHash": LIST_HASH }));
    }
    let confirmed = req.body["confirmSensitive"] == true;
    match req.bearer() {
        Some(OPERATOR) if confirmed => {}
        Some(CONTROL) if confirmed => {
            return error(403, "operator_required", "needs the operator");
        }
        Some(CONTROL) => {}
        _ => return (401, json!({ "error": "Unauthorized" })),
    }
    let body = req.body["body"].as_str().unwrap();
    if !confirmed && !note_scan_findings(body).is_empty() {
        return error(422, "sensitive_content", "looks sensitive");
    }
    (201, json!({ "note": { "id": "n0te1" }, "notes": [] }))
}

fn fields(body: &Value) -> DiagramFields {
    let text = |key: &str| body[key].as_str().unwrap_or("").to_string();
    DiagramFields {
        diagram_type: text("type"),
        title: text("title"),
        description: text("description"),
        tags: serde_json::from_value(body["tags"].clone()).unwrap_or_default(),
        body: text("body"),
    }
}

fn summary(d: &DiagramSummary) -> Value {
    json!({
        "id": d.id, "type": d.diagram_type, "title": d.title, "description": d.description,
        "tags": d.tags, "createdAt": d.created_at, "updatedAt": d.updated_at,
    })
}

fn wire(d: &SharedDiagram) -> Value {
    let mut v = summary(&d.clone().into());
    v["body"] = json!(d.fields.body);
    v["revision"] = json!(d.revision());
    v
}

fn error(status: u16, code: &str, message: &str) -> (u16, Value) {
    (status, json!({ "error": message, "code": code }))
}

fn refusal(e: DiagramSpaceError) -> (u16, Value) {
    let (status, code) = match &e {
        DiagramSpaceError::InvalidId => (400, "bad_request"),
        DiagramSpaceError::NotFound | DiagramSpaceError::Unreadable(_) => {
            (404, "diagram_not_found")
        }
        DiagramSpaceError::TooLarge => (413, "too_large"),
        DiagramSpaceError::Invalid(_) => (422, "invalid_diagram"),
        DiagramSpaceError::Rejected(r) => (422, r.code()),
        DiagramSpaceError::Sensitive(_) => (422, "sensitive_content"),
        DiagramSpaceError::StaleRevision(_) => (409, "stale_revision"),
        DiagramSpaceError::Full => (409, "space_full"),
        DiagramSpaceError::Io(_) => (500, "diagrams_unavailable"),
    };
    let (status, mut body) = error(status, code, &e.to_string());
    if let DiagramSpaceError::StaleRevision(d) = &e {
        body["current"] = wire(d);
    }
    (status, body)
}
