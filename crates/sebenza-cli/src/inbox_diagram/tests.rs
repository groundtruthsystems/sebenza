//! TS-39 (FR-22, AC-21): `sebenza-cli inbox diagram validate|put|get|versions`
//! against the fake daemon, which speaks the daemon's note-route contract.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::fake_daemon::{CONTROL, FakeDaemon, OPERATOR, SENSITIVE_MARKER};
use super::{DiagramCommand, Tokens, execute, parse};
use crate::http::Http;

const MINIMAL: &str = include_str!("../../../common/tests/fixtures/bpmn/minimal.bpmn");

fn a(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Both tokens, as after `sebenza-cli login`.
fn operator() -> Tokens {
    Tokens {
        control: Ok(CONTROL.into()),
        operator: Some(OPERATOR.into()),
    }
}

/// The control token only: not signed in as the operator.
fn control_only() -> Tokens {
    Tokens {
        control: Ok(CONTROL.into()),
        operator: None,
    }
}

/// A diagram file in a fresh temp dir.
fn file(name: &str, xml: &str) -> String {
    let dir =
        std::env::temp_dir().join(format!("sebenza-cli-diagram-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path: PathBuf = dir.join("flow.bpmn");
    std::fs::write(&path, xml).unwrap();
    path.to_string_lossy().to_string()
}

/// A diagram carrying the fake scan's synthetic sensitive label.
fn sensitive_xml() -> String {
    MINIMAL.replacen(
        "name=\"Review request\"",
        &format!("name=\"Review {SENSITIVE_MARKER}\""),
        1,
    )
}

struct Run {
    code: i32,
    out: Vec<u8>,
    err: String,
}

async fn run_on(port: u16, tokens: &Tokens, args: &[&str]) -> Run {
    let cmd = parse(&a(args)).expect("parses");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = execute(cmd, &Http::new(port), tokens, &mut out, &mut err).await;
    Run {
        code,
        out,
        err: String::from_utf8_lossy(&err).to_string(),
    }
}

async fn run(d: &FakeDaemon, tokens: &Tokens, args: &[&str]) -> Run {
    run_on(d.port, tokens, args).await
}

fn stdout(r: &Run) -> String {
    String::from_utf8_lossy(&r.out).to_string()
}

// ── Parsing ──────────────────────────────────────────────────────────────

#[test]
fn ts39_each_subcommand_parses_with_its_options() {
    assert_eq!(
        parse(&a(&["validate", "item", "f.bpmn"])).unwrap(),
        DiagramCommand::Validate {
            id: "item".into(),
            file: "f.bpmn".into(),
            replaces: None,
        }
    );
    assert_eq!(
        parse(&a(&["validate", "item", "f.bpmn", "--replaces", "n2"])).unwrap(),
        DiagramCommand::Validate {
            id: "item".into(),
            file: "f.bpmn".into(),
            replaces: Some("n2".into()),
        }
    );
    assert_eq!(
        parse(&a(&[
            "put",
            "item",
            "f.bpmn",
            "--note",
            "n2",
            "--title",
            "Claims flow",
            "--confirm-sensitive",
        ]))
        .unwrap(),
        DiagramCommand::Put {
            id: "item".into(),
            file: "f.bpmn".into(),
            note: Some("n2".into()),
            title: Some("Claims flow".into()),
            note_type: None,
            confirm_sensitive: true,
        }
    );
    assert_eq!(
        parse(&a(&[
            "get",
            "item",
            "n2",
            "--version",
            "3",
            "--generation",
            "2"
        ]))
        .unwrap(),
        DiagramCommand::Get {
            id: "item".into(),
            note: "n2".into(),
            version: Some(3),
            generation: Some(2),
        }
    );
    assert_eq!(
        parse(&a(&["versions", "item", "n2", "--json"])).unwrap(),
        DiagramCommand::Versions {
            id: "item".into(),
            note: "n2".into(),
            generation: None,
            json: true,
        }
    );
}

#[test]
fn ts39_missing_arguments_and_bad_numbers_are_refused() {
    for args in [
        vec!["validate", "item"],
        vec!["put", "item"],
        vec!["get", "item"],
        vec!["versions"],
        vec!["get", "item", "n2", "--version", "latest"],
        vec!["get", "item", "n2", "--version"],
        vec!["frobnicate", "item"],
        vec![],
    ] {
        assert!(parse(&a(&args)).is_err(), "{args:?} should be refused");
    }
}

// ── validate ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn ts39_validate_sends_exactly_the_xml_and_exits_zero() {
    let d = FakeDaemon::start().await;
    let f = file("validate-ok", MINIMAL);
    let r = run(&d, &control_only(), &["validate", "item", &f]).await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    assert!(stdout(&r).contains("valid"), "{}", stdout(&r));
    let w = d.writes();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].path, "/api/inbox/item/notes/diagram/validate");
    assert_eq!(
        w[0].body,
        json!({ "xml": MINIMAL }),
        "exact body, no extras"
    );
    assert_eq!(w[0].bearer(), Some(CONTROL));
    assert_eq!(
        w[0].headers.get("x-sebenza-caller").map(String::as_str),
        Some("cli")
    );
    assert_eq!(d.note_count(), 1, "the dry run stores nothing");
}

#[tokio::test]
async fn ts39_validate_passes_replaces_note_id() {
    let d = FakeDaemon::start().await;
    let f = file("validate-replaces", MINIMAL);
    let r = run(
        &d,
        &control_only(),
        &["validate", "item", &f, "--replaces", "n1"],
    )
    .await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    assert_eq!(
        d.writes()[0].body,
        json!({ "xml": MINIMAL, "replaces_note_id": "n1" })
    );
}

#[tokio::test]
async fn ts39_an_invalid_diagram_exits_non_zero_with_the_code_and_reasons() {
    let d = FakeDaemon::start().await;
    let f = file("validate-bad", "<not-bpmn/>");
    let r = run(&d, &control_only(), &["validate", "item", &f]).await;
    assert_ne!(r.code, 0);
    assert!(r.err.contains("schema_invalid"), "{}", r.err);
    assert!(r.err.contains("no bpmn:definitions root"), "{}", r.err);
}

// ── put ──────────────────────────────────────────────────────────────────

#[tokio::test]
async fn ts39_put_adds_a_diagram_note_with_the_list_hash_and_get_returns_it() {
    let d = FakeDaemon::start().await;
    let f = file("put-new", MINIMAL);
    let r = run(
        &d,
        &control_only(),
        &["put", "item", &f, "--title", "Claims flow"],
    )
    .await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    assert!(
        stdout(&r).contains("n2"),
        "names the new note: {}",
        stdout(&r)
    );

    let w = d.writes();
    assert_eq!(w.len(), 1);
    assert_eq!(
        (w[0].method.as_str(), w[0].path.as_str()),
        ("POST", "/api/inbox/item/notes")
    );
    assert_eq!(w[0].body["type"], "diagram");
    assert_eq!(w[0].body["title"], "Claims flow");
    assert_eq!(w[0].body["body"], MINIMAL, "plain XML, not encoded");
    assert_eq!(w[0].body["expectedListHash"], "hash-1");
    assert!(w[0].body.get("confirm_sensitive").is_none());
    assert_eq!(w[0].bearer(), Some(CONTROL));
    assert_eq!(
        w[0].headers.get("x-sebenza-caller").map(String::as_str),
        Some("cli")
    );
    assert_eq!(d.body_of("n2").as_deref(), Some(MINIMAL));

    let g = run(&d, &control_only(), &["get", "item", "n2"]).await;
    assert_eq!(g.code, 0, "stderr: {}", g.err);
    assert_eq!(
        g.out,
        MINIMAL.as_bytes(),
        "get prints the stored XML byte for byte"
    );
}

#[tokio::test]
async fn ts39_put_without_a_title_uses_the_file_stem() {
    let d = FakeDaemon::start().await;
    let f = file("put-stem", MINIMAL);
    let r = run(&d, &control_only(), &["put", "item", &f]).await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    assert_eq!(d.writes()[0].body["title"], "flow");
}

#[tokio::test]
async fn ts39_put_note_replaces_it_with_its_hash() {
    let d = FakeDaemon::start().await;
    let f = file("put-replace", MINIMAL);
    let r = run(&d, &control_only(), &["put", "item", &f, "--note", "n1"]).await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    let w = d.writes();
    assert_eq!(
        (w[0].method.as_str(), w[0].path.as_str()),
        ("PUT", "/api/inbox/item/notes/n1")
    );
    assert_eq!(w[0].body["type"], "diagram");
    assert_eq!(w[0].body["body"], MINIMAL);
    assert_eq!(w[0].body["expectedHash"], "hash-1");
    assert!(
        w[0].body.get("title").is_none(),
        "no --title keeps the title"
    );
    assert_eq!(d.type_of("n1").as_deref(), Some("diagram"));
    assert_eq!(d.body_of("n1").as_deref(), Some(MINIMAL));
}

#[tokio::test]
async fn ts39_a_sensitive_refusal_names_category_and_location_and_stores_nothing() {
    let d = FakeDaemon::start().await;
    let f = file("put-sensitive", &sensitive_xml());
    let r = run(&d, &operator(), &["put", "item", &f]).await;
    assert_ne!(r.code, 0);
    assert!(r.err.contains("sensitive_content"), "{}", r.err);
    assert!(r.err.contains("phi"), "names the category: {}", r.err);
    assert!(
        r.err.contains("body line 3"),
        "names the location: {}",
        r.err
    );
    assert!(
        r.err.contains("--confirm-sensitive"),
        "says how to confirm: {}",
        r.err
    );
    assert!(
        !r.err.contains(SENSITIVE_MARKER),
        "never echoes the content"
    );
    assert_eq!(d.writes().len(), 1, "no automatic resend without the flag");
    assert_eq!(d.note_count(), 1);
}

#[tokio::test]
async fn ts39_put_confirm_sensitive_resends_with_the_operator_token_after_the_refusal() {
    let d = FakeDaemon::start().await;
    let xml = sensitive_xml();
    let f = file("put-confirm", &xml);
    let r = run(&d, &operator(), &["put", "item", &f, "--confirm-sensitive"]).await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    let w = d.writes();
    assert_eq!(w.len(), 2, "one refused attempt, one confirmed resend");
    assert_eq!(w[0].bearer(), Some(CONTROL));
    assert!(w[0].body.get("confirm_sensitive").is_none());
    assert_eq!(w[1].bearer(), Some(OPERATOR));
    assert_eq!(w[1].body["confirm_sensitive"], true);
    assert_eq!(w[1].body["expectedListHash"], w[0].body["expectedListHash"]);
    assert_eq!(
        w[1].headers.get("x-sebenza-caller").map(String::as_str),
        Some("cli")
    );
    assert!(r.err.contains("phi"), "warns what it confirmed: {}", r.err);
    assert_eq!(d.body_of("n2").as_deref(), Some(xml.as_str()));
}

#[tokio::test]
async fn ts39_put_confirm_sensitive_on_a_replace_resends_the_same_hash() {
    let d = FakeDaemon::start().await;
    let f = file("put-confirm-replace", &sensitive_xml());
    let r = run(
        &d,
        &operator(),
        &["put", "item", &f, "--note", "n1", "--confirm-sensitive"],
    )
    .await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    let w = d.writes();
    assert_eq!(w.len(), 2);
    assert_eq!(w[1].method, "PUT");
    assert_eq!(w[1].body["expectedHash"], "hash-1");
    assert_eq!(w[1].body["confirm_sensitive"], true);
}

#[tokio::test]
async fn ts39_a_clean_put_with_confirm_sensitive_sends_no_confirmation() {
    let d = FakeDaemon::start().await;
    let f = file("put-clean-confirm", MINIMAL);
    let r = run(&d, &operator(), &["put", "item", &f, "--confirm-sensitive"]).await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    let w = d.writes();
    assert_eq!(w.len(), 1);
    assert!(w[0].body.get("confirm_sensitive").is_none());
    assert_eq!(w[0].bearer(), Some(CONTROL));
}

#[tokio::test]
async fn ts39_confirm_sensitive_without_login_is_a_clear_403_message() {
    let d = FakeDaemon::start().await;
    let f = file("put-confirm-nologin", &sensitive_xml());
    let r = run(
        &d,
        &control_only(),
        &["put", "item", &f, "--confirm-sensitive"],
    )
    .await;
    assert_ne!(r.code, 0);
    assert!(r.err.contains("operator_required"), "{}", r.err);
    assert!(r.err.contains("sebenza-cli login"), "{}", r.err);
    assert_eq!(d.note_count(), 1, "nothing stored");
}

// ── get ──────────────────────────────────────────────────────────────────

#[tokio::test]
async fn ts39_get_version_needs_the_operator_token_and_prints_that_body() {
    let d = FakeDaemon::start().await;
    let first = file("get-v1", MINIMAL);
    let second_xml = MINIMAL.replacen("Review request", "Review claim", 1);
    let second = file("get-v2", &second_xml);
    assert_eq!(
        run(&d, &control_only(), &["put", "item", &first])
            .await
            .code,
        0
    );
    let r = run(
        &d,
        &control_only(),
        &["put", "item", &second, "--note", "n2"],
    )
    .await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);

    let latest = run(&d, &control_only(), &["get", "item", "n2"]).await;
    assert_eq!(latest.out, second_xml.as_bytes());

    let v1 = run(&d, &operator(), &["get", "item", "n2", "--version", "1"]).await;
    assert_eq!(v1.code, 0, "stderr: {}", v1.err);
    assert_eq!(
        v1.out,
        MINIMAL.as_bytes(),
        "the earlier body, byte for byte"
    );
    let req = d.requests().pop().unwrap();
    assert_eq!(req.path, "/api/inbox/item/notes/n2/versions/1");
    assert_eq!(req.bearer(), Some(OPERATOR));
}

#[tokio::test]
async fn ts39_get_version_without_login_is_a_clear_403_message() {
    let d = FakeDaemon::start().await;
    let f = file("get-nologin", MINIMAL);
    run(&d, &control_only(), &["put", "item", &f, "--note", "n1"]).await;
    let r = run(
        &d,
        &control_only(),
        &["get", "item", "n1", "--version", "1"],
    )
    .await;
    assert_ne!(r.code, 0);
    assert!(r.out.is_empty(), "no body leaked");
    assert!(r.err.contains("operator_required"), "{}", r.err);
    assert!(r.err.contains("sebenza-cli login"), "{}", r.err);
}

#[tokio::test]
async fn ts39_get_of_a_missing_note_exits_non_zero() {
    let d = FakeDaemon::start().await;
    let r = run(&d, &control_only(), &["get", "item", "n9"]).await;
    assert_ne!(r.code, 0);
    assert!(r.err.contains("n9"), "{}", r.err);
}

// ── versions ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn ts39_versions_lists_what_the_api_returns() {
    let d = FakeDaemon::start().await;
    let f = file("versions", MINIMAL);
    run(&d, &control_only(), &["put", "item", &f, "--note", "n1"]).await;
    let g = file("versions-2", &MINIMAL.replacen("Done", "Closed", 1));
    run(&d, &control_only(), &["put", "item", &g, "--note", "n1"]).await;

    let json_run = run(&d, &operator(), &["versions", "item", "n1", "--json"]).await;
    assert_eq!(json_run.code, 0, "stderr: {}", json_run.err);
    let printed: Value = serde_json::from_slice(&json_run.out).expect("JSON");
    let req = d.requests().pop().unwrap();
    assert_eq!(req.path, "/api/inbox/item/notes/n1/versions");
    assert_eq!(req.bearer(), Some(OPERATOR));
    assert_eq!(printed.as_array().map(Vec::len), Some(2));
    assert_eq!(printed[1]["note_hash"], "hash-2", "the API's own rows");

    let table = run(&d, &operator(), &["versions", "item", "n1"]).await;
    assert_eq!(table.code, 0, "stderr: {}", table.err);
    let text = stdout(&table);
    assert!(text.contains("replaced"), "{text}");
    assert!(
        text.lines().count() >= 3,
        "a header and one row per version: {text}"
    );
}

#[tokio::test]
async fn ts39_versions_passes_the_generation() {
    let d = FakeDaemon::start().await;
    let r = run(
        &d,
        &operator(),
        &["versions", "item", "n1", "--generation", "2"],
    )
    .await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    assert_eq!(
        d.requests().pop().unwrap().path,
        "/api/inbox/item/notes/n1/versions?generation=2"
    );
}

#[tokio::test]
async fn ts39_versions_without_login_is_a_clear_403_message() {
    let d = FakeDaemon::start().await;
    let f = file("versions-nologin", MINIMAL);
    run(&d, &control_only(), &["put", "item", &f, "--note", "n1"]).await;
    let r = run(&d, &control_only(), &["versions", "item", "n1"]).await;
    assert_ne!(r.code, 0);
    assert!(r.out.is_empty(), "no metadata printed");
    assert!(r.err.contains("operator_required"), "{}", r.err);
    assert!(r.err.contains("sebenza-cli login"), "{}", r.err);
}

// ── Failures: invalid file, missing token, unreachable daemon ────────────

#[tokio::test]
async fn ts39_an_unreadable_file_exits_non_zero_before_any_request() {
    let d = FakeDaemon::start().await;
    for sub in ["validate", "put"] {
        let r = run(
            &d,
            &control_only(),
            &[sub, "item", "/nonexistent/sebenza/flow.bpmn"],
        )
        .await;
        assert_ne!(r.code, 0, "{sub}");
        assert!(
            r.err.contains("/nonexistent/sebenza/flow.bpmn"),
            "{sub}: {}",
            r.err
        );
    }
    assert!(d.requests().is_empty());
}

#[tokio::test]
async fn ts39_a_non_utf8_file_exits_non_zero() {
    let d = FakeDaemon::start().await;
    let dir = std::env::temp_dir().join(format!("sebenza-cli-diagram-{}-bin", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("flow.bpmn");
    std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
    let r = run(
        &d,
        &control_only(),
        &["validate", "item", path.to_str().unwrap()],
    )
    .await;
    assert_ne!(r.code, 0);
    assert!(r.err.contains("UTF-8"), "{}", r.err);
    assert!(d.requests().is_empty());
}

#[tokio::test]
async fn ts39_a_missing_control_token_exits_non_zero_with_the_reason() {
    let d = FakeDaemon::start().await;
    let f = file("no-token", MINIMAL);
    let tokens = Tokens {
        control: Err("no control token at /tmp/x/control-token".into()),
        operator: None,
    };
    for args in [vec!["validate", "item", &f], vec!["put", "item", &f]] {
        let r = run(&d, &tokens, &args).await;
        assert_ne!(r.code, 0, "{args:?}");
        assert!(r.err.contains("no control token"), "{args:?}: {}", r.err);
    }
    assert!(d.writes().is_empty(), "nothing sent without a token");
}

#[tokio::test]
async fn ts39_an_unreachable_daemon_exits_non_zero_with_the_reason() {
    // Bound but never listening: it refuses connections, and no other test
    // can be given the port while it is held.
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = held.local_addr().unwrap().port();
    let f = file("unreachable", MINIMAL);
    for args in [
        vec!["validate", "item", f.as_str()],
        vec!["put", "item", f.as_str()],
        vec!["get", "item", "n1"],
        vec!["versions", "item", "n1"],
    ] {
        let r = run_on(port, &operator(), &args).await;
        assert_ne!(r.code, 0, "{args:?}");
        assert!(r.err.contains("Could not connect"), "{args:?}: {}", r.err);
    }
}

// ── uml notes (track uml_diagram_library_20261222, TS-55) ───────────────

/// A `uml` body with entity codes, comments, trailing blanks and no final
/// newline, so any rewriting shows.
const UML: &str = "flowchart TB\n%% sebenza:kind activity\n%% sebenza:element a {\"properties\":[\"site: 50\\u0025\"]}\n  a(\"«action» Ring #35;1\")  \n\n\tb";

#[tokio::test]
async fn ts55_a_uml_note_is_added_with_type_and_round_trips() {
    let d = FakeDaemon::start().await;
    let f = file("uml-add", UML);
    let r = run(&d, &control_only(), &["put", "item", &f, "--type", "uml"]).await;
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    assert_eq!(d.type_of("n2").as_deref(), Some("uml"));
    assert_eq!(d.body_of("n2").as_deref(), Some(UML));
    let g = run(&d, &control_only(), &["get", "item", "n2"]).await;
    assert_eq!(g.code, 0, "stderr: {}", g.err);
    assert_eq!(g.out, UML.as_bytes(), "byte for byte");
}

#[tokio::test]
async fn ts55_replacing_keeps_each_notes_type() {
    let d = FakeDaemon::start().await;
    let uml = file("uml-replace", UML);
    let bpmn = file("bpmn-replace", MINIMAL);
    for args in [
        vec!["put", "item", &uml, "--type", "uml"],
        vec!["put", "item", &bpmn, "--type", "diagram"],
    ] {
        assert_eq!(run(&d, &control_only(), &args).await.code, 0);
    }
    let changed = UML.replacen("Ring", "Answer", 1);
    let uml = file("uml-replace-2", &changed);
    let xml = MINIMAL.replacen("Done", "Closed", 1);
    let bpmn = file("bpmn-replace-2", &xml);
    for (note, path, kind, body) in [
        ("n2", &uml, "uml", changed.as_str()),
        ("n3", &bpmn, "diagram", xml.as_str()),
    ] {
        let r = run(&d, &control_only(), &["put", "item", path, "--note", note]).await;
        assert_eq!(r.code, 0, "{note}: {}", r.err);
        assert_eq!(d.type_of(note).as_deref(), Some(kind), "{note}");
        let g = run(&d, &control_only(), &["get", "item", note]).await;
        assert_eq!(g.out, body.as_bytes(), "{note}: byte for byte");
    }
}

#[tokio::test]
async fn ts55_a_type_that_would_change_the_note_is_refused() {
    let d = FakeDaemon::start().await;
    let f = file("uml-mismatch", UML);
    run(&d, &control_only(), &["put", "item", &f, "--type", "uml"]).await;
    let sent = d.writes().len();
    let args = ["put", "item", &f, "--note", "n2", "--type", "diagram"];
    let r = run(&d, &control_only(), &args).await;
    assert_ne!(r.code, 0);
    assert!(r.err.contains("n2 is a uml note"), "{}", r.err);
    assert_eq!(d.writes().len(), sent, "nothing sent");
}

#[tokio::test]
async fn ts55_get_still_refuses_other_note_types() {
    let d = FakeDaemon::start().await;
    let r = run(&d, &control_only(), &["get", "item", "n1"]).await;
    assert_ne!(r.code, 0);
    assert!(r.err.contains("text note"), "{}", r.err);
}

#[test]
fn ts55_only_the_diagram_types_are_accepted() {
    for args in [
        vec!["put", "item", "f.mmd", "--type", "general"],
        vec!["put", "item", "f.mmd", "--type"],
    ] {
        assert!(parse(&a(&args)).is_err(), "{args:?} should be refused");
    }
}
