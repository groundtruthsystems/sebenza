//! Loopback end-to-end tests for solution workspaces, close and reopen
//! (track solution_workspaces_20261222). The real router runs against a
//! temporary inbox; workspace scenarios use real git repositories so entry
//! states come from an actual reconcile.

use crate::domain::inbox_events::InboxEventKind;
use crate::operator_e2e_tests::{Daemon, TOKEN};
use crate::server::route_table::{self, Freeze};
use common::adapters::inbox_store::{EventAuthor, FrontmatterAuthor, FrontmatterPatch};
use common::domain::inbox_events::WorktreeKey;
use common::domain::model::{DraftStatus, InboxDraftView};
use common::domain::solution::{CredentialClass, SolutionPhase};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// --- Fixtures -----------------------------------------------------------

async fn solution(d: &Daemon, title: &str) -> String {
    let mut c = d.spa("POST", "/api/inbox", TOKEN);
    c.body = Some(json!({"title": title, "kind": "solution"}));
    let (code, v) = d.send(c).await;
    assert_eq!(code, 200, "{v}");
    v["id"].as_str().unwrap().to_string()
}

fn append(d: &Daemon, id: &str, kind: InboxEventKind) -> String {
    d.store
        .append_event(id, EventAuthor::operator(), None, kind)
        .unwrap()
        .event_id
}

fn approve(d: &Daemon, id: &str) {
    for phase in [
        SolutionPhase::Designing,
        SolutionPhase::Reviewing,
        SolutionPhase::Agreed,
        SolutionPhase::Approved,
    ] {
        append(d, id, InboxEventKind::SolutionPhaseChanged { phase });
    }
    append(
        d,
        id,
        InboxEventKind::DesignApproved {
            doc_hashes: BTreeMap::new(),
            credential: CredentialClass::OperatorSession,
        },
    );
}

async fn accepted(d: &Daemon, title: &str) -> String {
    let id = solution(d, title).await;
    approve(d, &id);
    id
}

async fn post(d: &Daemon, path: &str, bearer: &str, body: Value) -> (u16, Value) {
    let mut c = d.spa("POST", path, bearer);
    c.body = Some(body);
    d.send(c).await
}

async fn get(d: &Daemon, path: &str) -> Value {
    let (code, v) = d.send(d.spa("GET", path, TOKEN)).await;
    assert_eq!(code, 200, "{path}: {v}");
    v
}

async fn close(d: &Daemon, id: &str, op: &str, body: Value) -> (u16, Value) {
    post(d, &format!("/api/inbox/{id}/solution/close"), op, body).await
}

async fn list(d: &Daemon, state: &str) -> Vec<Value> {
    get(d, &format!("/api/inbox/solutions?state={state}")).await["solutions"]
        .as_array()
        .unwrap()
        .clone()
}

fn listed<'a>(rows: &'a [Value], id: &str) -> Option<&'a Value> {
    rows.iter().find(|r| r["id"] == id)
}

async fn workspace(d: &Daemon, id: &str) -> Value {
    get(d, &format!("/api/inbox/{id}/solution/workspace")).await
}

fn entry<'a>(ws: &'a Value, project: &str, branch: &str) -> &'a Value {
    ws["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["projectName"] == project && e["branch"] == branch)
        .unwrap_or_else(|| panic!("no entry {project} {branch}: {ws}"))
}

fn kinds(d: &Daemon, id: &str) -> Vec<InboxEventKind> {
    d.store
        .read_events(id)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect()
}

fn count(d: &Daemon, id: &str, f: impl Fn(&InboxEventKind) -> bool) -> usize {
    kinds(d, id).iter().filter(|k| f(k)).count()
}

fn closures(d: &Daemon, id: &str) -> usize {
    count(d, id, |k| {
        matches!(k, InboxEventKind::SolutionClosed { .. })
    })
}

/// Every file under the inbox, for byte-identity checks.
fn files(d: &Daemon) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.insert(p.clone(), std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(&d.base.join("inbox"), &mut out);
    out
}

fn handover(d: &Daemon, id: &str, project: &Path, branch: &str) {
    append(
        d,
        id,
        InboxEventKind::HandoverDrafted {
            project: project.to_string_lossy().into(),
            instruction_hash: "i".into(),
            design_hash: "d".into(),
            branch: branch.into(),
            base: None,
        },
    );
}

fn record_conversion(
    d: &Daemon,
    id: &str,
    project: &Path,
    branch: &str,
    worktree: Option<&Path>,
    outcome: &str,
    error: Option<&str>,
) {
    let InboxDraftView::Parsed(draft) = d.store.get(id).unwrap() else {
        panic!("unparsed")
    };
    let mut list = draft.frontmatter.conversions;
    let mut c = json!({
        "projectPath": project.to_string_lossy(),
        "branch": branch,
        "prompt": "Implement the approved handover",
        "at": "2026-12-22T00:00:00Z",
        "outcome": outcome,
    });
    if let Some(w) = worktree {
        c["worktreePath"] = json!(w.to_string_lossy());
    }
    if let Some(e) = error {
        c["error"] = json!(e);
    }
    list.push(serde_yaml::to_value(c).unwrap());
    d.store
        .merge_frontmatter(
            id,
            FrontmatterAuthor::Job,
            FrontmatterPatch {
                conversions: Some(list),
                ..Default::default()
            },
        )
        .unwrap();
}

fn open_request(d: &Daemon, id: &str, n: usize) {
    append(
        d,
        id,
        InboxEventKind::RequestOpened {
            request_id: format!("01REQUEST{n}"),
            worktree: WorktreeKey {
                project: "/code/acme".into(),
                branch: "factory/acme".into(),
            },
            title: "Which IdP?".into(),
            body: "Need a decision".into(),
            warnings: vec![],
            task: None,
            origin: None,
        },
    );
}

/// The route's path with its parameters filled in.
fn concrete(path: &str, id: &str) -> String {
    path.split('/')
        .map(|seg| match seg {
            "{id}" => id.to_string(),
            s if s.starts_with("{*") => "x.md".to_string(),
            s if s.starts_with('{') => "x".to_string(),
            s => s.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// A raw request, for headers `Daemon::send` does not return.
async fn raw(d: &Daemon, head: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(format!("127.0.0.1:{}", d.port))
        .await
        .unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut out = vec![0u8; 4096];
    let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut out))
        .await
        .unwrap()
        .unwrap();
    String::from_utf8_lossy(&out[..n]).to_string()
}

fn status_of(response: &str) -> u16 {
    response.split_whitespace().nth(1).unwrap().parse().unwrap()
}

// --- Git fixtures ---------------------------------------------------------

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn repo(d: &Daemon, name: &str) -> PathBuf {
    let dir = d.base.join("repos").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("README.md"), name).unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-qm", "init"]);
    dir.canonicalize().unwrap()
}

fn add_worktree(repo: &Path, branch: &str) -> PathBuf {
    let name = format!(
        "{}-{}",
        repo.file_name().unwrap().to_string_lossy(),
        branch.replace('/', "-")
    );
    let path = repo.with_file_name(name);
    git(
        repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            branch,
            path.to_str().unwrap(),
        ],
    );
    path.canonicalize().unwrap()
}

/// Register `repo` with the daemon and reconcile it, as a dashboard view would.
fn load(d: &Daemon, repo: &Path) -> String {
    let app = d.state.manager.add_ephemeral(repo.to_str().unwrap());
    app.reconciliation.reconcile(&app.path, &app.runtime, true);
    app.prefix.clone()
}

/// One created member: a real worktree on `branch` in `repo`.
fn created(d: &Daemon, id: &str, repo: &Path, branch: &str) -> PathBuf {
    let wt = add_worktree(repo, branch);
    record_conversion(d, id, repo, branch, Some(&wt), "created", None);
    wt
}

// --- The route table (A-R4, S-04, S-07, S-01) ------------------------------

// TS-46 (classification): every route that changes one inbox item says how a
// closed solution treats it; an unclassified one fails here.
#[test]
fn ts46_every_item_mutation_is_classified() {
    let specs = route_table::specs();
    let mut seen = std::collections::HashSet::new();
    for s in &specs {
        assert!(
            seen.insert((s.method.clone(), s.path)),
            "{} {} twice",
            s.method,
            s.path
        );
        let item_write = s.path.starts_with("/api/inbox/{id}") && s.method != "GET";
        match (item_write, s.freeze) {
            (true, Freeze::Open) => panic!("{} {} changes an item, unclassified", s.method, s.path),
            (false, Freeze::Frozen | Freeze::Exempt(_)) => {
                panic!("{} {} is not an item write", s.method, s.path)
            }
            _ => {}
        }
    }
    let exempt: Vec<_> = specs
        .iter()
        .filter(|s| matches!(s.freeze, Freeze::Exempt(_)))
        .map(|s| s.path)
        .collect();
    assert_eq!(exempt.len(), 5, "{exempt:?}");
}

// TS-46: on a closed solution every frozen route answers 409
// `solution_closed`, for the operator and the control token, and nothing on
// disk changes.
#[tokio::test]
async fn ts46_every_frozen_route_refuses_a_closed_solution() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Frozen").await;
    d.store
        .write_solution_doc(&id, "requirements.md", "# R", None)
        .unwrap();
    assert_eq!(close(&d, &id, &op, json!({"note": "done"})).await.0, 200);
    let before = files(&d);
    let frozen: Vec<_> = route_table::specs()
        .into_iter()
        .filter(|s| s.freeze == Freeze::Frozen)
        .collect();
    assert!(frozen.len() >= 30, "{}", frozen.len());
    for s in &frozen {
        for bearer in [op.as_str(), TOKEN] {
            let mut c = d.spa(s.method.as_str(), &concrete(s.path, &id), bearer);
            c.body = Some(json!({}));
            let (code, v) = d.send(c).await;
            assert_eq!(
                (code, v["code"].as_str()),
                (409, Some("solution_closed")),
                "{} {}: {v}",
                s.method,
                s.path
            );
        }
    }
    assert_eq!(files(&d), before, "nothing written");
    // An unauthenticated caller learns nothing about closure.
    let mut c = d.spa("POST", &format!("/api/inbox/{id}/comments"), "wrong");
    c.body = Some(json!({"body": "x"}));
    assert_eq!(d.send(c).await.0, 401);
}

// TS-03 + TS-57: every inbox GET the router mounts refuses a foreign Host,
// with no CORS header to read it by.
#[tokio::test]
async fn ts03_ts57_inbox_reads_refuse_a_foreign_host() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Hosted").await;
    let gets: Vec<_> = route_table::specs()
        .into_iter()
        .filter(|s| s.method == "GET" && s.path.starts_with("/api/inbox"))
        .collect();
    assert!(gets.len() >= 20, "{}", gets.len());
    for s in &gets {
        let host = format!("rebind.example:{}", d.port);
        let response = raw(
            &d,
            &format!(
                "GET {} HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nAuthorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n",
                concrete(s.path, &id)
            ),
        )
        .await;
        assert_eq!(status_of(&response), 403, "{}: {response}", s.path);
        assert!(
            !response
                .to_ascii_lowercase()
                .contains("access-control-allow-origin"),
            "{}",
            s.path
        );
    }
}

// TS-57: the lists carry no paths, note bodies or closure note.
#[tokio::test]
async fn ts57_the_lists_carry_no_paths_or_bodies() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Private").await;
    let (_, lh) = d.state.inbox.notes(&id).unwrap();
    d.state
        .inbox
        .add_note(
            &id,
            &None,
            &lh,
            "general",
            "Brief",
            "SECRET-NOTE-BODY",
            None,
        )
        .unwrap();
    record_conversion(
        &d,
        &id,
        Path::new("/code/secret-path/acme"),
        "factory/acme",
        Some(Path::new("/code/secret-path/wt")),
        "created",
        None,
    );
    let other = accepted(&d, "Open").await;
    record_conversion(
        &d,
        &other,
        Path::new("/code/secret-path/portal"),
        "factory/portal",
        None,
        "failed",
        None,
    );
    close(&d, &id, &op, json!({"note": "SECRET-CLOSE-NOTE"})).await;
    for state in ["active", "closed"] {
        let body = serde_json::to_string(&list(&d, state).await).unwrap();
        for secret in ["secret-path", "SECRET-NOTE-BODY", "SECRET-CLOSE-NOTE"] {
            assert!(
                !body.contains(secret),
                "{state} list leaks {secret}: {body}"
            );
        }
    }
    let row = list(&d, "closed").await;
    assert_eq!(listed(&row, &id).unwrap()["projects"], json!(["acme"]));
}

// TS-01: the terminal and agent sockets refuse a foreign Origin, and a
// foreign Host even when Origin agrees with it; same-origin loopback reaches
// the handler (here: no such project, so no PTY is attached).
#[tokio::test]
async fn ts01_terminal_sockets_refuse_foreign_origins() {
    let d = Daemon::start().await;
    let me = format!("127.0.0.1:{}", d.port);
    let upgrade = |path: &str, host: &str, origin: &str| {
        format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        )
    };
    let evil = format!("rebind.example:{}", d.port);
    for path in ["/demo/ws/main", "/demo/ws/agents/worktrees/main"] {
        let foreign_origin = raw(&d, &upgrade(path, &me, "http://attacker.example")).await;
        assert_eq!(status_of(&foreign_origin), 403, "{path}: {foreign_origin}");
        let foreign_host = raw(&d, &upgrade(path, &evil, &format!("http://{evil}"))).await;
        assert_eq!(status_of(&foreign_host), 403, "{path}: {foreign_host}");
        let same = raw(&d, &upgrade(path, &me, &format!("http://{me}"))).await;
        assert_eq!(status_of(&same), 404, "{path}: {same}");
    }
}

// TS-13: a workspace URL loaded directly is served the SPA.
#[tokio::test]
async fn ts13_a_workspace_url_serves_the_spa() {
    let d = Daemon::start().await;
    let response = raw(
        &d,
        &format!(
            "GET /inbox/solutions/01ARZ3NDEKTSV4RRFFQ69G5FAV?page=graph HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
            d.port
        ),
    )
    .await;
    assert_eq!(status_of(&response), 200, "{response}");
    assert!(
        response.to_ascii_lowercase().contains("text/html"),
        "{response}"
    );
}

// --- Lists (UC-01, UC-05) ---------------------------------------------------

// TS-05 + TS-07 + TS-08: the rail lists accepted solutions in every later
// phase, and nothing else.
#[tokio::test]
async fn ts05_ts07_ts08_the_rail_lists_accepted_solutions_only() {
    let d = Daemon::start().await;
    let handed = accepted(&d, "Handed over").await;
    append(
        &d,
        &handed,
        InboxEventKind::SolutionPhaseChanged {
            phase: SolutionPhase::Handover,
        },
    );
    open_request(&d, &handed, 1);
    let cycling = accepted(&d, "Cycling").await;
    let never = solution(&d, "Never approved").await;
    let note = d.state.inbox.create("A note").unwrap().id;
    let dropped = accepted(&d, "Legacy dropped").await;
    d.store
        .merge_frontmatter(
            &dropped,
            FrontmatterAuthor::Editor,
            FrontmatterPatch {
                status: Some(DraftStatus::Dropped),
                ..Default::default()
            },
        )
        .unwrap();

    let rows = list(&d, "active").await;
    let row = listed(&rows, &handed).expect("handover listed");
    assert_eq!(
        (&row["title"], &row["phase"], row["openRequests"].as_u64()),
        (&json!("Handed over"), &json!("handover"), Some(1))
    );
    assert!(row["projects"].is_array());
    for absent in [&never, &note, &dropped] {
        assert!(listed(&rows, absent).is_none(), "{absent} listed");
    }
    assert!(listed(&list(&d, "closed").await, &dropped).is_none());

    for (phase, name) in [
        (SolutionPhase::Revising, "revising"),
        (SolutionPhase::Reviewing, "reviewing"),
        (SolutionPhase::Escalated, "escalated"),
        (SolutionPhase::Revising, "revising"),
        (SolutionPhase::Reviewing, "reviewing"),
        (SolutionPhase::Agreed, "agreed"),
    ] {
        append(&d, &cycling, InboxEventKind::SolutionPhaseChanged { phase });
        let rows = list(&d, "active").await;
        assert_eq!(
            listed(&rows, &cycling).expect("still listed")["phase"],
            name
        );
        assert_eq!(workspace(&d, &cycling).await["phase"], name);
    }
}

// TS-39 + TS-53: closing takes a solution off the rail and its requests out
// of the counts; the archive lists both closed ones with their dates.
#[tokio::test]
async fn ts39_ts53_closed_solutions_leave_the_rail_for_the_archive() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let a = accepted(&d, "First").await;
    let b = accepted(&d, "Second").await;
    open_request(&d, &a, 1);
    open_request(&d, &a, 2);
    let summary = get(&d, "/api/inbox/summary").await;
    let before = summary["openRequests"].as_u64().unwrap();
    assert!(before >= 2, "{summary}");

    assert_eq!(close(&d, &a, &op, json!({})).await.0, 200);
    assert_eq!(close(&d, &b, &op, json!({})).await.0, 200);
    assert!(list(&d, "active").await.is_empty());
    let summary = get(&d, "/api/inbox/summary").await;
    assert_eq!(summary["openRequests"].as_u64().unwrap(), before - 2);
    let drafts = get(&d, "/api/inbox?includeCompleted=true").await;
    let row = drafts["drafts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == a)
        .unwrap()
        .clone();
    assert!(row["closedAt"].is_string(), "{row}");
    assert_eq!(row["openRequestCount"].as_u64().unwrap_or(0), 0);

    let archived = list(&d, "closed").await;
    assert_eq!(archived.len(), 2);
    assert_eq!(archived[0]["id"], b, "newest close first");
    assert!(archived.iter().all(|r| r["closedAt"].is_string()));
}

async fn inbox_ids(d: &Daemon, query: &str) -> Vec<String> {
    let mut ids: Vec<String> = get(d, &format!("/api/inbox{query}")).await["drafts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_string())
        .collect();
    ids.sort();
    ids
}

fn sorted(ids: &[&String]) -> Vec<String> {
    let mut ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
    ids.sort();
    ids
}

// TS-05 (inbox_completed_filter): the default list and the item's closedAt
// follow a close, a reopen and a drop.
#[tokio::test]
async fn filter_ts05_the_inbox_list_follows_close_reopen_and_drop() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Shipped").await;
    let note = d.state.inbox.create("Idea").unwrap().id;
    assert_eq!(inbox_ids(&d, "").await, sorted(&[&id, &note]));

    assert_eq!(close(&d, &id, &op, json!({})).await.0, 200);
    assert_eq!(inbox_ids(&d, "").await, sorted(&[&note]));
    let item = get(&d, &format!("/api/inbox/{id}")).await;
    assert!(item["closedAt"].is_string(), "{item}");

    let (code, v) = post(
        &d,
        &format!("/api/inbox/{id}/solution/reopen"),
        &op,
        json!({}),
    )
    .await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(inbox_ids(&d, "").await, sorted(&[&id, &note]));
    let item = get(&d, &format!("/api/inbox/{id}")).await;
    assert!(item.get("closedAt").is_none(), "{item}");

    d.state.inbox.drop_draft(&note).unwrap();
    assert_eq!(inbox_ids(&d, "").await, sorted(&[&id]));
}

// TS-06 (inbox_completed_filter): either flag lists everything.
#[tokio::test]
async fn filter_ts06_either_flag_lists_completed_items() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let closed = accepted(&d, "Shipped").await;
    let active = d.state.inbox.create("Idea").unwrap().id;
    let dropped = d.state.inbox.create("Never mind").unwrap().id;
    d.state.inbox.drop_draft(&dropped).unwrap();
    assert_eq!(close(&d, &closed, &op, json!({})).await.0, 200);

    let all = sorted(&[&closed, &active, &dropped]);
    for (query, want) in [
        ("", sorted(&[&active])),
        ("?includeCompleted=true", all.clone()),
        ("?includeDropped=true", all.clone()),
        ("?includeCompleted=true&includeDropped=true", all.clone()),
        ("?includeDropped=false", sorted(&[&active])),
    ] {
        assert_eq!(inbox_ids(&d, query).await, want, "{query}");
    }
}

// TS-06 (inbox_completed_filter): the page and `inbox ls` hide an item that
// does not parse only while it is a closed solution.
#[tokio::test]
async fn filter_ts06_unparseable_items_are_hidden_only_when_closed() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let closed = accepted(&d, "Shipped").await;
    assert_eq!(close(&d, &closed, &op, json!({})).await.0, 200);
    let open = d.state.inbox.create("Idea").unwrap().id;
    for id in [&closed, &open] {
        let file = d.store.dir().join(format!("{id}.md"));
        std::fs::write(file, "---\nstatus: [unterminated\n---\nbody\n").unwrap();
    }
    assert_eq!(inbox_ids(&d, "").await, sorted(&[&open]));
    let page = "?includeCompleted=true";
    let ls_all = "?includeCompleted=true&includeDropped=true";
    for query in [page, ls_all] {
        assert_eq!(inbox_ids(&d, query).await, sorted(&[&closed, &open]));
    }

    // A damaged line after the close may have been a reopen.
    let log = d.store.dir().join(format!("{closed}.events.jsonl"));
    let mut text = std::fs::read_to_string(&log).unwrap();
    text.push_str("{\"type\":\"solution_reop\n");
    std::fs::write(&log, text).unwrap();
    for query in ["", page, ls_all] {
        assert_eq!(inbox_ids(&d, query).await, sorted(&[&closed, &open]));
    }
}

// TS-07 (inbox_completed_filter): search keeps to the scope.
#[tokio::test]
async fn filter_ts07_search_keeps_to_the_scope() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let by_title = d.state.inbox.create("Billing export").unwrap().id;
    let by_body = d.state.inbox.create("Other").unwrap().id;
    let empty = common::domain::model::FileRevision::of_body("").body_hash;
    d.state
        .inbox
        .save_body(&by_body, &empty, "about BILLING")
        .unwrap();
    d.state.inbox.create("Unrelated").unwrap();
    let raw_id = "01ARZ3NDEKTSV4RRFFQ69G5FAV".to_string();
    std::fs::write(
        d.store.dir().join(format!("{raw_id}.md")),
        "---\nstatus: [unterminated\n---\nbilling\n",
    )
    .unwrap();
    let closed = accepted(&d, "Billing shipped").await;
    assert_eq!(close(&d, &closed, &op, json!({})).await.0, 200);
    let dropped = d.state.inbox.create("Billing idea").unwrap().id;
    d.state.inbox.drop_draft(&dropped).unwrap();

    assert_eq!(
        inbox_ids(&d, "?search=billing").await,
        sorted(&[&by_title, &by_body, &raw_id])
    );
    assert_eq!(
        inbox_ids(&d, "?search=billing&includeCompleted=true").await,
        sorted(&[&by_title, &by_body, &raw_id, &closed, &dropped])
    );
}

// TS-10: the rail's list stays fast with 200 items and touches no project.
#[tokio::test]
async fn ts10_the_active_list_is_fast_at_200_items() {
    let d = Daemon::start().await;
    for n in 0..200 {
        let id = d.state.inbox.create(&format!("Item {n}")).unwrap().id;
        if n % 4 == 0 {
            d.store
                .merge_frontmatter(
                    &id,
                    FrontmatterAuthor::Editor,
                    FrontmatterPatch {
                        title: Some(format!("Solution {n}")),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
    }
    for n in 0..50 {
        accepted(&d, &format!("Accepted {n}")).await;
    }
    let mut times = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        assert_eq!(list(&d, "active").await.len(), 50);
        times.push(t.elapsed());
    }
    times.sort();
    let p95 = times[18];
    assert!(p95 < Duration::from_millis(200), "p95 {p95:?}");
    assert!(d.state.manager.list().is_empty(), "no project was loaded");
}

// --- Workspace projection (UC-03) -------------------------------------------

// TS-18: two projects sharing a branch name each resolve to their own
// project's prefix and worktree.
#[tokio::test]
async fn ts18_projects_sharing_a_branch_keep_their_own_prefix() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Shared").await;
    let alpha = repo(&d, "alpha");
    let beta = repo(&d, "beta");
    let wa = created(&d, &id, &alpha, "factory/shared");
    let wb = created(&d, &id, &beta, "factory/shared");
    let (pa, pb) = (load(&d, &alpha), load(&d, &beta));
    let ws = workspace(&d, &id).await;
    let a = entry(&ws, "alpha", "factory/shared");
    let b = entry(&ws, "beta", "factory/shared");
    assert_eq!((&a["state"], &b["state"]), (&json!("live"), &json!("live")));
    assert_eq!(
        (a["prefix"].as_str(), b["prefix"].as_str()),
        (Some(pa.as_str()), Some(pb.as_str()))
    );
    assert_ne!(pa, pb);
    assert_eq!(a["worktreePath"], json!(wa.to_string_lossy()));
    assert_eq!(b["worktreePath"], json!(wb.to_string_lossy()));
}

// TS-19 + TS-28: a failed then created conversion is one entry, created
// winning; a failed one alone is `failed` with its error.
#[tokio::test]
async fn ts19_ts28_conversions_project_to_one_entry_per_worktree() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Conversions").await;
    let alpha = repo(&d, "alpha");
    handover(&d, &id, &alpha, "factory/a");
    record_conversion(
        &d,
        &id,
        &alpha,
        "factory/a",
        None,
        "failed",
        Some("git said no"),
    );
    created(&d, &id, &alpha, "factory/a");
    record_conversion(
        &d,
        &id,
        &alpha,
        "factory/b",
        None,
        "failed",
        Some("disk full"),
    );
    load(&d, &alpha);
    let ws = workspace(&d, &id).await;
    let a: Vec<_> = ws["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["branch"] == "factory/a")
        .collect();
    assert_eq!(a.len(), 1, "{ws}");
    assert_eq!(a[0]["state"], "live");
    let b = entry(&ws, "alpha", "factory/b");
    assert_eq!(
        (&b["state"], &b["error"]),
        (&json!("failed"), &json!("disk full"))
    );
}

// TS-29: a removed worktree, another item's origin, or a path or branch
// mismatch is `missing`; an absent origin with both matching is `live`.
#[tokio::test]
async fn ts29_a_worktree_must_match_to_be_live() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Missing").await;
    let alpha = repo(&d, "alpha");
    created(&d, &id, &alpha, "factory/ok");
    let removed = created(&d, &id, &alpha, "factory/removed");
    git(&alpha, &["worktree", "remove", removed.to_str().unwrap()]);
    let foreign = created(&d, &id, &alpha, "factory/foreign");
    std::fs::create_dir_all(foreign.join(".ai/sebenza")).unwrap();
    std::fs::write(
        foreign.join(common::services::inbox_convert::ORIGIN_REL_PATH),
        r#"{"draftId":"01ARZ3NDEKTSV4RRFFQ69G5FAV"}"#,
    )
    .unwrap();
    let elsewhere = add_worktree(&alpha, "factory/moved");
    record_conversion(
        &d,
        &id,
        &alpha,
        "factory/moved",
        Some(&elsewhere.with_file_name("not-there")),
        "created",
        None,
    );
    let renamed = add_worktree(&alpha, "factory/renamed-now");
    record_conversion(
        &d,
        &id,
        &alpha,
        "factory/renamed",
        Some(&renamed),
        "created",
        None,
    );
    load(&d, &alpha);
    let ws = workspace(&d, &id).await;
    assert_eq!(entry(&ws, "alpha", "factory/ok")["state"], "live");
    for branch in [
        "factory/removed",
        "factory/foreign",
        "factory/moved",
        "factory/renamed",
    ] {
        assert_eq!(entry(&ws, "alpha", branch)["state"], "missing", "{branch}");
    }
}

// TS-27: a running conversion for an entry reads `creating`, with or
// without an earlier failure.
#[tokio::test]
async fn ts27_a_running_conversion_reads_creating() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Creating").await;
    let alpha = repo(&d, "alpha");
    handover(&d, &id, &alpha, "factory/a");
    load(&d, &alpha);
    let target = |branch: &str| crate::services::solution_jobs::JobTarget {
        project: alpha.to_string_lossy().into(),
        branch: branch.into(),
    };
    let jobs = d.state.solution.jobs();
    jobs.begin_with(&id, "convert", "convert", Some(target("factory/a")))
        .unwrap();
    assert_eq!(
        entry(&workspace(&d, &id).await, "alpha", "factory/a")["state"],
        "creating"
    );
    jobs.end(&id, None);
    record_conversion(&d, &id, &alpha, "factory/a", None, "failed", Some("x"));
    jobs.begin_with(&id, "convert", "convert", Some(target("factory/a")))
        .unwrap();
    assert_eq!(
        entry(&workspace(&d, &id).await, "alpha", "factory/a")["state"],
        "creating"
    );
    jobs.end(&id, None);
    assert_eq!(
        entry(&workspace(&d, &id).await, "alpha", "factory/a")["state"],
        "failed"
    );
}

// TS-31: drafted, deferred and approved-unconverted handovers are pending;
// a rejected one is not a member.
#[tokio::test]
async fn ts31_unconverted_handovers_are_pending() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Handovers").await;
    let p = |n: &str| PathBuf::from(format!("/code/{n}"));
    for n in ["drafted", "deferred", "approved", "rejected"] {
        handover(&d, &id, &p(n), &format!("factory/{n}"));
    }
    append(
        &d,
        &id,
        InboxEventKind::HandoverDeferred {
            project: "/code/deferred".into(),
            credential: CredentialClass::OperatorSession,
        },
    );
    append(
        &d,
        &id,
        InboxEventKind::HandoverApproved {
            project: "/code/approved".into(),
            instruction_hash: "i".into(),
            design_hash: "d".into(),
            branch: "factory/approved".into(),
            base: None,
            credential: CredentialClass::OperatorSession,
        },
    );
    append(
        &d,
        &id,
        InboxEventKind::HandoverRejected {
            project: "/code/rejected".into(),
            reason: common::domain::solution::HandoverRejectReason::Other,
            comment: "not this one".into(),
            credential: CredentialClass::OperatorSession,
            revision: None,
        },
    );
    let ws = workspace(&d, &id).await;
    for n in ["drafted", "deferred", "approved"] {
        assert_eq!(
            entry(&ws, n, &format!("factory/{n}"))["state"],
            "pending",
            "{n}"
        );
    }
    assert!(
        !ws["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["projectName"] == "rejected"),
        "{ws}"
    );
}

// TS-32: an unregistered project and one that is not a readable repository
// are `unavailable`; a healthy one is `live`.
#[tokio::test]
async fn ts32_unreachable_projects_are_unavailable() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Reach").await;
    let healthy = repo(&d, "healthy");
    created(&d, &id, &healthy, "factory/h");
    load(&d, &healthy);
    let unreadable = d.base.join("repos").join("unreadable");
    std::fs::create_dir_all(&unreadable).unwrap();
    record_conversion(
        &d,
        &id,
        &unreadable,
        "factory/u",
        Some(&unreadable),
        "created",
        None,
    );
    load(&d, &unreadable);
    record_conversion(
        &d,
        &id,
        Path::new("/code/never-registered"),
        "factory/n",
        None,
        "created",
        None,
    );
    let ws = workspace(&d, &id).await;
    assert_eq!(entry(&ws, "healthy", "factory/h")["state"], "live");
    assert_eq!(
        entry(&ws, "unreadable", "factory/u")["state"],
        "unavailable"
    );
    assert_eq!(
        entry(&ws, "never-registered", "factory/n")["state"],
        "unavailable"
    );
}

// TS-65: after a restart a project nobody has viewed reads `unavailable`
// at once, then `live` once the background reconcile lands.
#[tokio::test]
async fn ts65_an_unviewed_project_warms_up_without_blocking() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Restarted").await;
    let alpha = repo(&d, "alpha");
    created(&d, &id, &alpha, "factory/a");
    d.state.manager.add_ephemeral(alpha.to_str().unwrap());
    let t = Instant::now();
    let first = workspace(&d, &id).await;
    assert!(t.elapsed() < Duration::from_secs(2));
    assert_eq!(entry(&first, "alpha", "factory/a")["state"], "unavailable");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let ws = workspace(&d, &id).await;
        if entry(&ws, "alpha", "factory/a")["state"] == "live" {
            break;
        }
        assert!(Instant::now() < deadline, "never became live: {ws}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

// --- Closure check (UC-04) ---------------------------------------------------

// TS-33: one fixture per warning code; a clean solution has none, and the
// check changes nothing.
#[tokio::test]
async fn ts33_closure_check_reports_each_code() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Warnings").await;
    let alpha = repo(&d, "alpha");
    let dirty = created(&d, &id, &alpha, "factory/dirty");
    std::fs::write(dirty.join("scratch.txt"), "x").unwrap();
    let ahead = created(&d, &id, &alpha, "factory/ahead");
    let remote = d.base.join("repos").join("remote.git");
    git(
        &d.base.join("repos"),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    git(
        &ahead,
        &[
            "push",
            "-q",
            "-u",
            remote.to_str().unwrap(),
            "factory/ahead",
        ],
    );
    std::fs::write(ahead.join("more.txt"), "y").unwrap();
    git(&ahead, &["add", "."]);
    git(&ahead, &["commit", "-qm", "more"]);
    let pr = created(&d, &id, &alpha, "factory/pr");
    let git_dir = alpha.join(".git/worktrees").join(pr.file_name().unwrap());
    std::fs::create_dir_all(git_dir.join(".ai/sebenza")).unwrap();
    std::fs::write(
        git_dir.join(".ai/sebenza/prs.json"),
        r#"[{"repo":"o/r","number":7,"state":"open","url":"u","updatedAt":"t","ciStatus":"none","ciChecks":[],"comments":[]}]"#,
    )
    .unwrap();
    let agent = created(&d, &id, &alpha, "factory/agent");
    handover(&d, &id, Path::new("/code/portal"), "factory/portal");
    record_conversion(
        &d,
        &id,
        Path::new("/code/gone"),
        "factory/gone",
        None,
        "created",
        None,
    );
    open_request(&d, &id, 1);
    load(&d, &alpha);
    {
        let app = d
            .state
            .manager
            .get_by_path(alpha.to_str().unwrap())
            .unwrap();
        let mut rt = app.runtime.lock().unwrap();
        let w = rt
            .list_worktrees()
            .into_iter()
            .find(|w| Path::new(&w.path) == agent)
            .unwrap();
        rt.apply_event(&common::domain::events::RuntimeEvent::AgentStatusChanged {
            worktree_id: w.worktree_id,
            branch: "factory/agent".into(),
            lifecycle: "running".into(),
        })
        .unwrap();
    }
    d.state
        .solution
        .jobs()
        .begin(&id, "design", "analyst")
        .unwrap();
    let events = kinds(&d, &id).len();
    let (code, v) = d
        .send(d.spa(
            "GET",
            &format!("/api/inbox/{id}/solution/closure-check"),
            &op,
        ))
        .await;
    assert_eq!(code, 200, "{v}");
    let at = |code: &str| -> Vec<Option<String>> {
        v["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| w["code"] == code)
            .map(|w| w["branch"].as_str().map(str::to_string))
            .collect()
    };
    let b = |s: &str| vec![Some(s.to_string())];
    assert_eq!(at("busy"), vec![None]);
    assert_eq!(at("dirty"), b("factory/dirty"), "{v}");
    // A branch never pushed counts too; `ahead` is the one with an upstream.
    assert!(
        at("unpushed").contains(&Some("factory/ahead".into())),
        "{v}"
    );
    assert_eq!(at("open_pr"), b("factory/pr"), "{v}");
    assert_eq!(at("agent_running"), b("factory/agent"), "{v}");
    assert_eq!(at("pending_handover"), b("factory/portal"));
    assert_eq!(at("unknown"), b("factory/gone"));
    assert_eq!(at("open_request"), vec![None]);
    assert_eq!(kinds(&d, &id).len(), events, "the check writes nothing");
    d.state.solution.jobs().end(&id, None);

    let clean = accepted(&d, "Clean").await;
    let (_, v) = d
        .send(d.spa(
            "GET",
            &format!("/api/inbox/{clean}/solution/closure-check"),
            &op,
        ))
        .await;
    assert_eq!(v["warnings"], json!([]));
}

// TS-34: a never-viewed dirty project is checked; a hung one reads
// `unknown` within the bound instead of holding the dialog.
#[tokio::test]
async fn ts34_closure_check_bounds_slow_projects() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Slow").await;
    let fresh = repo(&d, "fresh");
    let dirty = created(&d, &id, &fresh, "factory/dirty");
    std::fs::write(dirty.join("scratch.txt"), "x").unwrap();
    d.state.manager.add_ephemeral(fresh.to_str().unwrap());
    let hung = repo(&d, "hung");
    created(&d, &id, &hung, "factory/hung");
    // `git status` asks the fsmonitor hook, which never answers in time.
    let hook = d.base.join("hang.sh");
    std::fs::write(&hook, "#!/bin/sh\nsleep 30\n").unwrap();
    std::process::Command::new("chmod")
        .arg("+x")
        .arg(&hook)
        .status()
        .unwrap();
    git(&hung, &["config", "core.fsmonitor", hook.to_str().unwrap()]);
    d.state.manager.add_ephemeral(hung.to_str().unwrap());
    let t = Instant::now();
    let (code, v) = d
        .send(d.spa(
            "GET",
            &format!("/api/inbox/{id}/solution/closure-check"),
            &op,
        ))
        .await;
    assert!(t.elapsed() < Duration::from_secs(6), "{:?}", t.elapsed());
    assert_eq!(code, 200, "{v}");
    let codes: Vec<(String, String)> = v["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            (
                w["code"].as_str().unwrap().to_string(),
                w["branch"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    assert!(
        codes.contains(&("dirty".into(), "factory/dirty".into())),
        "{v}"
    );
    assert!(
        codes.contains(&("unknown".into(), "factory/hung".into())),
        "{v}"
    );
}

// --- Close and reopen (UC-04, UC-06) ----------------------------------------

// TS-36 + TS-37 + TS-55: closing records one event and touches no worktree;
// a repeat keeps the first note; the record stays readable after its
// worktrees and projects are gone.
#[tokio::test]
async fn ts36_ts37_ts55_close_records_once_and_stays_readable() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Readable").await;
    let alpha = repo(&d, "alpha");
    d.store
        .write_solution_doc(&id, "requirements.md", "# Requirements\n- FR-01", None)
        .unwrap();
    d.store
        .write_solution_doc(&id, "handover/alpha.md", "# Alpha\nBuild it.", None)
        .unwrap();
    let wt = created(&d, &id, &alpha, "factory/alpha");
    std::fs::write(wt.join("work.txt"), "in progress").unwrap();
    load(&d, &alpha);
    let worktrees = |r: &Path| {
        String::from_utf8(
            std::process::Command::new("git")
                .args(["worktree", "list", "--porcelain"])
                .current_dir(r)
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
    };
    let before = (
        worktrees(&alpha),
        std::fs::read(wt.join("work.txt")).unwrap(),
    );

    let (code, v) = close(&d, &id, &op, json!({"note": "Shipped v1"})).await;
    assert_eq!((code, v["recorded"].as_bool()), (200, Some(true)), "{v}");
    let (code, v) = close(&d, &id, &op, json!({"note": "Another note"})).await;
    assert_eq!((code, v["recorded"].as_bool()), (200, Some(false)), "{v}");
    assert_eq!(closures(&d, &id), 1);
    let state = get(&d, &format!("/api/inbox/{id}/solution")).await;
    assert_eq!(state["state"]["closure"]["note"], "Shipped v1", "{state}");
    assert_eq!(
        (
            worktrees(&alpha),
            std::fs::read(wt.join("work.txt")).unwrap()
        ),
        before
    );

    // TS-55: the worktree and the project go; the record does not.
    git(
        &alpha,
        &["worktree", "remove", "--force", wt.to_str().unwrap()],
    );
    let prefix = d
        .state
        .manager
        .get_by_path(alpha.to_str().unwrap())
        .unwrap()
        .prefix
        .clone();
    assert!(d.state.manager.remove(&prefix));
    let doc = get(
        &d,
        &format!("/api/inbox/{id}/solution/docs/requirements.md"),
    )
    .await;
    assert!(doc["content"].as_str().unwrap().contains("FR-01"));
    let doc = get(
        &d,
        &format!("/api/inbox/{id}/solution/docs/handover/alpha.md"),
    )
    .await;
    assert!(doc["content"].as_str().unwrap().contains("Build it."));
    let ws = workspace(&d, &id).await;
    let e = entry(&ws, "alpha", "factory/alpha");
    assert_eq!(e["state"], "unavailable");
    assert_eq!(ws["closure"]["note"], "Shipped v1");
}

// TS-38: unapproved, dropped and unknown items cannot be closed, and nothing
// is appended.
#[tokio::test]
async fn ts38_only_accepted_solutions_close() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let draft = solution(&d, "Unapproved").await;
    let dropped = accepted(&d, "Dropped").await;
    d.store
        .merge_frontmatter(
            &dropped,
            FrontmatterAuthor::Editor,
            FrontmatterPatch {
                status: Some(DraftStatus::Dropped),
                ..Default::default()
            },
        )
        .unwrap();
    for id in [&draft, &dropped] {
        let n = kinds(&d, id).len();
        let (code, v) = close(&d, id, &op, json!({})).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (409, Some("not_accepted")),
            "{v}"
        );
        assert_eq!(kinds(&d, id).len(), n);
    }
    let (code, _) = close(&d, "01ARZ3NDEKTSV4RRFFQ69G5FAV", &op, json!({})).await;
    assert_eq!(code, 404);
}

// TS-40: without the operator, closure-check, close and reopen are refused,
// even for unknown ids, and nothing is written.
#[tokio::test]
async fn ts40_only_the_operator_closes() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Gated").await;
    let before = files(&d);
    for target in [id.as_str(), "01ARZ3NDEKTSV4RRFFQ69G5FAV"] {
        for (method, path) in [
            ("GET", "solution/closure-check"),
            ("POST", "solution/close"),
            ("POST", "solution/reopen"),
        ] {
            let path = format!("/api/inbox/{target}/{path}");
            let mut none = d.spa(method, &path, "");
            none.bearer = None;
            assert_eq!(d.send(none).await.0, 401, "{path}");
            let (code, v) = d.send(d.spa(method, &path, TOKEN)).await;
            assert_eq!(
                (code, v["code"].as_str()),
                (403, Some("operator_required")),
                "{path}"
            );
        }
    }
    assert_eq!(files(&d), before);
    assert!(
        !d.audit
            .all()
            .iter()
            .any(|r| r.action == "solution.closed" && r.refusal.is_none())
    );
}

// TS-42: every kind of running solution job makes close `busy`; once it ends,
// or fails, close succeeds.
#[tokio::test]
async fn ts42_a_running_job_makes_close_busy() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Busy").await;
    let jobs = d.state.solution.jobs();
    for (action, step) in [
        ("design", "analyst"),
        ("next_round", "reviewer"),
        ("coordinator", "coordinator"),
        ("draft_handovers", "architect"),
    ] {
        jobs.begin(&id, action, step).unwrap();
        let (code, v) = close(&d, &id, &op, json!({})).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (409, Some("busy")),
            "{action}: {v}"
        );
        assert_eq!(closures(&d, &id), 0);
        jobs.end(&id, None);
    }
    jobs.begin(&id, "design", "analyst").unwrap();
    jobs.end(
        &id,
        Some(crate::services::solution_jobs::JobFailure {
            code: "timeout".into(),
            step: Some("analyst".into()),
            summary: "timed out".into(),
            hint: None,
            detail: None,
        }),
    );
    assert_eq!(close(&d, &id, &op, json!({})).await.0, 200);
}

// TS-44: a note that looks like a credential needs a second, explicit
// confirmation, and only then is recorded.
#[tokio::test]
async fn ts44_a_sensitive_note_needs_confirmation() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Scan").await;
    let note = "deploy key ghp_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8";
    let (code, v) = close(&d, &id, &op, json!({"note": note})).await;
    assert_eq!(
        (code, v["code"].as_str()),
        (422, Some("scan_warning")),
        "{v}"
    );
    assert_eq!(closures(&d, &id), 0);
    let (code, v) = close(&d, &id, &op, json!({"note": note, "confirmWarnings": true})).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(closures(&d, &id), 1);
}

// TS-47 (routes): the exempt routes still work on a closed solution:
// close again, redaction of its closure note, reopen, and operator delete.
// A conversion back-link and a job's end still land in the record.
#[tokio::test]
async fn ts47_exempt_writes_reach_a_closed_solution() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Exempt").await;
    close(&d, &id, &op, json!({"note": "first"})).await;
    let closed_event = d
        .store
        .read_events(&id)
        .unwrap()
        .into_iter()
        .find(|e| matches!(e.kind, InboxEventKind::SolutionClosed { .. }))
        .unwrap()
        .event_id;
    assert_eq!(close(&d, &id, &op, json!({})).await.0, 200);
    let alpha = Path::new("/code/alpha");
    record_conversion(&d, &id, alpha, "factory/alpha", None, "created", None);
    append(
        &d,
        &id,
        InboxEventKind::SolutionJobFinished {
            job_id: "j1".into(),
            status: "interrupted".into(),
            step: Some("convert".into()),
            failure_code: None,
        },
    );
    let (code, v) = post(
        &d,
        &format!("/api/inbox/{id}/notes/diagram/validate"),
        TOKEN,
        json!({"xml": "<bpmn/>"}),
    )
    .await;
    assert_ne!(code, 409, "{v}");
    let (code, v) = post(
        &d,
        &format!("/api/inbox/{id}/comments/{closed_event}/redact"),
        &op,
        json!({}),
    )
    .await;
    assert_eq!(code, 200, "{v}");
    assert!(workspace(&d, &id).await["closure"]["note"] != "first");
    let (code, _) = post(
        &d,
        &format!("/api/inbox/{id}/solution/reopen"),
        &op,
        json!({}),
    )
    .await;
    assert_eq!(code, 200);
    close(&d, &id, &op, json!({})).await;
    let (code, v) = d
        .send(d.spa("DELETE", &format!("/api/inbox/{id}"), &op))
        .await;
    assert_eq!(code, 200, "{v}");
    assert!(!d.base.join("inbox").join(format!("{id}.md")).exists());
}

// TS-02: the control token, which the solution's agents also hold, cannot
// delete a closed solution; nothing on disk changes.
#[tokio::test]
async fn ts02_the_control_token_cannot_delete_a_closed_solution() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Keep me").await;
    close(&d, &id, &op, json!({})).await;
    let before = files(&d);
    let (code, v) = d
        .send(d.spa("DELETE", &format!("/api/inbox/{id}"), TOKEN))
        .await;
    assert_eq!(
        (code, v["code"].as_str()),
        (403, Some("operator_required")),
        "{v}"
    );
    assert_eq!(files(&d), before);
}

// TS-50: on a closed solution only the operator redacts, the current or an
// earlier cycle's closure note alike.
#[tokio::test]
async fn ts50_redaction_on_a_closed_solution_needs_the_operator() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Redact").await;
    let (code, comment) = post(
        &d,
        &format!("/api/inbox/{id}/comments"),
        TOKEN,
        json!({"body": "an early comment"}),
    )
    .await;
    assert_eq!(code, 200, "{comment}");
    let comment = comment["comment"]["eventId"].as_str().unwrap().to_string();
    // While open, the operator token redacts as well as the control token.
    let (_, open_one) = post(
        &d,
        &format!("/api/inbox/{id}/comments"),
        TOKEN,
        json!({"body": "redact me while open"}),
    )
    .await;
    let open_one = open_one["comment"]["eventId"].as_str().unwrap().to_string();
    let (code, v) = post(
        &d,
        &format!("/api/inbox/{id}/comments/{open_one}/redact"),
        &op,
        json!({}),
    )
    .await;
    assert_eq!(code, 200, "{v}");
    close(&d, &id, &op, json!({"note": "cycle one"})).await;
    post(
        &d,
        &format!("/api/inbox/{id}/solution/reopen"),
        &op,
        json!({}),
    )
    .await;
    close(&d, &id, &op, json!({"note": "cycle two"})).await;
    let notes: Vec<String> = d
        .store
        .read_events(&id)
        .unwrap()
        .into_iter()
        .filter(|e| matches!(e.kind, InboxEventKind::SolutionClosed { .. }))
        .map(|e| e.event_id)
        .collect();
    for target in [&comment, &notes[0], &notes[1]] {
        let path = format!("/api/inbox/{id}/comments/{target}/redact");
        let (code, v) = post(&d, &path, TOKEN, json!({})).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (403, Some("operator_required")),
            "{v}"
        );
        let (code, v) = post(&d, &path, &op, json!({})).await;
        assert_eq!(code, 200, "{v}");
    }
    let state = get(&d, &format!("/api/inbox/{id}/solution")).await;
    assert_ne!(state["state"]["closure"]["note"], "cycle two", "{state}");
}

// TS-48 + TS-58: an agent request to a closed solution is refused and never
// pasted; after reopen it is not replayed, and the phase is back as it was.
#[tokio::test]
async fn ts48_ts58_requests_to_a_closed_solution_are_refused_not_queued() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Quiet").await;
    append(
        &d,
        &id,
        InboxEventKind::SolutionPhaseChanged {
            phase: SolutionPhase::Handover,
        },
    );
    record_conversion(
        &d,
        &id,
        Path::new("/code/acme"),
        "factory/acme",
        Some(Path::new("/code/acme-wt")),
        "created",
        None,
    );
    close(&d, &id, &op, json!({})).await;
    let n = kinds(&d, &id).len();
    let r = d
        .state
        .inbox
        .ingest(&common::services::inbox_service::WorktreeIngress {
            draft_id: id.clone(),
            worktree_path: "/code/acme-wt".into(),
            task: None,
            branch: "factory/acme".into(),
            kind: common::services::inbox_service::IngressKind::Request {
                title: Some("Help?".into()),
                body: "Which IdP?".into(),
            },
        });
    assert!(
        matches!(
            r,
            Err(common::services::inbox_service::InboxServiceError::Store(
                common::adapters::inbox_store::InboxStoreError::SolutionClosed(_)
            ))
        ),
        "{r:?}"
    );
    assert_eq!(kinds(&d, &id).len(), n);
    let (code, v) = post(
        &d,
        &format!("/api/inbox/{id}/solution/reopen"),
        &op,
        json!({}),
    )
    .await;
    assert_eq!((code, &v["phase"]), (200, &json!("handover")), "{v}");
    assert_eq!(
        count(&d, &id, |k| matches!(
            k,
            InboxEventKind::RequestOpened { .. }
        )),
        0,
        "not replayed"
    );
}

// TS-51: close and reopen are audited with the credential class and no note
// text; a freeze refusal is not an audit record.
#[tokio::test]
async fn ts51_close_and_reopen_are_audited_without_the_note() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let id = accepted(&d, "Audited").await;
    close(&d, &id, &op, json!({"note": "PRIVATE-NOTE"})).await;
    let before = d.audit.all().len();
    let (code, _) = post(
        &d,
        &format!("/api/inbox/{id}/comments"),
        &op,
        json!({"body": "x"}),
    )
    .await;
    assert_eq!(code, 409);
    assert_eq!(d.audit.all().len(), before, "refusals reach tracing only");
    post(
        &d,
        &format!("/api/inbox/{id}/solution/reopen"),
        &op,
        json!({}),
    )
    .await;
    for action in ["solution.closed", "solution.reopened"] {
        let records = d.audit.with(action);
        let ok: Vec<_> = records.iter().filter(|r| r.refusal.is_none()).collect();
        assert_eq!(ok.len(), 1, "{action}");
        assert_eq!(
            ok[0].caller.as_deref(),
            Some("operator_session"),
            "{action}"
        );
    }
    let all = format!("{:?}", d.audit.all());
    assert!(!all.contains("PRIVATE-NOTE"));
}

// TS-69: a conversion left running by a previous daemon is interrupted with
// the partial-worktree hint, and the phase is untouched.
#[tokio::test]
async fn ts69_an_interrupted_conversion_keeps_the_phase() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Restart").await;
    append(
        &d,
        &id,
        InboxEventKind::SolutionPhaseChanged {
            phase: SolutionPhase::Handover,
        },
    );
    d.state
        .solution
        .jobs()
        .begin_with(&id, "convert", "convert", None)
        .unwrap();
    assert!(d.state.solution.recover_interrupted() >= 1);
    // `list` reads the records a fresh daemon would.
    let job = d.state.solution.jobs().list(&id).remove(0);
    assert!(!job.running());
    let f = job.failure.unwrap();
    assert!(f.hint.unwrap().contains("partly created"));
    assert_eq!(
        get(&d, &format!("/api/inbox/{id}/solution")).await["state"]["phase"],
        "handover"
    );
}

// TS-68: an accepted solution is closed, never dropped: the PATCH the UI and
// `inbox drop` send is refused and nothing changes.
#[tokio::test]
async fn ts68_an_accepted_solution_cannot_be_dropped() {
    let d = Daemon::start().await;
    let id = accepted(&d, "Undroppable").await;
    let before = files(&d);
    let mut c = d.spa("PATCH", &format!("/api/inbox/{id}"), TOKEN);
    c.body = Some(json!({"status": "Dropped"}));
    let (code, v) = d.send(c).await;
    assert_eq!((code, v["code"].as_str()), (409, Some("use_close")), "{v}");
    assert_eq!(files(&d), before);
}
