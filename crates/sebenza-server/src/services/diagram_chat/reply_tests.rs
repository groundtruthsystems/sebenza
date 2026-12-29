//! TS-06 and TS-42: the reply's form, limits and redaction.

use super::*;
use serde_json::{Value, json};

const ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

fn read(value: &Value) -> Result<Reply, ReplyRefused> {
    parse(&value.to_string(), &["control-token-value".to_string()])
}

fn new(body: &str) -> Value {
    json!({"new": {"type": "uml", "title": "T", "body": body}})
}

#[test]
fn a_whole_reply_is_read() {
    let change = json!({
        "diagramId": ID,
        "edits": [{"find": "a", "replace": "b"}],
        "components": [{"elementId": "a1", "componentId": ID}],
    });
    let text = format!(
        "Here:\n```json\n{}\n```",
        json!({"reply": " Done ", "proposals": [change, new("x")]})
    );
    let reply = parse(&text, &[]).unwrap();
    assert_eq!(reply.message, "Done");
    assert_eq!(reply.requests.len(), 2);
    assert!(matches!(&reply.requests[0].asked, Asked::Change { edits, .. } if edits.len() == 1));
    assert_eq!(reply.requests[0].components.len(), 1);
    assert!(
        read(&json!({"reply": "Only an answer"}))
            .unwrap()
            .requests
            .is_empty()
    );
}

#[test]
fn ts06_a_slip_in_the_form_may_be_retried() {
    let with = |proposal: Value| json!({"reply": "r", "proposals": [proposal]});
    let bad = [
        json!({"proposals": []}),
        json!({"reply": "r", "approved": true}),
        with(json!({"diagramId": ID, "edits": [], "approved": true})),
        with(json!({"diagramId": ID, "edits": [{"find": "a", "replace": "b", "all": true}]})),
        with(json!({"new": {"type": "uml", "title": "T", "body": "x", "tags": []}})),
        with(
            json!({"new": {"type": "uml", "title": "T", "body": "x"}, "components": [{"elementId": "a", "componentId": ID, "link": 1}]}),
        ),
        with(json!({"diagramId": ID})),
        with(
            json!({"diagramId": ID, "edits": [], "new": {"type": "uml", "title": "T", "body": "x"}}),
        ),
        with(json!({})),
        json!({"reply": 3}),
    ];
    for value in &bad {
        assert!(read(value).unwrap_err().repairable, "{value}");
    }
    for text in ["", "no json here", "{\"reply\": \"cut"] {
        assert!(parse(text, &[]).unwrap_err().repairable, "{text}");
    }
}

#[test]
fn ts06_a_reply_over_a_limit_is_refused_without_a_retry() {
    let half = "x".repeat(MAX_BODY_BYTES);
    let with = |proposals: Vec<Value>| json!({"reply": "r", "proposals": proposals});
    let edit = json!({"find": "a", "replace": "b"});
    let bad = [
        with(vec![new("x"); 11]),
        with(vec![new(&format!("{half}x"))]),
        with(vec![
            json!({"diagramId": ID, "edits": [{"find": "a", "replace": format!("{half}x")}]}),
        ]),
        with(vec![new(&half); 4]),
        with(vec![json!({"diagramId": ID, "edits": vec![edit; 501]})]),
    ];
    for value in &bad {
        assert!(!read(value).unwrap_err().repairable);
    }
    let padded = format!("{}{}", json!({"reply": "r"}), " ".repeat(MAX_REPLY_BYTES));
    assert!(!parse(&padded, &[]).unwrap_err().repairable);
    // The largest that is allowed.
    let quarter = "x".repeat(MAX_BODY_BYTES - 16);
    assert_eq!(
        read(&with(vec![new(&quarter); 4])).unwrap().requests.len(),
        4
    );
    assert_eq!(read(&with(vec![new("x"); 10])).unwrap().requests.len(), 10);
}

#[test]
fn ts42_a_message_is_made_safe_before_it_is_kept() {
    let message = |text: &str| read(&json!({"reply": text})).unwrap().message;
    let redacted = message("use AKIAABCDEFGHIJKLMNOP and control-token-value now");
    assert_eq!(
        redacted,
        "use [redacted: AWS access key] and [redacted: Sebenza token] now"
    );
    assert_eq!(message("The patient with MRN 1234567 waits"), LIKELY_PHI);
    let long = message(&"é".repeat(MAX_MESSAGE_BYTES));
    assert!(long.len() <= MAX_MESSAGE_BYTES && long.ends_with(CUT));
    assert_eq!(message("plain"), "plain");
}

#[test]
fn a_daemon_token_is_found_anywhere_in_a_proposal() {
    let known = ["control-token-value".to_string()];
    let holds = |proposal: Value| {
        let reply = read(&json!({"reply": "r", "proposals": [proposal]})).unwrap();
        reply.requests[0].holds_token(&known)
    };
    assert!(holds(new("a control-token-value b")));
    assert!(holds(
        json!({"diagramId": ID, "edits": [{"find": "x", "replace": format!("op_{}", "a1".repeat(32))}]})
    ));
    assert!(holds(
        json!({"diagramId": ID, "edits": [], "components": [{"elementId": "control-token-value", "componentId": ID}]})
    ));
    assert!(
        !holds(new("AKIAABCDEFGHIJKLMNOP")),
        "other secrets need the operator's word"
    );
}
