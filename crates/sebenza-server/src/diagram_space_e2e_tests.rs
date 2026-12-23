//! Loopback tests for the shared diagram routes (track
//! `shared_diagram_space_20261223`). The store's own rules are tested in
//! `common`'s `diagram_space_tests`.

use crate::operator_e2e_tests::{Daemon, TOKEN};
use crate::server::route_table::{self, Freeze};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};

const ROOT: &str = "/api/diagrams";
const VALIDATE: &str = "/api/diagrams/validate";
const UNKNOWN: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
const SECRET: &str = "sk-TEST-0000000000000000000000";
const BPMN: &str = include_str!("../../common/tests/fixtures/bpmn/minimal.bpmn");

fn at(id: &str) -> String {
    format!("{ROOT}/{id}")
}

fn delete_path(id: &str, revision: &str) -> String {
    format!("{ROOT}/{id}?expectedRevision={revision}")
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("no {key}: {v}"))
}

fn refusal(reply: &(u16, Value)) -> (u16, &str) {
    (reply.0, reply.1["code"].as_str().unwrap_or(""))
}

async fn call(d: &Daemon, method: &str, path: &str, bearer: &str, body: Value) -> (u16, Value) {
    let mut c = d.spa(method, path, bearer);
    c.body = (!body.is_null()).then_some(body);
    d.send(c).await
}

async fn get(d: &Daemon, path: &str) -> Value {
    let (code, v) = d.send(d.spa("GET", path, "")).await;
    assert_eq!(code, 200, "{v}");
    v
}

async fn create(d: &Daemon, op: &str, body: Value) -> Value {
    let (code, v) = call(d, "POST", ROOT, op, body).await;
    assert_eq!(code, 201, "{v}");
    v
}

fn uml(title: &str) -> Value {
    json!({
        "type": "uml", "title": title, "description": "How parcels move",
        "tags": ["dispatch"], "body": "flowchart LR\n  a[Parcel] --> b[Van]\n",
    })
}

fn bpmn(title: &str) -> Value {
    with(uml(title), json!({"type": "diagram", "body": BPMN}))
}

/// `body` with more or replaced members.
fn with(mut body: Value, extra: Value) -> Value {
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

/// Every file of the folder but the lock, with its bytes.
fn files(d: &Daemon) -> Vec<(String, Vec<u8>)> {
    let Ok(entries) = std::fs::read_dir(d.base.join("diagrams")) else {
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

fn hand_written(d: &Daemon, id: &str, kind: &str, body: &str) {
    let dir = d.base.join("diagrams");
    std::fs::create_dir_all(&dir).unwrap();
    let file = json!({
        "schemaVersion": 1, "id": id, "type": kind, "title": "By hand", "body": body,
        "createdAt": "2026-12-23T10:00:00Z", "updatedAt": "2026-12-23T10:00:00Z",
    });
    std::fs::write(dir.join(format!("{id}.json")), file.to_string()).unwrap();
}

/// What the dashboard and the CLI do: read the diagram, then add it as a
/// note, with only its type, title and body.
async fn import(d: &Daemon, bearer: &str, diagram: &str, item: &str, extra: Value) -> (u16, Value) {
    let whole = get(d, &at(diagram)).await;
    let notes = get(d, &format!("/api/inbox/{item}/notes")).await;
    let body = json!({
        "type": whole["type"], "title": whole["title"], "body": whole["body"],
        "expectedListHash": notes["listHash"],
    });
    let path = format!("/api/inbox/{item}/notes");
    call(d, "POST", &path, bearer, with(body, extra)).await
}

#[tokio::test]
async fn ts43_the_six_routes_are_classified_open() {
    let mut found: Vec<_> = route_table::specs()
        .into_iter()
        .filter(|s| s.path == ROOT || s.path.starts_with("/api/diagrams/"))
        .map(|s| (s.path, s.method.to_string(), s.freeze))
        .collect();
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let one = "/api/diagrams/{id}";
    let expected = [
        (ROOT, "GET"),
        (ROOT, "POST"),
        (VALIDATE, "POST"),
        (one, "DELETE"),
        (one, "GET"),
        (one, "PUT"),
    ]
    .map(|(path, method)| (path, method.to_string(), Freeze::Open));
    assert_eq!(found.len(), expected.len());
    for route in expected {
        assert!(found.contains(&route), "{route:?}");
    }
}

#[tokio::test]
async fn ts01_ts10_a_diagram_is_created_listed_read_changed_and_deleted() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    assert_eq!(
        get(&d, ROOT).await,
        json!({"entries": [], "unreadable": []})
    );
    for sent in [uml("Dispatch"), bpmn("Returns")] {
        let saved = create(&d, &op, sent.clone()).await;
        assert_eq!(with(saved.clone(), sent.clone()), saved, "as sent");
        let id = text(&saved, "id");
        assert_eq!(get(&d, &at(id)).await, saved);
        let listed = get(&d, ROOT).await;
        let mut summary = saved.clone();
        for key in ["body", "revision"] {
            summary.as_object_mut().unwrap().remove(key).unwrap();
        }
        assert_eq!(listed["entries"], json!([summary]));

        let edit = with(
            sent,
            json!({"description": "Only this changed", "expectedRevision": saved["revision"]}),
        );
        let (code, changed) = call(&d, "PUT", &at(id), &op, edit).await;
        assert_eq!(code, 200, "{changed}");
        assert_eq!(changed["body"], saved["body"]);
        assert_ne!(changed["revision"], saved["revision"]);
        let path = delete_path(id, text(&changed, "revision"));
        assert_eq!(call(&d, "DELETE", &path, &op, Value::Null).await.0, 204);
        let again = call(&d, "DELETE", &path, &op, Value::Null).await;
        assert_eq!(refusal(&again), (404, "diagram_not_found"));
        let gone = d.send(d.spa("GET", &at(id), "")).await;
        assert_eq!(refusal(&gone), (404, "diagram_not_found"));
    }
}

#[tokio::test]
async fn ts11_ts16_a_stale_write_is_409_with_the_current_diagram() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let saved = create(&d, &op, uml("Dispatch")).await;
    let id = text(&saved, "id");
    let edit = with(
        uml("Routes"),
        json!({"expectedRevision": saved["revision"]}),
    );
    let (_, current) = call(&d, "PUT", &at(id), &op, edit.clone()).await;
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
async fn ts04_ts10_requests_that_break_a_rule_write_nothing() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let saved = create(&d, &op, uml("Dispatch")).await;
    let id = text(&saved, "id");
    let before = files(&d);
    for (extra, code) in [
        (json!({"title": "x".repeat(121)}), "invalid_diagram"),
        (json!({"type": "general"}), "invalid_diagram"),
        (json!({"title": 7}), "invalid_diagram"),
        (json!({"colour": "red"}), "invalid_diagram"),
        (
            json!({"type": "diagram", "body": "<nope/>"}),
            "schema_invalid",
        ),
        (json!({"type": "diagram", "body": "<nope"}), "not_xml"),
    ] {
        let reply = call(&d, "POST", ROOT, &op, with(uml("X"), extra)).await;
        assert_eq!(refusal(&reply), (422, code), "{}", reply.1);
    }
    let retyped = with(bpmn("X"), json!({"expectedRevision": saved["revision"]}));
    let reply = call(&d, "PUT", &at(id), &op, retyped).await;
    assert_eq!(refusal(&reply), (422, "invalid_diagram"));
    assert_eq!(reply.1["field"], "type");
    // Over the body's cap, and over the request's.
    for size in [128 * 1024 + 1, 300 * 1024] {
        for kind in ["uml", "diagram"] {
            let big = json!({"type": kind, "body": "x".repeat(size)});
            let reply = call(&d, "POST", ROOT, &op, with(uml("X"), big)).await;
            assert_eq!(refusal(&reply), (413, "too_large"), "{kind} {size}");
        }
    }
    let no_revision = call(&d, "DELETE", &at(id), &op, Value::Null).await;
    assert_eq!(refusal(&no_revision), (400, "bad_request"));
    assert_eq!(files(&d), before);
}

#[tokio::test]
async fn ts06_a_full_space_is_409() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    create(&d, &op, uml("Dispatch")).await;
    for _ in 1..500 {
        let id = common::util::id::random_ulid();
        std::fs::write(d.base.join("diagrams").join(format!("{id}.json")), "{}").unwrap();
    }
    let reply = call(&d, "POST", ROOT, &op, uml("One more")).await;
    assert_eq!(refusal(&reply), (409, "space_full"));
}

#[tokio::test]
async fn ts09_an_unusable_file_is_listed_and_is_404_by_id() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let saved = create(&d, &op, uml("Dispatch")).await;
    let bad = d.base.join("diagrams").join(format!("{UNKNOWN}.json"));
    std::fs::write(&bad, "{oops").unwrap();
    let listed = get(&d, ROOT).await;
    assert_eq!(
        listed["unreadable"],
        json!([{"id": UNKNOWN, "reason": "is not valid JSON"}])
    );
    assert_eq!(listed["entries"].as_array().unwrap().len(), 1);
    let reply = d.send(d.spa("GET", &at(UNKNOWN), "")).await;
    assert_eq!(refusal(&reply), (404, "diagram_not_found"));
    get(&d, &at(text(&saved, "id"))).await;
}

#[tokio::test]
async fn ts03_sensitive_text_is_422_naming_every_field_until_confirmed() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let body = with(
        uml(SECRET),
        json!({"description": SECRET, "tags": [SECRET], "body": format!("flowchart LR\n  a[{SECRET}]")}),
    );
    let reply = call(&d, "POST", ROOT, &op, body.clone()).await;
    assert_eq!(refusal(&reply), (422, "sensitive_content"));
    let places: Vec<_> = reply.1["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| text(f, "location").split(' ').next().unwrap())
        .collect();
    for field in ["body", "title", "description", "tags"] {
        assert!(places.contains(&field), "{field}: {places:?}");
    }
    assert!(!reply.1.to_string().contains(SECRET));
    assert!(files(&d).is_empty());
    create(&d, &op, with(body, json!({"confirmSensitive": true}))).await;
}

#[tokio::test]
async fn ts32_only_the_operator_can_write_but_an_agent_can_import() {
    let d = Daemon::start().await;
    let (expired, _) = d
        .state
        .operator
        .issue_session_at(SystemTime::now() - Duration::from_secs(9 * 3600));
    let op = d.operator_token().await;
    let saved = create(&d, &op, uml("Dispatch")).await;
    let id = text(&saved, "id");
    let revision = text(&saved, "revision");
    let before = files(&d);
    for (method, path, body) in [
        ("POST", ROOT.to_string(), uml("X")),
        (
            "PUT",
            at(id),
            with(uml("X"), json!({"expectedRevision": revision})),
        ),
        ("DELETE", delete_path(id, revision), Value::Null),
        // Neither a malformed request nor an unknown id is looked at first.
        ("POST", ROOT.to_string(), json!({"nonsense": 1})),
        ("DELETE", at("not-an-id"), Value::Null),
    ] {
        let control = call(&d, method, &path, TOKEN, body.clone()).await;
        assert_eq!(refusal(&control), (403, "operator_required"), "{method}");
        for bearer in [expired.as_str(), "wrong", ""] {
            let reply = call(&d, method, &path, bearer, body.clone()).await;
            assert_eq!(reply.0, 401, "{method} {path}: {}", reply.1);
        }
    }
    assert_eq!(files(&d), before);
    let item = d.state.inbox.create("Solution").unwrap().id;
    assert_eq!(import(&d, TOKEN, id, &item, json!({})).await.0, 201);
}

#[tokio::test]
async fn ts33_a_foreign_host_or_origin_is_refused_on_every_route() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let saved = create(&d, &op, uml("Dispatch")).await;
    let id = text(&saved, "id");
    let edit = with(uml("X"), json!({"expectedRevision": "x"}));
    for (method, path, bearer, body) in [
        ("GET", ROOT.to_string(), "", Value::Null),
        ("GET", at(id), "", Value::Null),
        ("POST", ROOT.to_string(), op.as_str(), uml("X")),
        ("PUT", at(id), op.as_str(), edit),
        ("DELETE", delete_path(id, "x"), op.as_str(), Value::Null),
        ("POST", VALIDATE.to_string(), TOKEN, json!({"xml": BPMN})),
    ] {
        let evil = "http://evil.example".to_string();
        let rebound = format!("rebind.example:{}", d.port);
        for (origin, host) in [(evil, None), (format!("http://{rebound}"), Some(rebound))] {
            let mut c = d.spa(method, &path, bearer);
            c.origin = Some(origin);
            c.host = host;
            c.body = (!body.is_null()).then(|| body.clone());
            let (code, v) = d.send(c).await;
            assert_eq!(code, 403, "{method} {path}: {v}");
            assert!(!v.to_string().contains("Dispatch"));
        }
    }
}

#[tokio::test]
async fn ts41_validate_checks_bpmn_without_an_item_and_stores_nothing() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let check = |xml: String| {
        let d = &d;
        async move { call(d, "POST", VALIDATE, TOKEN, json!({"xml": xml})).await }
    };
    assert_eq!(check(BPMN.into()).await, (200, json!({"ok": true})));
    assert_eq!(refusal(&check("<nope".into()).await), (422, "not_xml"));
    assert_eq!(
        refusal(&check("<nope/>".into()).await),
        (422, "schema_invalid")
    );
    let over_cap = check("x".repeat(128 * 1024 + 1)).await;
    assert_eq!(refusal(&over_cap), (422, "too_large"));
    let over_request = check("x".repeat(300 * 1024)).await;
    assert_eq!(refusal(&over_request), (413, "too_large"));
    let secret = BPMN.replacen("name=\"", &format!("name=\"{SECRET} "), 1);
    assert!(secret.contains(SECRET), "the fixture has a name");
    assert_eq!(refusal(&check(secret).await), (422, "sensitive_content"));
    for bearer in ["", "wrong", op.as_str()] {
        let reply = call(&d, "POST", VALIDATE, bearer, json!({"xml": BPMN})).await;
        assert_eq!(reply.0, 401, "{bearer}");
    }
    assert!(files(&d).is_empty());
}

#[tokio::test]
async fn ts39_ids_that_are_not_ulids_are_400() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let sentinel = d.base.join("sentinel.json");
    std::fs::write(&sentinel, "keep").unwrap();
    for id in ["..%2Fsentinel", "%2E%2E%2Fsentinel", "short", ".lock"] {
        let edit = with(uml("X"), json!({"expectedRevision": "x"}));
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
}

/// The agreed end-to-end check: two imports of one diagram stay as they were
/// when it is edited and then deleted.
async fn imports_are_independent(first: Value, second: Value) {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let shared = create(&d, &op, first).await;
    let id = text(&shared, "id");
    let items = [
        d.state.inbox.create("Solution one").unwrap().id,
        d.state.inbox.create("Solution two").unwrap().id,
    ];
    let mut notes = Vec::new();
    for item in &items {
        let (code, v) = import(&d, &op, id, item, json!({})).await;
        // The operator token is not the control token a note write needs.
        assert_eq!(code, 401, "{v}");
        let (code, v) = import(&d, TOKEN, id, item, json!({})).await;
        assert_eq!(code, 201, "{v}");
        assert_eq!(v["notes"].as_array().unwrap().last().unwrap(), &v["note"]);
        for key in ["type", "title", "body"] {
            assert_eq!(v["note"][key], shared[key], "{key}");
        }
        notes.push(v["notes"].clone());
    }
    let edit = with(second, json!({"expectedRevision": shared["revision"]}));
    let (code, changed) = call(&d, "PUT", &at(id), &op, edit).await;
    assert_eq!(code, 200, "{changed}");
    assert_ne!(changed["body"], shared["body"]);
    let path = delete_path(id, text(&changed, "revision"));
    assert_eq!(call(&d, "DELETE", &path, &op, Value::Null).await.0, 204);
    for (item, before) in items.iter().zip(notes) {
        let after = get(&d, &format!("/api/inbox/{item}/notes")).await;
        assert_eq!(after["notes"], before);
    }
}

#[tokio::test]
async fn ts15_ts17_uml_imports_are_independent_of_the_original() {
    let edited = json!({"body": "flowchart LR\n  a[Parcel] --> c[Depot]\n"});
    imports_are_independent(uml("Dispatch"), with(uml("Dispatch"), edited)).await;
}

#[tokio::test]
async fn ts18_bpmn_imports_are_independent_of_the_original() {
    let edited = BPMN.replacen("name=\"", "name=\"Edited ", 1);
    assert_ne!(edited, BPMN);
    let second = with(bpmn("Returns"), json!({"body": edited}));
    imports_are_independent(bpmn("Returns"), second).await;
}

#[tokio::test]
async fn ts24_ts25_an_import_is_checked_again() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let item = d.state.inbox.create("Solution").unwrap().id;
    let notes_path = format!("/api/inbox/{item}/notes");
    let before = get(&d, &notes_path).await;
    // Written by hand, so never screened by a save.
    hand_written(&d, UNKNOWN, "diagram", "<nope/>");
    let bad = import(&d, TOKEN, UNKNOWN, &item, json!({})).await;
    assert_eq!(refusal(&bad), (422, "schema_invalid"));
    let secret = format!("flowchart LR\n  a[{SECRET}]");
    hand_written(&d, UNKNOWN, "uml", &secret);
    let asks = import(&d, TOKEN, UNKNOWN, &item, json!({})).await;
    assert_eq!(refusal(&asks), (422, "sensitive_content"));
    let confirm = json!({"confirmSensitive": true});
    let agent = import(&d, TOKEN, UNKNOWN, &item, confirm.clone()).await;
    assert_eq!(refusal(&agent), (403, "operator_required"));
    assert_eq!(get(&d, &notes_path).await, before);
    let kept = import(&d, &op, UNKNOWN, &item, confirm).await;
    assert_eq!(kept.0, 201, "{}", kept.1);
}

#[tokio::test]
async fn ts26_a_component_link_is_imported_unchanged() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let link = format!(
        "flowchart LR\n  %% sebenza:kind deployment\n  a[\"«node» Host\"]\n  %% sebenza:element a {{\"component\":{{\"id\":\"{UNKNOWN}\",\"valuesRevision\":\"0123456789012345678901234567890123456789\"}}}}\n"
    );
    let shared = create(&d, &op, with(uml("Hosts"), json!({"body": link}))).await;
    let item = d.state.inbox.create("Solution").unwrap().id;
    let (code, v) = import(&d, TOKEN, text(&shared, "id"), &item, json!({})).await;
    assert_eq!(code, 201, "{v}");
    assert_eq!(text(&v["note"], "body"), link);
}

#[tokio::test]
async fn ts34_writes_and_refusals_are_audited_without_their_text() {
    let logs = crate::inbox_routes::diagram_tests::logs();
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let marker = format!("SHAREDMARKER{}", std::process::id());
    let body = json!({
        "type": "uml", "title": marker, "description": marker, "tags": [marker],
        "body": format!("flowchart LR\n  a[{marker} {SECRET}]"),
    });
    let refused = call(&d, "POST", ROOT, &op, body.clone()).await;
    assert_eq!(refusal(&refused), (422, "sensitive_content"));
    let confirmed = with(body.clone(), json!({"confirmSensitive": true}));
    let saved = create(&d, &op, confirmed.clone()).await;
    let id = text(&saved, "id").to_string();
    let edit = with(confirmed, json!({"expectedRevision": "stale"}));
    assert_eq!(call(&d, "PUT", &at(&id), &op, edit.clone()).await.0, 409);
    assert_eq!(call(&d, "PUT", &at(&marker), &op, edit).await.0, 400);
    call(&d, "DELETE", &at(&id), TOKEN, Value::Null).await;
    std::fs::write(d.base.join("diagrams").join(format!("{marker}.json")), "{").unwrap();
    get(&d, ROOT).await;
    let revision = text(&saved, "revision");
    let path = delete_path(&id, revision);
    assert_eq!(call(&d, "DELETE", &path, &op, Value::Null).await.0, 204);

    let lines: Vec<_> = d
        .audit
        .all()
        .into_iter()
        .filter(|r| r.action.starts_with("shared_diagram."))
        .collect();
    let seen: Vec<_> = lines
        .iter()
        .map(|r| {
            let action = r.action.strip_prefix("shared_diagram.").unwrap();
            let hash = r.hash_after.as_deref().unwrap_or("");
            (action, r.draft_id.as_str(), hash, r.refusal)
        })
        .collect();
    let id = id.as_str();
    let expected = [
        ("create", "", "", Some("sensitive_content")),
        ("create", id, revision, None),
        ("update", id, "", Some("stale_revision")),
        ("update", "", "", Some("bad_request")),
        ("delete", id, "", Some("operator_required")),
        ("delete", id, revision, None),
    ];
    assert_eq!(seen, expected);
    for line in &lines {
        assert!(!format!("{line:?}").contains(&marker), "{line:?}");
    }
    let logged = String::from_utf8_lossy(&logs.lock().unwrap()).to_string();
    let kept = logged
        .lines()
        .find(|l| l.contains("confirmed sensitive shared diagram") && l.contains(id))
        .expect("the confirmation is logged");
    assert!(kept.contains("body"), "names the field: {kept}");
    assert!(logged.contains("unusable shared diagram file"));
    assert!(!logged.contains(&marker), "diagram text in the logs");
}
