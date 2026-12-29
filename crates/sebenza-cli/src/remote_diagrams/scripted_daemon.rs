//! A daemon that answers the remote routes from a script and records what it
//! was sent. The answers have the shapes that `sebenza-server`'s own tests
//! check; it is a binary crate, so it cannot be linked here.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

use crate::inbox_diagram::fake_daemon::{Recorded, read_request};

type Script = HashMap<String, Vec<(u16, Value)>>;

struct Shared {
    script: Mutex<Script>,
    requests: Mutex<Vec<Recorded>>,
}

pub struct ScriptedDaemon {
    pub port: u16,
    /// A fresh folder for the test's files and tokens.
    pub dir: PathBuf,
    shared: Arc<Shared>,
}

impl ScriptedDaemon {
    pub async fn start(name: &str) -> Self {
        static SEQ: AtomicU16 = AtomicU16::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let folder = format!("sebenza-cli-remote-{}-{n}-{name}", std::process::id());
        let dir = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shared = Arc::new(Shared {
            script: Mutex::default(),
            requests: Mutex::default(),
        });
        let listener = listen().await;
        let port = listener.local_addr().unwrap().port();
        let state = shared.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream, state.clone()));
            }
        });
        Self { port, dir, shared }
    }

    /// Answer the next `call`, as in `"PUT /01…"` below the remote root.
    /// The last answer of a call is repeated.
    pub fn on(&self, call: &str, status: u16, body: Value) -> &Self {
        let mut script = self.shared.script.lock().unwrap();
        script.entry(call.into()).or_default().push((status, body));
        self
    }

    /// Refuse the next `call` with `code`.
    pub fn refuse(&self, call: &str, status: u16, code: &str) -> &Self {
        self.on(call, status, json!({ "error": "refused", "code": code }))
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.shared.requests.lock().unwrap().clone()
    }

    /// The calls that changed, or tried to change, something.
    pub fn changes(&self) -> Vec<String> {
        let requests = self.requests().into_iter();
        requests
            .filter(|r| r.method != "GET")
            .map(|r| call_of(&r))
            .collect()
    }
}

/// Listen below the ports the system hands out: another test expects one it
/// was given and closed to stay unused.
async fn listen() -> TcpListener {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let start = (std::process::id() % 10_000) as u16;
    loop {
        let offset = start.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed));
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", 20_000 + offset % 10_000)).await {
            return listener;
        }
    }
}

fn call_of(req: &Recorded) -> String {
    let path = req.path.split('?').next().unwrap();
    let below = path.strip_prefix("/api/remote-diagrams");
    let below = below.unwrap_or_else(|| panic!("a local route was called: {path}"));
    format!("{} {below}", req.method)
}

async fn answer(mut stream: TcpStream, shared: Arc<Shared>) {
    let Some(req) = read_request(&mut stream).await else {
        return;
    };
    shared.requests.lock().unwrap().push(req.clone());
    let (status, body) = {
        let mut script = shared.script.lock().unwrap();
        let answers = script.get_mut(&call_of(&req));
        let answers = answers.unwrap_or_else(|| panic!("unexpected {}", call_of(&req)));
        match answers.len() {
            1 => answers[0].clone(),
            _ => answers.remove(0),
        }
    };
    let (kind, text) = match &body {
        Value::Null => ("application/json", String::new()),
        Value::String(page) => ("text/html", page.clone()),
        body => ("application/json", body.to_string()),
    };
    let head = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        text.len()
    );
    let _ = stream.write_all(format!("{head}{text}").as_bytes()).await;
    let _ = stream.shutdown().await;
}
