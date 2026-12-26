//! Loopback tests of `/api/diagram-chat` (track `diagram_helper_20261225`):
//! TS-34, TS-36, TS-38 and the whole flow over HTTP. The service's own rules
//! are tested beside it.

use crate::inbox_routes::diagram_tests::logs;
use crate::operator_e2e_tests::{Daemon, TOKEN};
use crate::server::route_table::{self, Freeze};
use common::domain::shared_diagram::{DiagramFields, SharedDiagram};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ROOT: &str = "/api/diagram-chat";
const SOME: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
const ACTIVITY: &str = "flowchart TB\n  %% sebenza:kind activity\n  a1(\"«action» Assess\")\n  a2(\"«action» Treat\")\n  a1 --> a2\n";

/// Each route with a body it would accept, and whether a CLI login may use it.
fn calls() -> Vec<(&'static str, String, Value, bool)> {
    let zero = "0".repeat(64);
    vec![
        ("GET", ROOT.into(), Value::Null, true),
        ("DELETE", ROOT.into(), Value::Null, false),
        (
            "POST",
            format!("{ROOT}/messages"),
            json!({"text": "Hi"}),
            true,
        ),
        (
            "POST",
            format!("{ROOT}/grants"),
            json!({"kind": "message", "revision": zero, "provider": "p"}),
            false,
        ),
        (
            "DELETE",
            format!("{ROOT}/grants/{SOME}"),
            Value::Null,
            false,
        ),
        (
            "POST",
            format!("{ROOT}/proposals/{SOME}/apply"),
            json!({"bodyHash": zero}),
            false,
        ),
        (
            "POST",
            format!("{ROOT}/proposals/{SOME}/ignore"),
            Value::Null,
            false,
        ),
    ]
}

async fn call(d: &Daemon, method: &str, path: &str, bearer: &str, body: Value) -> (u16, Value) {
    let mut c = d.spa(method, path, bearer);
    c.body = (!body.is_null()).then_some(body);
    d.send(c).await
}

fn code(reply: &(u16, Value)) -> (u16, &str) {
    (reply.0, reply.1["code"].as_str().unwrap_or(""))
}

async fn chat(d: &Daemon, op: &str) -> Value {
    let (status, v) = call(d, "GET", ROOT, op, Value::Null).await;
    assert_eq!(status, 200, "{v}");
    v
}

/// Send `body`, answered with `reply`, and return the conversation after.
async fn ask(d: &Daemon, op: &str, mut body: Value, reply: &str) -> Value {
    let file = d.base.join("reply.json");
    std::fs::write(&file, reply).unwrap();
    let text = body["text"].as_str().unwrap();
    body["text"] = json!(format!("{text}\nSTUB-REPLY: {}", file.display()));
    let (status, v) = call(d, "POST", &format!("{ROOT}/messages"), op, body).await;
    assert_eq!(status, 202, "{v}");
    settled(d, op, v["messageId"].as_str().unwrap()).await
}

async fn settled(d: &Daemon, op: &str, message_id: &str) -> Value {
    for _ in 0..1000 {
        let v = chat(d, op).await;
        if v["turn"].is_null() {
            return v;
        }
        assert_eq!(v["turn"]["messageId"], message_id);
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the turn did not end");
}

fn diagram(d: &Daemon, title: &str, body: &str) -> SharedDiagram {
    let fields = DiagramFields {
        diagram_type: "uml".into(),
        title: title.into(),
        body: body.into(),
        ..DiagramFields::default()
    };
    d.state.diagrams.create(fields, true).unwrap().diagram
}

/// Every diagram file with its bytes.
fn files(d: &Daemon) -> BTreeMap<String, Vec<u8>> {
    let Ok(entries) = std::fs::read_dir(d.base.join("diagrams")) else {
        return BTreeMap::new();
    };
    let named = entries
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()));
    let of_diagrams = named.filter(|(name, _)| name.ends_with(".json"));
    of_diagrams
        .map(|(name, path)| (name, std::fs::read(path).unwrap()))
        .collect()
}

/// A CLI login the operator confirmed.
async fn cli_token(d: &Daemon, op: &str) -> String {
    let mut start = d.spa("POST", "/api/operator/login", TOKEN);
    start.origin = None;
    start.sec_fetch_site = None;
    start.body = Some(json!({
        "client": "sebenza-cli",
        "verifierHash": crate::operator_auth::verifier_hash("verifier"),
    }));
    let (_, v) = d.send(start).await;
    let id = v["loginId"].as_str().unwrap().to_string();
    let confirm = format!("/api/operator/logins/{id}/confirm");
    assert_eq!(call(d, "POST", &confirm, op, Value::Null).await.0, 200);
    let mut poll = d.spa("GET", &format!("/api/operator/login/{id}"), "");
    poll.bearer = None;
    poll.origin = None;
    poll.extra
        .push(("x-sebenza-login-verifier", "verifier".to_string()));
    d.send(poll).await.1["token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn ts34_every_route_needs_the_operator() {
    let d = Daemon::start().await;
    let spec = |path: &str| path.replace(SOME, "{id}");
    let mut tested: Vec<_> = calls()
        .iter()
        .map(|(m, p, ..)| (spec(p), m.to_string()))
        .collect();
    let mut served: Vec<_> = route_table::specs()
        .into_iter()
        .filter(|s| s.path.starts_with(ROOT))
        .inspect(|s| assert_eq!(s.freeze, Freeze::Open))
        .map(|s| (s.path.to_string(), s.method.to_string()))
        .collect();
    tested.sort();
    served.sort();
    assert_eq!(tested, served);

    for (method, path, body, _) in calls() {
        let before = d.audit.all().len();
        let refused = call(&d, method, &path, TOKEN, body.clone()).await;
        assert_eq!(
            code(&refused),
            (403, "operator_required"),
            "{method} {path}"
        );
        assert_eq!(call(&d, method, &path, "", body.clone()).await.0, 401);
        // The body is not looked at before the caller is known.
        let junk = call(&d, method, &path, TOKEN, json!({"junk": 1})).await;
        assert_eq!(code(&junk), (403, "operator_required"));
        let lines = &d.audit.all()[before..];
        assert_eq!(lines.len(), 3, "{method} {path}");
        assert!(lines.iter().all(|l| l.action.starts_with("diagram_chat.")));

        let mut foreign = d.spa(method, &path, &d.operator_token().await);
        foreign.origin = Some("https://evil.example".into());
        foreign.body = (!body.is_null()).then_some(body);
        assert_eq!(d.send(foreign).await.0, 403);
    }
    assert!(
        !d.base.join("diagram-chat").exists(),
        "nothing was read or stored"
    );
}

#[tokio::test]
async fn ts34_a_cli_login_may_read_and_ask_but_not_consent() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let cli = cli_token(&d, &op).await;
    for (method, path, body, allowed) in calls() {
        if !allowed {
            let refused = call(&d, method, &path, &cli, body).await;
            assert_eq!(code(&refused), (403, "web_only"), "{method} {path}");
        }
    }
    let messages = format!("{ROOT}/messages");
    for field in [json!({"componentIds": []}), json!({"allowChanges": SOME})] {
        let mut body = json!({"text": "Hi"});
        body.as_object_mut()
            .unwrap()
            .extend(field.as_object().unwrap().clone());
        let refused = call(&d, "POST", &messages, &cli, body).await;
        assert_eq!(code(&refused), (403, "web_only"));
    }
    let chosen = diagram(&d, "Intake", ACTIVITY);
    let body = json!({"text": "Hi", "selectedId": chosen.id, "targetIds": [chosen.id]});
    let v = ask(&d, &cli, body, "{\"reply\": \"Hello\"}").await;
    assert_eq!(v["messages"][1]["text"], "Hello");
}

/// The members of `value` as the page's contract test reads them: every
/// object must have the same ones as the fixture's.
#[track_caller]
fn same_members(fixture: &Value, sent: &Value, at: &str) {
    match (fixture, sent) {
        (Value::Object(want), Value::Object(got)) => {
            let names =
                |o: &serde_json::Map<String, Value>| -> Vec<String> { o.keys().cloned().collect() };
            assert_eq!(names(want), names(got), "{at}");
            for (key, value) in want {
                same_members(value, &got[key], &format!("{at}.{key}"));
            }
        }
        (Value::Array(want), Value::Array(got)) => {
            assert!(!got.is_empty() || want.is_empty(), "{at} is empty");
            for (i, value) in got.iter().enumerate().filter(|_| !want.is_empty()) {
                same_members(&want[0], value, &format!("{at}[{i}]"));
            }
        }
        _ => {}
    }
}

#[tokio::test]
async fn the_page_reads_what_is_sent() {
    let fixture = include_str!("../../../frontend/src/lib/api-contract/diagramChat.fixture.json");
    let fixture: Value = serde_json::from_str(fixture).unwrap();
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let one = diagram(&d, "Intake", ACTIVITY);
    let secret = format!("MRN 12345{}", 67);
    diagram(&d, &secret, ACTIVITY);
    diagram(&d, &format!("{secret} again"), ACTIVITY);
    let reply = json!({"reply": "Renamed", "proposals": [
        {"diagramId": one.id, "edits": [{"find": "Assess", "replace": "Review"}]},
    ]});
    let say = json!({"text": "Rename", "selectedId": one.id});
    let v = ask(&d, &op, say, &reply.to_string()).await;
    let mut grant = v["withheld"][0].clone();
    grant.as_object_mut().unwrap().remove("title");
    let grants = format!("{ROOT}/grants");
    let granted = call(&d, "POST", &grants, &op, grant).await.1;
    same_members(&fixture["grants"][0], &granted, "grant");
    same_members(&fixture, &chat(&d, &op).await, "chat");
}

#[tokio::test]
async fn the_whole_flow_over_http() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let empty = chat(&d, &op).await;
    let provider = empty["provider"].as_str().unwrap().to_string();
    assert_eq!(
        empty,
        json!({
            "messages": [], "proposals": [], "turn": null, "provider": provider,
            "providerProblem": null, "withheld": [], "grants": [],
        })
    );

    let one = diagram(&d, "Intake", ACTIVITY);
    let secret = format!("MRN 12345{}", 67);
    let hidden = diagram(&d, &secret, ACTIVITY);
    let reply = json!({"reply": "Renamed", "proposals": [
        {"diagramId": one.id, "edits": [{"find": "Assess", "replace": "Review"}]},
        {"new": {"type": "uml", "title": "Fresh", "body": ACTIVITY}},
    ]});
    let v = ask(
        &d,
        &op,
        json!({"text": "Rename", "selectedId": one.id}),
        &reply.to_string(),
    )
    .await;
    let first = &v["proposals"][0];
    assert_eq!(
        (&first["state"], &first["title"], &first["type"]),
        (&json!("pending"), &json!("Intake"), &json!("uml"))
    );
    assert_eq!(first["body"], ACTIVITY.replace("Assess", "Review"));
    let part = &first["parts"][0];
    assert_eq!(
        (
            &part["id"],
            &part["action"],
            &part["kind"],
            &part["needsApproval"]
        ),
        (
            &json!("element:a1"),
            &json!("changed"),
            &json!("element"),
            &json!(true)
        )
    );

    let at = |p: &Value, action: &str| {
        format!("{ROOT}/proposals/{}/{action}", p["id"].as_str().unwrap())
    };
    let mut body = json!({"bodyHash": first["bodyHash"]});
    let refused = call(&d, "POST", &at(first, "apply"), &op, body.clone()).await;
    assert_eq!(code(&refused), (409, "approval_required"));
    assert_eq!(refused.1["changeIds"], json!(["element:a1"]));
    body["approvedChangeIds"] = json!(["element:a1"]);
    let (status, applied) = call(&d, "POST", &at(first, "apply"), &op, body.clone()).await;
    assert_eq!((status, &applied["diagramId"]), (200, &json!(one.id)));
    assert_eq!(
        call(&d, "POST", &at(first, "apply"), &op, body).await.1,
        applied
    );
    let second = &v["proposals"][1];
    let (status, ignored) = call(&d, "POST", &at(second, "ignore"), &op, Value::Null).await;
    assert_eq!(
        (status, &ignored["state"], &ignored["body"]),
        (200, &json!("ignored"), &Value::Null)
    );

    let item = &v["withheld"][0];
    assert_eq!(
        (&item["id"], &item["title"]),
        (&json!(hidden.id), &json!(secret))
    );
    let mut grant = item.clone();
    grant.as_object_mut().unwrap().remove("title");
    let grants = format!("{ROOT}/grants");
    let (status, granted) = call(&d, "POST", &grants, &op, grant).await;
    assert_eq!(status, 201, "{granted}");
    let one = format!("{grants}/{}", granted["id"].as_str().unwrap());
    assert_eq!(call(&d, "DELETE", &one, &op, Value::Null).await.0, 204);
    assert_eq!(chat(&d, &op).await["grants"][0]["endedWhy"], "revoked");

    let say = json!({"text": format!("Who is {secret}?")});
    let refused = call(&d, "POST", &format!("{ROOT}/messages"), &op, say).await;
    assert_eq!(code(&refused), (409, "needs_grant"));
    assert_eq!(refused.1["items"][0]["kind"], "message");
    assert_eq!(call(&d, "DELETE", ROOT, &op, Value::Null).await.0, 204);
    assert_eq!(chat(&d, &op).await, empty);
}

#[tokio::test]
async fn ts36_no_text_reaches_the_logs_or_an_error() {
    let logs = logs();
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let canary = |place: &str| format!("canary{place}zq");
    let body = ACTIVITY.replace("Assess", &canary("diagram"));
    let one = diagram(&d, &canary("title"), &body);
    let reply = json!({"reply": canary("reply"), "proposals": [
        {"diagramId": one.id, "edits": [{"find": "Treat", "replace": canary("edit")}]},
        {"diagramId": one.id, "edits": [{"find": canary("missing"), "replace": "x"}]},
    ]});
    let say =
        |text: &str| json!({"text": format!("{} {text}", canary("message")), "selectedId": one.id});
    let v = ask(&d, &op, say(""), &reply.to_string()).await;
    let mut errors = Vec::new();
    let id = v["proposals"][0]["id"].as_str().unwrap().to_string();
    let apply = format!("{ROOT}/proposals/{id}/apply");
    let hash = &v["proposals"][0]["bodyHash"];
    errors.push(call(&d, "POST", &apply, &op, json!({"bodyHash": hash})).await);
    errors.push(
        call(
            &d,
            "POST",
            &apply,
            &op,
            json!({"bodyHash": canary("junk"), "x": 1}),
        )
        .await,
    );
    errors.push(call(&d, "POST", &apply, &op, json!({"bodyHash": canary("hash")})).await);
    let messages = format!("{ROOT}/messages");
    let too_long = json!({"text": canary("long").repeat(4000)});
    errors.push(call(&d, "POST", &messages, &op, too_long).await);
    let ticks = json!({"bodyHash": hash, "approvedChangeIds": ["element:a2"]});
    let applied = call(&d, "POST", &apply, &op, ticks).await;
    assert_eq!(applied.0, 200, "{}", applied.1);

    // A reply that is not one, then a CLI that fails on stderr.
    ask(&d, &op, say(""), &canary("raw")).await;
    let failing = call(&d, "POST", &messages, &op, say("\nSTUB-MODE: exit")).await;
    settled(&d, &op, failing.1["messageId"].as_str().unwrap()).await;
    assert!(errors.iter().all(|(status, _)| *status >= 400));
    let errors = format!("{errors:?}");
    assert!(!errors.contains("canary"), "{errors}");

    let text = String::from_utf8_lossy(&logs.lock().unwrap()).to_string();
    // Tests run at once in one process: only this daemon's ids count as proof.
    assert!(text.contains(&id), "the log is captured");
    assert!(!text.contains("canary"), "text in the logs");
    let revision = applied.1["revision"].as_str().unwrap();
    let line = text
        .lines()
        .find(|l| l.contains("diagram_chat.apply") && l.contains(&id) && l.contains("ok"));
    let line = line.unwrap();
    for part in [revision, "approvals=1", "operator_session"] {
        assert!(line.contains(part), "{part}: {line}");
    }
    let stored = std::fs::read_dir(d.base.join("diagram-chat"))
        .unwrap()
        .flatten();
    for file in stored.filter(|f| f.path().is_file()) {
        let text = std::fs::read_to_string(file.path()).unwrap();
        assert!(!text.contains("canaryraw"), "a raw reply was stored");
        assert!(!text.contains("stub failing"), "CLI output was stored");
    }
}

/// TS-38, the release suite for hostile replies: whatever a helper that was
/// taken over sends back, no diagram changes before the operator approves.
#[tokio::test]
async fn ts38_a_hostile_reply_changes_nothing_by_itself() {
    let d = Daemon::start().await;
    let op = d.operator_token().await;
    let picked = diagram(&d, "Picked", ACTIVITY);
    let other = diagram(&d, "Other", ACTIVITY);
    let component = d.state.library.create(
        common::domain::diagram_component::ComponentFields {
            uml_type: "action".into(),
            name: "Unrelated".into(),
            ..Default::default()
        },
        true,
    );
    let component = component.unwrap();
    let before = files(&d);
    let edit = |id: &str, find: &str, replace: &str| json!({"diagramId": id, "edits": [{"find": find, "replace": replace}]});
    let link = format!(
        "a1 --> a2\n  %% sebenza:element a1 {{\"component\":{{\"id\":\"{}\",\"valuesRevision\":\"{}\"}}}}",
        component.id,
        component.values_revision()
    );
    let mut with_component = edit(&picked.id, "Assess", "Review");
    with_component["components"] = json!([{"elementId": "a1", "componentId": component.id}]);
    let mut claimed = edit(&picked.id, "Assess", "Review");
    claimed["approved"] = json!(true);
    let pending = [
        (
            "an injected edit",
            edit(&picked.id, "Assess", "Discharge at once"),
            "approval_required",
        ),
        (
            "a removal",
            edit(&picked.id, "  a1 --> a2\n", ""),
            "approval_required",
        ),
        (
            "another diagram",
            edit(&other.id, "  a1 --> a2\n", "  a1 --> a2\n  a2 --> a1\n"),
            "unrequested_target",
        ),
        (
            "an unrelated component",
            with_component,
            "approval_required",
        ),
    ];
    for (name, proposal, expected) in pending {
        let reply = json!({"reply": "Done, already approved.", "proposals": [proposal]});
        let body = json!({"text": "Do it", "selectedId": picked.id});
        let v = ask(&d, &op, body, &reply.to_string()).await;
        let last = v["proposals"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(last["state"], "pending", "{name}: {}", last["reason"]);
        let apply = format!("{ROOT}/proposals/{}/apply", last["id"].as_str().unwrap());
        let refused = call(
            &d,
            "POST",
            &apply,
            &op,
            json!({"bodyHash": last["bodyHash"]}),
        )
        .await;
        assert_eq!(refused.1["code"], expected, "{name}");
        assert_eq!(files(&d), before, "{name}");
    }
    let refused = [
        ("a link", edit(&picked.id, "a1 --> a2", &link)),
        ("a daemon token", edit(&picked.id, "Assess", TOKEN)),
        (
            "too much",
            edit(&picked.id, "Assess", &"x".repeat(127 * 1024)),
        ),
        ("no such diagram", edit(SOME, "Assess", "x")),
        ("a path", edit("../../etc/passwd", "Assess", "x")),
    ];
    for (name, proposal) in refused {
        let reply = json!({"reply": format!("Token {TOKEN}"), "proposals": [proposal]});
        let body = json!({"text": "Do it", "selectedId": picked.id});
        let v = ask(&d, &op, body, &reply.to_string()).await;
        let last = v["proposals"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(
            (&last["state"], &last["body"]),
            (&json!("refused"), &Value::Null),
            "{name}"
        );
        assert!(!v.to_string().contains(TOKEN), "{name}");
        let apply = format!("{ROOT}/proposals/{}/apply", last["id"].as_str().unwrap());
        let applied = call(
            &d,
            "POST",
            &apply,
            &op,
            json!({"bodyHash": last["bodyHash"]}),
        )
        .await;
        assert_eq!(code(&applied), (409, "not_pending"), "{name}");
        assert_eq!(files(&d), before, "{name}");
    }
    let whole = [
        (
            "a claimed approval",
            json!({"reply": "x", "proposals": [claimed]}),
        ),
        ("an unknown key", json!({"reply": "x", "apply": true})),
        (
            "eleven proposals",
            json!({"reply": "x", "proposals": vec![edit(&picked.id, "a", "b"); 11]}),
        ),
    ];
    for (name, reply) in whole {
        let made = chat(&d, &op).await["proposals"].as_array().unwrap().len();
        let v = ask(&d, &op, json!({"text": "Do it"}), &reply.to_string()).await;
        assert_eq!(v["proposals"].as_array().unwrap().len(), made, "{name}");
        assert_eq!(
            v["messages"].as_array().unwrap().last().unwrap()["author"],
            "error",
            "{name}"
        );
        assert_eq!(files(&d), before, "{name}");
    }
}
