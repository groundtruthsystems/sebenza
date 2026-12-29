//! Copies (TS-25), history (TS-26) and long lines.

use super::super::store::{Grant, GrantEnd};
use super::*;
use chrono::Utc;

fn message(author: Author, text: &str, provider: &str) -> Message {
    Message {
        id: random_ulid(),
        author,
        text: text.into(),
        created_at: String::new(),
        provider: provider.into(),
        grants_used: Vec::new(),
        selected_id: None,
        target_ids: Vec::new(),
        component_ids: Vec::new(),
        allow_changes: None,
    }
}

fn grant(id: &str, kind: ItemKind, revision: &str) -> Grant {
    Grant {
        id: id.into(),
        kind,
        item_id: (kind != ItemKind::Message).then(|| "d".into()),
        revision: revision.into(),
        provider: "p".into(),
        created_at: String::new(),
        ended_at: None,
        ended_why: None,
    }
}

fn texts(conversation: &Conversation, provider: &str) -> Vec<String> {
    let lines = history(conversation, provider).lines;
    let text = |line: &str| {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        value["text"].as_str().unwrap().to_string()
    };
    lines.lines().map(text).collect()
}

#[test]
fn ts26_history_goes_only_where_it_went_before() {
    let conversation = Conversation {
        messages: vec![
            message(Author::Operator, "asked p", "p"),
            message(Author::Helper, "answer from p", "p"),
            message(Author::Error, "failed", ""),
            message(Author::Operator, "never sent", ""),
            message(Author::Helper, "answer from q", "q"),
        ],
        ..Conversation::default()
    };
    assert_eq!(
        texts(&conversation, "p"),
        ["asked p", "answer from p", "never sent"]
    );
    assert_eq!(texts(&conversation, "q"), ["never sent", "answer from q"]);
}

#[test]
fn ts26_a_grant_that_ends_drops_every_message_that_used_it() {
    let used = |author, text| Message {
        grants_used: vec!["g".into()],
        ..message(author, text, "p")
    };
    let conversation = Conversation {
        messages: vec![
            message(Author::Operator, "before", "p"),
            used(Author::Operator, "ask about it"),
            used(Author::Helper, "about it"),
        ],
        grants: vec![grant("g", ItemKind::Diagram, "r")],
        ..Conversation::default()
    };
    let grants = history(&conversation, "p").grants;
    assert_eq!(
        grants.into_iter().collect::<Vec<_>>(),
        ["g"],
        "it is inherited"
    );
    for why in [GrantEnd::Revoked, GrantEnd::Changed, GrantEnd::Provider] {
        let mut ended = conversation.clone();
        ended.grants[0].end(why, Utc::now());
        assert_eq!(texts(&ended, "p"), ["before"], "{why:?}");
        ended.grants.push(grant("new", ItemKind::Diagram, "r2"));
        assert_eq!(texts(&ended, "p"), ["before"], "{why:?}, granted again");
    }
}

#[test]
fn ts24_a_flagged_message_needs_a_grant_for_exactly_its_text() {
    let secret = "the MRN 1234567 patient";
    let revision = sha256_hex(secret);
    let mut conversation = Conversation {
        messages: vec![message(Author::Operator, secret, "p")],
        ..Conversation::default()
    };
    assert!(texts(&conversation, "p").is_empty());
    conversation.grants = vec![grant("g", ItemKind::Message, &revision)];
    assert_eq!(texts(&conversation, "p"), [secret]);
    conversation.messages[0].text.push('!');
    assert!(texts(&conversation, "p").is_empty());
}

#[test]
fn ts26_the_newest_whole_messages_within_the_limit_are_sent() {
    let long = |c: &str| message(Author::Operator, &c.repeat(15 * 1024), "");
    let conversation = Conversation {
        messages: vec![
            message(Author::Operator, "old", ""),
            long("a"),
            long("b"),
            long("c"),
        ],
        ..Conversation::default()
    };
    let lines = history(&conversation, "p").lines;
    assert!(lines.len() <= MAX_HISTORY_BYTES);
    let starts: Vec<String> = texts(&conversation, "p")
        .iter()
        .map(|t| t[..1].into())
        .collect();
    assert_eq!(starts, ["b", "c"]);
}

#[test]
fn long_lines_are_split_and_join_back() {
    let long = "é".repeat(MAX_LINE_CHARS * 2 + 1);
    let exact = "x".repeat(MAX_LINE_CHARS);
    let text = format!("short\n{long}\n{exact}\n");
    let split = split_long_lines(&text, "<~1~>");
    assert_eq!(split.matches("<~1~>\n").count(), 2);
    assert!(
        split
            .lines()
            .all(|l| l.chars().count() <= MAX_LINE_CHARS + 5)
    );
    assert_eq!(split.replace("<~1~>\n", ""), text);
}

#[test]
fn ts31_only_a_turn_folder_is_ever_deleted() {
    let root = std::env::temp_dir().join(format!("sebenza-turn-root-{}", random_ulid()));
    let kept = [
        root.join("other"),
        root.join("sebenza-diagram-turn-x"),
        root.join("a/b"),
    ];
    kept.iter().for_each(|d| fs::create_dir_all(d).unwrap());
    let turn = new_directory(&root);
    let nested = root.join("a").join(turn.file_name().unwrap());
    fs::create_dir_all(turn.join("diagrams")).unwrap();
    fs::create_dir_all(&nested).unwrap();
    for dir in kept.iter().chain([&nested, &root, &turn]) {
        remove_directory(&root, dir);
    }
    assert!(!turn.exists());
    assert!(kept.iter().chain([&nested]).all(|d| d.exists()));
    fs::remove_dir_all(&root).unwrap();
}
