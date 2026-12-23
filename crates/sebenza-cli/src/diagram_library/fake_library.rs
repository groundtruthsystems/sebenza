//! A fake daemon for the `diagram-library` tests: the library routes'
//! contract on a loopback port, over the real `common` service, so names,
//! revisions, limits and the scan behave as they do in the daemon.
//! `sebenza-server` is a binary crate, so it cannot be linked here.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::adapters::diagram_library_store::LibraryStore;
use common::domain::diagram_component::{Component, ComponentFields};
use common::services::diagram_library::{DiagramLibraryService, LibraryError};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

use crate::inbox_diagram::fake_daemon::{CONTROL, OPERATOR, Recorded, read_request};

/// The HTML an older daemon answers any unknown path with.
pub const SPA_HTML: &str = "<!doctype html><html><body>Sebenza</body></html>";

struct Shared {
    library: Option<DiagramLibraryService>,
    requests: Mutex<Vec<Recorded>>,
}

/// A running fake daemon; it stops with the test's runtime.
pub struct FakeLibrary {
    pub port: u16,
    pub dir: PathBuf,
    shared: Arc<Shared>,
}

impl FakeLibrary {
    /// A daemon with an empty library.
    pub async fn start(name: &str) -> FakeLibrary {
        Self::serve(name, true).await
    }

    /// A daemon from before the library: every path is the dashboard.
    pub async fn older(name: &str) -> FakeLibrary {
        Self::serve(name, false).await
    }

    async fn serve(name: &str, supported: bool) -> FakeLibrary {
        let base =
            std::env::temp_dir().join(format!("sebenza-cli-library-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let dir = base.join("diagram-library");
        let store = LibraryStore::with_dir(dir.clone());
        let shared = Arc::new(Shared {
            library: supported.then(|| DiagramLibraryService::new(store)),
            requests: Mutex::default(),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = shared.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream, state.clone()));
            }
        });
        FakeLibrary { port, dir, shared }
    }

    /// Every request received so far, oldest first.
    pub fn requests(&self) -> Vec<Recorded> {
        self.shared.requests.lock().unwrap().clone()
    }

    /// The stored components.
    pub fn components(&self) -> Vec<Component> {
        let library = self.shared.library.as_ref().unwrap();
        library.list().unwrap().components
    }
}

async fn answer(mut stream: TcpStream, shared: Arc<Shared>) {
    let Some(req) = read_request(&mut stream).await else {
        return;
    };
    shared.requests.lock().unwrap().push(req.clone());
    let (status, kind, text) = match &shared.library {
        None => (200, "text/html", SPA_HTML.to_string()),
        Some(library) => match route(library, &req) {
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

fn route(library: &DiagramLibraryService, req: &Recorded) -> (u16, Value) {
    let (path, query) = req.path.split_once('?').unwrap_or((&req.path, ""));
    let id = path
        .strip_prefix("/api/diagram-library")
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
        "GET" if id.is_empty() => library.list().map(|l| {
            let entries: Vec<Value> = l.components.iter().map(wire).collect();
            let unreadable = l.unreadable.iter();
            let unreadable: Vec<Value> = unreadable
                .map(|u| json!({ "id": u.id, "reason": u.reason }))
                .collect();
            (200, json!({ "entries": entries, "unreadable": unreadable }))
        }),
        "GET" => library.get(id).map(|c| (200, wire(&c))),
        "POST" => library
            .create(fields(&req.body), confirmed)
            .map(|c| (201, wire(&c))),
        "PUT" => library
            .update(id, expected, fields(&req.body), confirmed)
            .map(|c| (200, wire(&c))),
        "DELETE" => library
            .delete(id, query.strip_prefix("expectedRevision=").unwrap_or(""))
            .map(|()| (204, Value::Null)),
        other => panic!("unexpected method {other}"),
    };
    result.unwrap_or_else(refusal)
}

fn fields(body: &Value) -> ComponentFields {
    let text = |key: &str| body[key].as_str().unwrap_or("").to_string();
    ComponentFields {
        uml_type: text("umlType"),
        name: text("name"),
        stereotype: text("stereotype"),
        description: text("description"),
        tags: serde_json::from_value(body["tags"].clone()).unwrap_or_default(),
        properties: serde_json::from_value(body["properties"].clone()).unwrap_or_default(),
    }
}

fn wire(c: &Component) -> Value {
    let f = &c.fields;
    let mut v = json!({
        "id": c.id, "umlType": f.uml_type, "name": f.name, "stereotype": f.stereotype,
        "description": f.description, "tags": f.tags, "properties": f.properties,
        "createdAt": c.created_at, "updatedAt": c.updated_at,
        "revision": c.revision(), "valuesRevision": c.values_revision(),
    });
    if c.duplicate_name {
        v["duplicateName"] = json!(true);
    }
    v
}

fn error(status: u16, code: &str, message: &str) -> (u16, Value) {
    (status, json!({ "error": message, "code": code }))
}

fn refusal(e: LibraryError) -> (u16, Value) {
    let (status, code) = match &e {
        LibraryError::InvalidId => (400, "bad_request"),
        LibraryError::NotFound | LibraryError::Unreadable(_) => (404, "component_not_found"),
        LibraryError::Invalid(_) => (422, "invalid_component"),
        LibraryError::Sensitive(_) => (422, "sensitive_content"),
        LibraryError::NameTaken(_) => (409, "name_taken"),
        LibraryError::StaleRevision(_) => (409, "stale_revision"),
        LibraryError::Full => (409, "library_full"),
        LibraryError::Io(_) => (500, "library_unavailable"),
    };
    let (status, mut body) = error(status, code, &e.to_string());
    match &e {
        LibraryError::NameTaken(c) => body["existing"] = wire(c),
        LibraryError::StaleRevision(c) => body["current"] = wire(c),
        _ => {}
    }
    (status, body)
}
