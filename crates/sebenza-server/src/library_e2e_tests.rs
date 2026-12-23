//! Loopback tests for the component library routes (track
//! `uml_diagram_library_20261222`): TS-26, TS-40, TS-42, TS-46 to TS-52.
//! The store's own rules are tested in `common`'s `diagram_library_tests`.

use crate::operator_e2e_tests::{Daemon, TOKEN};
use crate::server::route_table::{self, Freeze};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ROOT: &str = "/api/diagram-library";
const UNKNOWN: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

fn at(id: &str) -> String {
    format!("{ROOT}/{id}")
}

fn delete_path(id: &str, revision: &str) -> String {
    format!("{ROOT}/{id}?expectedRevision={revision}")
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("no {key}: {v}"))
}

/// Status and refusal code, for comparing with one literal.
fn refusal(reply: &(u16, Value)) -> (u16, &str) {
    (reply.0, reply.1["code"].as_str().unwrap_or(""))
}

async fn call(d: &Daemon, method: &str, path: &str, bearer: &str, body: Value) -> (u16, Value) {
    let mut c = d.spa(method, path, bearer);
    c.body = (!body.is_null()).then_some(body);
    d.send(c).await
}

async fn list(d: &Daemon) -> Value {
    let (code, v) = d.send(d.spa("GET", ROOT, "")).await;
    assert_eq!(code, 200, "{v}");
    v
}

async fn create(d: &Daemon, op: &str, body: Value) -> Value {
    let (code, v) = call(d, "POST", ROOT, op, body).await;
    assert_eq!(code, 201, "{v}");
    v
}

fn lane(name: &str) -> Value {
    json!({
        "umlType": "swimlane", "name": name, "stereotype": "voice",
        "description": "The demo PBX", "tags": ["pbx"],
        "properties": {"host": "pbx.example.invalid"},
    })
}

/// `body` with more or replaced members.
fn with(mut body: Value, extra: Value) -> Value {
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

/// Every file of the library folder but the lock, with its bytes.
fn files(d: &Daemon) -> Vec<(String, Vec<u8>)> {
    let Ok(entries) = std::fs::read_dir(d.base.join("diagram-library")) else {
        return Vec::new();
    };
    let mut out: Vec<_> = entries
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
        .filter(|(name, _)| name != ".lock")
        .map(|(name, path)| (name, std::fs::read(path).unwrap()))
        .collect();
    out.sort();
    out
}

#[tokio::test]
async fn ts52_the_five_routes_are_classified_open() {
    let mut found: Vec<_> = route_table::specs()
        .into_iter()
        .filter(|s| s.path.starts_with(ROOT))
        .map(|s| (s.path, s.method.to_string(), s.freeze))
        .collect();
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let one = "/api/diagram-library/{id}";
    let expected = [
        (ROOT, "GET"),
        (ROOT, "POST"),
        (one, "DELETE"),
        (one, "GET"),
        (one, "PUT"),
    ]
    .map(|(path, method)| (path, method.to_string(), Freeze::Open));
    assert_eq!(found, expected);
}

#[tokio::test]
async fn ts52_the_wire_form_matches_the_contract() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    assert_eq!(list(&d).await, json!({"entries": [], "unreadable": []}));
    let saved = create(&d, &op, lane("Sangoma")).await;
    let mut keys: Vec<_> = saved.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    let expected = [
        "createdAt",
        "description",
        "id",
        "name",
        "properties",
        "revision",
        "stereotype",
        "tags",
        "umlType",
        "updatedAt",
        "valuesRevision",
    ];
    assert_eq!(keys, expected, "duplicateName is absent unless true");
    assert_eq!(with(saved.clone(), lane("Sangoma")), saved, "as sent");
    let id = text(&saved, "id");
    assert_eq!(
        d.send(d.spa("GET", &at(id), "")).await,
        (200, saved.clone())
    );
    assert_eq!(list(&d).await["entries"], json!([saved]));

    let minimal = create(&d, &op, json!({"umlType": "database", "name": "Claims"})).await;
    assert_eq!(
        (
            &minimal["stereotype"],
            &minimal["tags"],
            &minimal["properties"]
        ),
        (&json!(""), &json!([]), &json!({}))
    );
    let body = with(
        lane("Asterisk"),
        json!({"expectedRevision": saved["revision"]}),
    );
    let (code, changed) = call(&d, "PUT", &at(id), &op, body).await;
    assert_eq!((code, text(&changed, "name")), (200, "Asterisk"));
    let path = delete_path(id, text(&changed, "revision"));
    let gone = call(&d, "DELETE", &path, &op, Value::Null).await;
    assert_eq!(gone, (204, json!("")));
    let missing = d.send(d.spa("GET", &at(id), "")).await;
    assert_eq!(refusal(&missing), (404, "component_not_found"));
}

#[tokio::test]
async fn ts26_a_taken_name_is_409_with_the_component_that_has_it() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let first = create(&d, &op, lane("Sangoma")).await;
    let taken = call(&d, "POST", ROOT, &op, lane(" sangoma ")).await;
    assert_eq!(refusal(&taken), (409, "name_taken"));
    assert_eq!(taken.1["existing"], first);
    create(&d, &op, json!({"umlType": "node", "name": " sangoma "})).await;
    let other = create(&d, &op, lane("Asterisk")).await;
    let body = with(
        lane("SANGOMA"),
        json!({"expectedRevision": other["revision"]}),
    );
    let rename = call(&d, "PUT", &at(text(&other, "id")), &op, body).await;
    assert_eq!(refusal(&rename), (409, "name_taken"));
    assert_eq!(files(&d).len(), 3);
}

#[tokio::test]
async fn ts40_a_stale_write_is_409_with_the_current_component() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let saved = create(&d, &op, lane("Sangoma")).await;
    let id = text(&saved, "id");
    let edit = with(
        lane("Sangoma 2"),
        json!({"expectedRevision": saved["revision"]}),
    );
    let (code, current) = call(&d, "PUT", &at(id), &op, edit.clone()).await;
    assert_eq!(code, 200, "{current}");
    let before = files(&d);
    let stale_delete = delete_path(id, text(&saved, "revision"));
    for (method, path, body) in [("PUT", at(id), edit), ("DELETE", stale_delete, Value::Null)] {
        let reply = call(&d, method, &path, &op, body).await;
        assert_eq!(refusal(&reply), (409, "stale_revision"), "{method}");
        assert_eq!(reply.1["current"], current, "{method}");
    }
    assert_eq!(files(&d), before);
}

#[tokio::test]
async fn ts42_unreadable_and_duplicate_files_are_listed() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let saved = create(&d, &op, lane("Sangoma")).await;
    let dir = d.base.join("diagram-library");
    std::fs::write(dir.join(format!("{UNKNOWN}.json")), "{oops").unwrap();
    let copy_id = "01BX5ZZKBKACTAV9WEVGEMMVRZ";
    let own = std::fs::read_to_string(dir.join(format!("{}.json", text(&saved, "id")))).unwrap();
    let copy = own.replace(text(&saved, "id"), copy_id);
    std::fs::write(dir.join(format!("{copy_id}.json")), copy).unwrap();

    let before = files(&d);
    let listed = list(&d).await;
    assert_eq!(
        listed["unreadable"],
        json!([{"id": UNKNOWN, "reason": "is not valid JSON"}])
    );
    let entries = listed["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e["duplicateName"] == true));
    let unreadable = d.send(d.spa("GET", &at(UNKNOWN), "")).await;
    assert_eq!(refusal(&unreadable), (404, "component_not_found"));
    assert_eq!(files(&d), before);
}

#[tokio::test]
async fn ts46_only_an_operator_token_can_write() {
    let d = Daemon::start().await;
    // First: a live session token would be handed out again.
    let (expired, _) = d
        .state
        .operator
        .issue_session_at(SystemTime::now() - Duration::from_secs(9 * 3600));
    let op = d.operator_token().await;
    let saved = create(&d, &op, lane("Sangoma")).await;
    let before = files(&d);
    for id in [text(&saved, "id"), UNKNOWN] {
        let revision = text(&saved, "revision");
        let edit = with(lane("X"), json!({"expectedRevision": revision}));
        let writes = [
            ("POST", ROOT.to_string(), lane("X")),
            ("PUT", at(id), edit),
            ("DELETE", delete_path(id, revision), Value::Null),
            // Not even a malformed request is looked at first.
            ("POST", ROOT.to_string(), json!({"nonsense": 1})),
            ("DELETE", at("not-an-id"), Value::Null),
        ];
        for (method, path, body) in writes {
            let control = call(&d, method, &path, TOKEN, body.clone()).await;
            assert_eq!(refusal(&control), (403, "operator_required"), "{method}");
            for bearer in [expired.as_str(), "wrong", ""] {
                let reply = call(&d, method, &path, bearer, body.clone()).await;
                assert_eq!(reply.0, 401, "{method} {path}: {}", reply.1);
            }
        }
    }
    assert_eq!(files(&d), before);
    let refused = d.audit.with("diagram_library.update");
    assert_eq!(refused.len(), 8);
    assert_eq!(refused[0].caller.as_deref(), Some("control"));
    assert_eq!(refused[0].refusal, Some("operator_required"));
}

#[tokio::test]
async fn ts47_ids_that_are_not_ulids_are_400() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let sentinel = d.base.join("sentinel.json");
    std::fs::write(&sentinel, "keep").unwrap();
    for id in ["..%2Fsentinel", "%2E%2E%2Fsentinel", "short", ".lock"] {
        let edit = with(lane("X"), json!({"expectedRevision": "x"}));
        for (method, path, body) in [
            ("GET", at(id), Value::Null),
            ("PUT", at(id), edit),
            ("DELETE", delete_path(id, "x"), Value::Null),
        ] {
            let reply = call(&d, method, &path, &op, body).await;
            assert_eq!(refusal(&reply), (400, "bad_request"), "{method} {id}");
        }
    }
    assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep");
    assert!(files(&d).is_empty());
}

#[tokio::test]
async fn ts48_requests_over_a_limit_write_nothing() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let saved = create(&d, &op, lane("Sangoma")).await;
    let id = text(&saved, "id");
    let before = files(&d);
    let twenty_one: Value = (0..21).map(|i| (i.to_string(), json!("v"))).collect();
    for extra in [
        json!({"name": "x".repeat(121)}),
        json!({"stereotype": "x".repeat(41)}),
        json!({"description": "x".repeat(1_001)}),
        json!({"tags": vec!["x".repeat(41)]}),
        json!({"properties": twenty_one}),
        json!({"umlType": "decision"}),
        json!({"name": 7}),
        json!({"colour": "red"}),
    ] {
        let reply = call(&d, "POST", ROOT, &op, with(lane("X"), extra)).await;
        assert_eq!(refusal(&reply), (422, "invalid_component"), "{}", reply.1);
    }
    let retyped = json!({"umlType": "node", "expectedRevision": saved["revision"]});
    let reply = call(&d, "PUT", &at(id), &op, with(lane("X"), retyped)).await;
    assert_eq!(refusal(&reply), (422, "invalid_component"));
    assert_eq!(reply.1["field"], "umlType");
    let big = with(lane("X"), json!({"description": "x".repeat(64 * 1024)}));
    for (method, path) in [("POST", ROOT.to_string()), ("PUT", at(id))] {
        let reply = call(&d, method, &path, &op, big.clone()).await;
        assert_eq!(refusal(&reply), (413, "too_large"), "{method}");
    }
    let no_revision = call(&d, "DELETE", &at(id), &op, Value::Null).await;
    assert_eq!(refusal(&no_revision), (400, "bad_request"));
    assert_eq!(call(&d, "POST", ROOT, &op, Value::Null).await.0, 400);
    assert_eq!(files(&d), before);
}

#[tokio::test]
async fn ts48_a_full_library_is_409() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    create(&d, &op, lane("Sangoma")).await;
    let dir = d.base.join("diagram-library");
    for _ in 1..2_000 {
        let id = common::util::id::random_ulid();
        std::fs::write(dir.join(format!("{id}.json")), "{}").unwrap();
    }
    let reply = call(&d, "POST", ROOT, &op, lane("One more")).await;
    assert_eq!(refusal(&reply), (409, "library_full"));
    assert_eq!(files(&d).len(), 2_000);
}

#[tokio::test]
async fn ts49_sensitive_text_is_422_until_confirmed() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let secret = "sk-TEST-0000000000000000000000";
    for (location, extra) in [
        ("name line 1", json!({"name": secret})),
        ("stereotype line 1", json!({"stereotype": secret})),
        (
            "description line 2",
            json!({"description": format!("a\n{secret}")}),
        ),
        ("tags line 1", json!({"tags": [secret]})),
        ("properties line 1", json!({"properties": {"key": secret}})),
        (
            "properties line 1",
            json!({"properties": {"mrn": "1234567"}}),
        ),
    ] {
        let before = files(&d);
        let body = with(lane("Sangoma"), extra);
        let reply = call(&d, "POST", ROOT, &op, body.clone()).await;
        assert_eq!(refusal(&reply), (422, "sensitive_content"), "{location}");
        let v = &reply.1;
        assert_eq!(v["location"], location, "{v}");
        let finding = &v["findings"][0];
        assert_eq!(finding["location"], location);
        assert!(finding["category"].is_string() && finding["kind"].is_string());
        let shown = v.to_string();
        assert!(!shown.contains(secret) && !shown.contains("1234567"), "{v}");
        assert_eq!(files(&d), before);
        let confirmed = with(body, json!({"confirmSensitive": true}));
        let saved = create(&d, &op, confirmed).await;
        let path = delete_path(text(&saved, "id"), text(&saved, "revision"));
        assert_eq!(call(&d, "DELETE", &path, &op, Value::Null).await.0, 204);
    }
}

/// Send `head` as a bodyless request and return the raw response.
async fn raw_get(d: &Daemon, path: &str, host: &str, origin: Option<&str>) -> String {
    let origin = origin
        .map(|o| format!("Origin: {o}\r\n"))
        .unwrap_or_default();
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{origin}Connection: close\r\n\r\n");
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", d.port))
        .await
        .unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).await.unwrap();
    out
}

#[tokio::test]
async fn ts50_reads_refuse_a_foreign_host_or_origin() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let saved = create(&d, &op, lane("Sangoma")).await;
    let own = format!("127.0.0.1:{}", d.port);
    let foreign = format!("rebind.example:{}", d.port);
    let rebound = format!("http://{foreign}");
    for path in [ROOT.to_string(), at(text(&saved, "id"))] {
        for (host, origin, status) in [
            (&own, None, "200"),
            (&own, Some("http://evil.example"), "403"),
            (&foreign, None, "403"),
            (&foreign, Some(rebound.as_str()), "403"),
        ] {
            let response = raw_get(&d, &path, host, origin).await;
            let head = response.split("\r\n\r\n").next().unwrap();
            assert_eq!(head.split(' ').nth(1), Some(status), "{host} {origin:?}");
            assert!(
                !head.to_ascii_lowercase().contains("access-control-"),
                "{head}"
            );
            assert_eq!(response.contains("Sangoma"), status == "200");
        }
    }
}

#[tokio::test]
async fn ts51_writes_and_refusals_are_audited_without_their_text() {
    let logs = crate::inbox_routes::diagram_tests::logs();
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let marker = format!("MARKER{}", std::process::id());
    let mut body = lane(&marker);
    body["stereotype"] = json!(marker);
    body["description"] = json!(marker);
    body["tags"] = json!([marker]);
    body["properties"] = json!({marker.as_str(): marker});
    let saved = create(&d, &op, body.clone()).await;
    let id = text(&saved, "id").to_string();
    assert_eq!(call(&d, "POST", ROOT, &op, body.clone()).await.0, 409);
    let edit = with(
        body.clone(),
        json!({"name": format!("{marker} 2"), "expectedRevision": saved["revision"]}),
    );
    let (_, changed) = call(&d, "PUT", &at(&id), &op, edit.clone()).await;
    assert_eq!(call(&d, "PUT", &at(&id), &op, edit.clone()).await.0, 409);
    assert_eq!(call(&d, "PUT", &at(&marker), &op, edit).await.0, 400);
    call(&d, "DELETE", &at(&marker), TOKEN, Value::Null).await;
    let bad = d
        .base
        .join("diagram-library")
        .join(format!("{marker}.json"));
    std::fs::write(bad, &marker).unwrap();
    list(&d).await;
    let path = delete_path(&id, text(&changed, "revision"));
    assert_eq!(call(&d, "DELETE", &path, &op, Value::Null).await.0, 204);

    let lines: Vec<_> = d
        .audit
        .all()
        .into_iter()
        .filter(|r| r.action.starts_with("diagram_library."))
        .collect();
    let seen: Vec<_> = lines
        .iter()
        .map(|r| {
            let revision = r.hash_after.as_deref().unwrap_or("");
            let action = r.action.strip_prefix("diagram_library.").unwrap();
            (action, r.draft_id.as_str(), revision, r.refusal)
        })
        .collect();
    let (first, second) = (text(&saved, "revision"), text(&changed, "revision"));
    let id = id.as_str();
    let expected = [
        ("create", id, first, None),
        ("create", "", "", Some("name_taken")),
        ("update", id, second, None),
        ("update", id, "", Some("stale_revision")),
        ("update", "", "", Some("bad_request")),
        ("delete", "", "", Some("operator_required")),
        ("delete", id, second, None),
    ];
    assert_eq!(seen, expected);
    for line in &lines {
        let class = line.caller.as_deref();
        let control = line.refusal == Some("operator_required");
        let expected = if control {
            "control"
        } else {
            "operator_session"
        };
        assert_eq!(class, Some(expected), "{line:?}");
        assert!(!format!("{line:?}").contains(&marker), "{line:?}");
    }
    let logged = String::from_utf8_lossy(&logs.lock().unwrap()).to_string();
    assert!(logged.contains("unreadable diagram library file"));
    assert!(!logged.contains(&marker), "component text in the logs");
}

// The line production writes carries the revision too, not only the record.
#[tokio::test]
async fn ts51_the_logged_audit_line_carries_the_revision() {
    use crate::services::inbox_service::{AuditRecord, AuditSink, TracingAuditSink};
    let logs = crate::inbox_routes::diagram_tests::logs();
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let saved = create(&d, &op, lane("Sangoma")).await;
    let record: AuditRecord = d.audit.with("diagram_library.create").remove(0);
    TracingAuditSink.record(&record);
    let logged = String::from_utf8_lossy(&logs.lock().unwrap()).to_string();
    let line = logged
        .lines()
        .find(|l| l.contains("diagram_library.create") && l.contains(text(&saved, "id")))
        .expect("an audit line");
    assert!(line.contains(text(&saved, "revision")), "{line}");
    assert!(line.contains("operator_session"), "{line}");
    assert!(!line.contains("Sangoma"), "{line}");
}
