//! Whole turns against the stub CLI: TS-01, TS-21, TS-24 to TS-31, TS-42.

use super::provider::tests::Machine;
use super::run::TurnFailure;
use super::store::{Proposal, ProposalState};
use super::*;
use crate::services::role_runner::test_runner;
use common::adapters::diagram_library_store::LibraryStore;
use common::adapters::diagram_space_store::DiagramStore;
use common::domain::diagram_component::{Component, ComponentFields};
use common::domain::shared_diagram::DiagramFields;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Text the scan flags as patient data.
pub(crate) const FLAGGED: &str = "MRN 1234567";
pub(crate) const ACTIVITY: &str = "flowchart TB\n  %% sebenza:kind activity\n  a1(\"«action» Assess\")\n  a2(\"«action» Treat\")\n  a1 --> a2\n";

/// Keeps the audit lines.
#[derive(Default)]
pub(crate) struct Lines(Mutex<Vec<ChatAudit>>);

impl ChatAuditSink for Lines {
    fn record(&self, line: &ChatAudit) {
        self.0.lock().unwrap().push(line.clone());
    }
}

impl Lines {
    pub(crate) fn of(&self, action: &str) -> Vec<ChatAudit> {
        let lines = self.0.lock().unwrap();
        lines
            .iter()
            .filter(|l| l.action == action)
            .cloned()
            .collect()
    }
}

/// The service of a test daemon that keeps everything under `base`, with the
/// stub as `claude`.
pub(crate) fn test_service(
    base: &std::path::Path,
    diagrams: Arc<DiagramSpaceService>,
    library: Arc<DiagramLibraryService>,
    factory: Arc<FactorySettings>,
) -> Arc<DiagramChatService> {
    let bin = base.join("helper-bin");
    for dir in [&bin, &base.join("helper-tmp"), &base.join("helper-home")] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let stub = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/services/role_runner/testdata/stub-role.sh"
    );
    let _ = std::os::unix::fs::symlink(stub, bin.join("claude"));
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let home = base.join("helper-home").display().to_string();
    let env = vec![("PATH".into(), path), ("HOME".into(), home)];
    let roles = test_runner(base);
    roles.add_known_secret(crate::operator_e2e_tests::TOKEN);
    Arc::new(DiagramChatService::new(ChatParts {
        dir: base.join("diagram-chat"),
        temp_root: base.join("helper-tmp"),
        diagrams,
        library,
        roles: Arc::new(roles),
        factory,
        host: HelperHost::new(env, base.join("helper-managed"), "linux"),
        audit: Arc::new(audit::TracingChatAudit),
    }))
}

/// A chat service over temporary folders, with the stub as `claude`.
pub(crate) struct Rig {
    pub machine: Machine,
    pub chat: Arc<DiagramChatService>,
    pub audit: Arc<Lines>,
    /// Days the clock is ahead.
    pub day: Arc<Mutex<i64>>,
}

impl Rig {
    pub(crate) fn new() -> Rig {
        Rig::with_max_jobs(None)
    }

    fn with_max_jobs(roles: Option<Arc<RoleRunner>>) -> Rig {
        let machine = Machine::new();
        let host = machine.host();
        Rig::on(machine, host, roles)
    }

    /// A rig whose helper runs with `host`'s environment.
    pub(crate) fn with_host(host: HelperHost) -> Rig {
        Rig::on(Machine::new(), host, None)
    }

    fn on(machine: Machine, host: HelperHost, roles: Option<Arc<RoleRunner>>) -> Rig {
        std::fs::create_dir(machine.dir.join("tmp")).unwrap();
        let day = Arc::new(Mutex::new(0));
        let audit = Arc::new(Lines::default());
        let chat = Rig::service(&machine, host, &day, &audit, roles);
        Rig {
            machine,
            chat,
            audit,
            day,
        }
    }

    fn service(
        machine: &Machine,
        host: HelperHost,
        day: &Arc<Mutex<i64>>,
        audit: &Arc<Lines>,
        roles: Option<Arc<RoleRunner>>,
    ) -> Arc<DiagramChatService> {
        let dir = &machine.dir;
        let day = day.clone();
        let clock = move || {
            let start = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
            start + chrono::Duration::days(*day.lock().unwrap())
        };
        let library = LibraryStore::with_dir(dir.join("library"));
        let diagrams = DiagramStore::with_dir(dir.join("diagrams"));
        let parts = ChatParts {
            dir: dir.join("diagram-chat"),
            temp_root: dir.join("tmp"),
            diagrams: Arc::new(DiagramSpaceService::new(diagrams)),
            library: Arc::new(DiagramLibraryService::new(library)),
            roles: roles.unwrap_or_else(|| Arc::new(test_runner(dir))),
            factory: Arc::new(FactorySettings::new(dir.join("sebenza.yaml"))),
            host,
            audit: audit.clone(),
        };
        Arc::new(DiagramChatService::new(parts).with_clock(Arc::new(clock)))
    }

    /// A daemon started again on the same files and environment.
    pub(crate) fn restart(&mut self) {
        let host = self.machine.host();
        self.chat = Rig::service(&self.machine, host, &self.day, &self.audit, None);
    }

    pub(crate) fn diagram(&self, title: &str, body: &str) -> SharedDiagram {
        self.typed("uml", title, body)
    }

    pub(crate) fn typed(&self, diagram_type: &str, title: &str, body: &str) -> SharedDiagram {
        let fields = DiagramFields {
            diagram_type: diagram_type.into(),
            title: title.into(),
            body: body.into(),
            ..DiagramFields::default()
        };
        self.chat.diagrams.create(fields, true).unwrap().diagram
    }

    /// Save `body` over a diagram, as its editor would.
    pub(crate) fn edit(&self, diagram: &SharedDiagram, body: &str) -> SharedDiagram {
        let now = self.chat.diagrams.get(&diagram.id).unwrap();
        let fields = DiagramFields {
            body: body.into(),
            ..now.fields.clone()
        };
        let saved = self
            .chat
            .diagrams
            .update(&now.id, &now.revision(), fields, true);
        saved.unwrap().diagram
    }

    pub(crate) fn component(&self, uml_type: &str, name: &str) -> Component {
        let fields = ComponentFields {
            uml_type: uml_type.into(),
            name: name.into(),
            properties: BTreeMap::from([("os".into(), "Linux".into())]),
            ..ComponentFields::default()
        };
        self.chat.library.create(fields, true).unwrap()
    }

    /// `text` with the lines that steer the stub: what to reply, and where to
    /// record what it was given.
    pub(crate) fn steered(&self, text: &str, reply: &Value) -> String {
        let file = self.machine.dir.join(format!("reply-{}", random_ulid()));
        std::fs::write(&file, reply.to_string()).unwrap();
        let log = self.log().display().to_string();
        format!("{text}\nSTUB-LOG: {log}\nSTUB-REPLY: {}", file.display())
    }

    pub(crate) fn log(&self) -> PathBuf {
        self.machine.dir.join("log")
    }

    pub(crate) async fn send(&self, say: Say) -> Result<String, ChatError> {
        let id = self.chat.say(say, CredentialClass::OperatorSession).await?;
        self.idle().await;
        Ok(id)
    }

    /// Send `text`, answered with `reply`, and return the last message.
    pub(crate) async fn ask(&self, say: Say, reply: Value) -> Message {
        let text = self.steered(&say.text, &reply);
        self.send(Say { text, ..say }).await.unwrap();
        self.read().messages.pop().unwrap()
    }

    pub(crate) async fn idle(&self) {
        for _ in 0..1000 {
            if self.chat.store.try_turn().unwrap().is_some() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the turn did not end");
    }

    pub(crate) fn read(&self) -> Conversation {
        self.chat.store.read().unwrap()
    }

    /// The proposals of the last answer.
    pub(crate) fn proposals(&self) -> Vec<Proposal> {
        let c = self.read();
        let last = c.messages.last().unwrap().id.clone();
        let of_last = c.proposals.into_iter().filter(|p| p.message_id == last);
        of_last.collect()
    }

    /// What the stub recorded under `name`, one entry per run.
    pub(crate) fn recorded(&self, name: &str) -> Vec<PathBuf> {
        let Ok(dir) = std::fs::read_dir(self.log()) else {
            return Vec::new();
        };
        let prefix = format!("{name}.");
        let of_name = |p: &PathBuf| {
            let file = p.file_name().unwrap().to_string_lossy();
            file.starts_with(&prefix)
        };
        let mut found: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(of_name).collect();
        found.sort_by_key(|p| std::fs::metadata(p).unwrap().modified().unwrap());
        found
    }

    pub(crate) fn last_prompt(&self) -> String {
        std::fs::read_to_string(self.recorded("prompt").last().unwrap()).unwrap()
    }

    /// Forget what the stub recorded.
    pub(crate) fn forget(&self) {
        let _ = std::fs::remove_dir_all(self.log());
    }

    fn allow(&self, item: &Withheld) -> Result<Grant, ChatError> {
        let request = GrantRequest {
            kind: item.kind,
            id: item.id.clone(),
            revision: item.revision.clone(),
            provider: item.provider.clone(),
        };
        self.chat.grant(request, CredentialClass::OperatorSession)
    }

    fn turn_folders(&self) -> usize {
        std::fs::read_dir(self.machine.dir.join("tmp"))
            .unwrap()
            .count()
    }
}

pub(crate) fn say(text: &str) -> Say {
    Say {
        text: text.into(),
        ..Say::default()
    }
}

pub(crate) fn about(text: &str, diagram: &SharedDiagram) -> Say {
    Say {
        selected_id: Some(diagram.id.clone()),
        ..say(text)
    }
}

pub(crate) fn answer(text: &str) -> Value {
    json!({"reply": text})
}

/// Every file under `dir` with its text.
pub(crate) fn files(dir: &std::path::Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if entry.path().is_dir() {
            for (inner, text) in files(&entry.path()) {
                out.insert(format!("{name}/{inner}"), text);
            }
        } else {
            out.insert(name, std::fs::read_to_string(entry.path()).unwrap());
        }
    }
    out
}

fn needed(result: Result<String, ChatError>) -> Vec<Withheld> {
    match result {
        Err(ChatError::NeedsGrant(items)) => items,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn ts01_a_question_is_answered_with_or_without_a_selection() {
    let rig = Rig::new();
    let intake = rig.diagram("Intake", ACTIVITY);
    let other = rig.diagram("Other", "sequenceDiagram\n  A->>B: hi");
    let node = rig.component("node", "Server");

    let reply = rig.ask(say("What is there?"), answer("Two diagrams")).await;
    assert_eq!(
        (reply.author, reply.text.as_str()),
        (Author::Helper, "Two diagrams")
    );
    let turn = files(&rig.recorded("turn")[0]);
    let names: Vec<&str> = turn.keys().map(String::as_str).collect();
    let mut expected = [
        format!("diagrams/{}.mmd", intake.id),
        format!("diagrams/{}.mmd", other.id),
        "index.jsonl".to_string(),
        format!("library/{}.json", node.id),
    ];
    assert_eq!(turn[&expected[0]], ACTIVITY);
    expected.sort();
    assert_eq!(names, expected);
    let index: Vec<Value> = turn["index.jsonl"]
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(index.len(), 4);
    assert!(index.iter().all(|l| l["selected"] != json!(true)));
    assert_eq!(
        index[3],
        json!({"kind": "not shown", "withheld": 0, "unreadable": 0})
    );

    let picked = Say {
        target_ids: vec![other.id.clone()],
        component_ids: vec![node.id.clone()],
        ..about("And this?", &intake)
    };
    rig.ask(picked, answer("Intake")).await;
    let turn = files(rig.recorded("turn").last().unwrap());
    let first: Value = serde_json::from_str(turn["index.jsonl"].lines().next().unwrap()).unwrap();
    assert_eq!(first["id"], json!(intake.id));
    assert_eq!(
        (&first["selected"], &first["target"]),
        (&json!(true), &json!(true))
    );
    let prompt = rig.last_prompt();
    assert!(prompt.contains(&format!("Selected diagram: {}\n", intake.id)));
    assert!(prompt.contains(&format!("changes: {}\n", other.id)));
    assert!(prompt.contains(&format!("attached: {}\n", node.id)));
    assert!(
        prompt.contains("\"text\":\"Two diagrams\""),
        "history: {prompt}"
    );
    assert_eq!(rig.turn_folders(), 0);
    let audit = rig.audit.of("diagram_chat.turn");
    assert_eq!(audit.len(), 2);
    assert_eq!(
        (audit[1].outcome, audit[1].caller.as_str()),
        ("ok", "operator_session")
    );
}

#[tokio::test]
async fn a_message_must_have_text_and_valid_picks() {
    let rig = Rig::new();
    let d = rig.diagram("Intake", ACTIVITY);
    let code = |r: Result<String, ChatError>| r.unwrap_err().code();
    assert_eq!(code(rig.send(say(" \n")).await), "invalid");
    assert_eq!(
        code(rig.send(say(&"x".repeat(MAX_TEXT_BYTES + 1))).await),
        "too_large"
    );
    let bad_id = Say {
        target_ids: vec!["../x".into()],
        ..say("x")
    };
    assert_eq!(code(rig.send(bad_id).await), "invalid");
    let not_picked = Say {
        allow_changes: Some(d.id.clone()),
        ..say("x")
    };
    assert_eq!(code(rig.send(not_picked).await), "invalid");
    let gone = Say {
        selected_id: Some(random_ulid()),
        ..say("x")
    };
    assert_eq!(code(rig.send(gone).await), "not_found");
    assert!(rig.read().messages.is_empty());
}

#[tokio::test]
async fn ts24_flagged_items_are_withheld_until_each_is_allowed() {
    let rig = Rig::new();
    let clean = rig.diagram("Intake", ACTIVITY);
    let flagged = rig.diagram(&format!("Visit {FLAGGED}"), ACTIVITY);
    let part = rig.component("node", FLAGGED);

    rig.ask(say("List them"), answer("One")).await;
    let turn = files(rig.recorded("turn").last().unwrap());
    assert!(turn.contains_key(&format!("diagrams/{}.mmd", clean.id)));
    let all: String = turn.values().cloned().collect();
    assert!(!all.contains(FLAGGED) && !all.contains(&flagged.id) && !all.contains(&part.id));
    assert!(all.contains("\"withheld\":2"), "counted, not named");
    let withheld = rig.read().withheld;
    let ids: Vec<_> = withheld.iter().map(|w| w.id.clone().unwrap()).collect();
    assert_eq!(ids, [flagged.id.clone(), part.id.clone()]);
    assert_eq!(withheld[0].title, format!("Visit {FLAGGED}"));

    let grant = rig.allow(&withheld[0]).unwrap();
    assert_eq!(rig.allow(&withheld[0]).unwrap(), grant, "allowed once");
    rig.ask(say("Again"), answer("Two")).await;
    let turn = files(rig.recorded("turn").last().unwrap());
    assert!(turn.contains_key(&format!("diagrams/{}.mmd", flagged.id)));
    assert!(!turn.values().any(|t| t.contains(&part.id)));
    let read = rig.read();
    assert!(
        read.messages
            .iter()
            .rev()
            .take(2)
            .all(|m| m.grants_used == [grant.id.clone()])
    );
    assert_eq!(rig.audit.of("diagram_chat.grant").len(), 1);
}

#[tokio::test]
async fn ts24_a_flagged_message_or_selection_stops_the_turn() {
    let rig = Rig::new();
    let flagged = rig.diagram("Visit", &format!("sequenceDiagram\n  A->>B: {FLAGGED}"));
    let text = rig.steered(&format!("Who is {FLAGGED}?"), &answer("No one"));
    let ask = about(&text, &flagged);
    let items = needed(rig.send(ask.clone()).await);
    let kinds: Vec<ItemKind> = items.iter().map(|i| i.kind).collect();
    assert_eq!(kinds, [ItemKind::Message, ItemKind::Diagram]);
    assert_eq!(items[0].revision, sha256_hex(&text));
    assert_eq!(items[1].title, "Visit");
    assert!(rig.read().messages.is_empty() && rig.recorded("prompt").is_empty());

    rig.allow(&items[0]).unwrap();
    assert_eq!(needed(rig.send(ask.clone()).await).len(), 1);
    rig.allow(&items[1]).unwrap();
    rig.send(ask.clone()).await.unwrap();
    assert!(rig.last_prompt().contains(FLAGGED));
    let other = Say {
        text: format!("{text} "),
        ..ask
    };
    assert_eq!(
        needed(rig.send(other).await)[0].kind,
        ItemKind::Message,
        "that text only"
    );
}

#[tokio::test]
async fn ts25_a_canary_in_any_field_reaches_no_file_and_no_prompt() {
    let rig = Rig::new();
    let field = |set: fn(&mut DiagramFields)| {
        let mut fields = DiagramFields {
            diagram_type: "uml".into(),
            title: "Named".into(),
            body: ACTIVITY.into(),
            ..DiagramFields::default()
        };
        set(&mut fields);
        rig.chat.diagrams.create(fields, true).unwrap();
    };
    field(|f| f.title = FLAGGED.into());
    field(|f| f.description = FLAGGED.into());
    field(|f| f.tags = vec![FLAGGED.into()]);
    field(|f| f.body = format!("sequenceDiagram\n  A->>B: {FLAGGED}"));
    let part = |set: fn(&mut ComponentFields)| {
        let mut fields = ComponentFields {
            uml_type: "node".into(),
            name: random_ulid(),
            ..ComponentFields::default()
        };
        set(&mut fields);
        rig.chat.library.create(fields, true).unwrap();
    };
    part(|f| f.name = FLAGGED.into());
    part(|f| f.stereotype = FLAGGED.into());
    part(|f| f.description = FLAGGED.into());
    part(|f| f.tags = vec![FLAGGED.into()]);
    part(|f| f.properties = BTreeMap::from([("MRN".into(), "1234567".into())]));
    let long = format!("sequenceDiagram\n  A->>B: {}", "word ".repeat(1000));
    let kept = rig.diagram("Long", &long);

    rig.ask(say("Look"), answer("ok")).await;
    let turn = files(rig.recorded("turn").last().unwrap());
    assert_eq!(turn.len(), 2, "{:?}", turn.keys());
    assert!(!turn.values().any(|t| t.contains("1234567")));
    assert!(!rig.last_prompt().contains("1234567"));
    assert_eq!(rig.read().withheld.len(), 9);
    // A copy is the scanned text but for the marker the prompt names.
    let prompt = rig.last_prompt();
    let marker = prompt.split("not part of the file: ").nth(1).unwrap();
    let marker = marker.lines().next().unwrap();
    let copy = &turn[&format!("diagrams/{}.mmd", kept.id)];
    assert!(copy.contains(marker));
    assert_eq!(copy.replace(&format!("{marker}\n"), ""), kept.fields.body);
}

#[tokio::test]
async fn ts26_a_revoked_or_changed_item_is_not_sent_again() {
    let mut rig = Rig::new();
    let flagged = rig.diagram(FLAGGED, ACTIVITY);
    rig.ask(say("first"), answer("nothing")).await;
    let grant = rig.allow(&rig.read().withheld[0]).unwrap();
    rig.ask(say("second"), answer("about it")).await;
    let sent = |rig: &Rig| {
        let turn = files(rig.recorded("turn").last().unwrap());
        turn.values().any(|t| t.contains(&flagged.id))
    };
    assert!(sent(&rig));

    // An edit ends the grant and drops what was said under it; the old text
    // back does not bring either back.
    let dropped = |rig: &Rig| {
        let prompt = rig.last_prompt();
        !prompt.contains("about it") && !prompt.contains("second")
    };
    rig.edit(&flagged, &format!("{ACTIVITY}  a2 --> a1\n"));
    rig.ask(say("third"), answer("still here")).await;
    assert!(!sent(&rig) && dropped(&rig));
    rig.edit(&flagged, ACTIVITY);
    rig.ask(say("fourth"), answer("x")).await;
    assert!(!sent(&rig) && dropped(&rig));
    assert!(rig.last_prompt().contains("still here"));
    assert_eq!(rig.read().grants[0].ended_why, Some(GrantEnd::Changed));
    let shown = rig.read().messages;
    assert!(shown.iter().any(|m| m.text == "about it"), "still shown");

    // So does revoking a live grant.
    let grant = {
        rig.chat
            .revoke(&grant.id, CredentialClass::OperatorSession)
            .unwrap();
        rig.allow(&rig.read().withheld[0]).unwrap()
    };
    rig.ask(say("second again"), answer("about it")).await;
    assert!(sent(&rig));
    let caller = CredentialClass::OperatorSession;
    rig.chat.revoke(&grant.id, caller).unwrap();
    assert_eq!(
        rig.chat.revoke("none", caller).unwrap_err().code(),
        "not_found"
    );
    rig.ask(say("fifth"), answer("x")).await;
    let prompt = rig.last_prompt();
    assert!(!prompt.contains("about it") && !prompt.contains("second"));
    assert!(prompt.contains("\"first"));

    // Another provider gets neither old replies nor old grants.
    let grant = rig.allow(&rig.read().withheld[0]).unwrap();
    rig.machine
        .set("ANTHROPIC_BASE_URL", "https://proxy.example");
    rig.restart();
    rig.ask(say("sixth"), answer("x")).await;
    let prompt = rig.last_prompt();
    assert!(!prompt.contains("nothing") && !prompt.contains("first") && !sent(&rig));
    rig.machine.env.retain(|(k, _)| k != "ANTHROPIC_BASE_URL");
    rig.restart();
    rig.ask(say("seventh"), answer("x")).await;
    assert!(!sent(&rig), "the grant stays ended");
    let read = rig.read();
    let ended = read.grants.iter().find(|g| g.id == grant.id).unwrap();
    assert_eq!(ended.ended_why, Some(GrantEnd::Provider));
}

/// A flagged item, allowed once and then talked about, with a proposal.
async fn talked_about(kind: ItemKind) -> (Rig, String) {
    let rig = Rig::new();
    let id = match kind {
        ItemKind::Component => rig.component("node", FLAGGED).id,
        _ => rig.diagram(FLAGGED, ACTIVITY).id,
    };
    rig.ask(say("first"), answer("x")).await;
    rig.allow(&rig.read().withheld[0]).unwrap();
    let new =
        json!({"type": "uml", "title": "PLANNED", "body": ACTIVITY.replace("Assess", "DRAFTED")});
    let reply = json!({"reply": "REPLIED", "proposals": [{"new": new}]});
    rig.ask(say("ASKED"), reply).await;
    assert_eq!(rig.read().proposals.len(), 1);
    rig.ask(say("next"), answer("INHERITED")).await;
    assert!(rig.last_prompt().contains("REPLIED"));
    (rig, id)
}

/// Whether anything from the turns of [`talked_about`] was sent last time.
fn is_sent(rig: &Rig) -> bool {
    let mut texts = vec![rig.last_prompt()];
    texts.extend(files(rig.recorded("turn").last().unwrap()).into_values());
    let said = ["ASKED", "REPLIED", "PLANNED", "DRAFTED", "INHERITED"];
    texts.iter().any(|t| said.iter().any(|s| t.contains(s)))
}

#[tokio::test]
async fn ts26_however_a_grant_ends_its_turns_are_not_sent_again() {
    type End = fn(&mut Rig, &str);
    let cases: [(&str, ItemKind, GrantEnd, End); 5] = [
        ("revoked", ItemKind::Diagram, GrantEnd::Revoked, |rig, _| {
            let grant = rig.read().grants[0].id.clone();
            let caller = CredentialClass::OperatorSession;
            rig.chat.revoke(&grant, caller).unwrap();
        }),
        (
            "provider",
            ItemKind::Diagram,
            GrantEnd::Provider,
            |rig, _| {
                rig.machine
                    .set("ANTHROPIC_BASE_URL", "https://proxy.example");
                rig.restart();
            },
        ),
        (
            "diagram",
            ItemKind::Diagram,
            GrantEnd::Changed,
            |rig, id| {
                let d = rig.chat.diagrams.get(id).unwrap();
                rig.edit(&d, &format!("{ACTIVITY}  a2 --> a1\n"));
            },
        ),
        (
            "component",
            ItemKind::Component,
            GrantEnd::Changed,
            |rig, id| {
                let c = rig.chat.library.get(id).unwrap();
                let mut fields = c.fields.clone();
                fields.properties.insert("os".into(), "Windows".into());
                let revision = c.revision();
                rig.chat
                    .library
                    .update(id, &revision, fields, true)
                    .unwrap();
            },
        ),
        (
            "deleted",
            ItemKind::Diagram,
            GrantEnd::Changed,
            |rig, id| {
                let d = rig.chat.diagrams.get(id).unwrap();
                rig.chat.diagrams.delete(id, &d.revision()).unwrap();
            },
        ),
    ];
    for (name, kind, why, end) in cases {
        let (mut rig, id) = talked_about(kind).await;
        end(&mut rig, &id);
        rig.ask(say("after"), answer("y")).await;
        assert!(!is_sent(&rig), "{name}");
        let read = rig.read();
        assert_eq!(read.grants[0].ended_why, Some(why), "{name}");
        assert!(read.messages.iter().any(|m| m.text == "REPLIED"), "{name}");
        assert_eq!(read.proposals.len(), 1, "{name}: still shown");
    }
}

#[tokio::test]
async fn ts26_a_change_after_the_message_is_accepted_counts() {
    let (rig, id) = talked_about(ItemKind::Diagram).await;
    let ready = rig.chat.host.ready().await.unwrap();
    let caller = CredentialClass::OperatorSession;
    let accepted = rig.chat.accept(say("after"), ready, caller).unwrap();
    let d = rig.chat.diagrams.get(&id).unwrap();
    rig.edit(&d, &format!("{ACTIVITY}  a2 --> a1\n"));
    let prompt = rig.chat.prepare(&accepted).unwrap().prompt;
    assert!(!prompt.contains("REPLIED"));
    assert_eq!(rig.read().grants[0].ended_why, Some(GrantEnd::Changed));
}

#[tokio::test]
async fn ts26_granting_ends_stale_grants_without_a_message_between() {
    // Another provider, seen only by a grant made there.
    let mut rig = Rig::new();
    rig.diagram(FLAGGED, ACTIVITY);
    rig.diagram(FLAGGED, ACTIVITY);
    rig.ask(say("first"), answer("x")).await;
    let items = rig.read().withheld;
    let first = rig.allow(&items[0]).unwrap();
    rig.machine
        .set("ANTHROPIC_BASE_URL", "https://proxy.example");
    rig.restart();
    let provider = rig.chat.host.provider().unwrap();
    rig.allow(&Withheld {
        provider,
        ..items[1].clone()
    })
    .unwrap();
    rig.machine.env.retain(|(k, _)| k != "ANTHROPIC_BASE_URL");
    rig.restart();
    let ended = |rig: &Rig, id: &str| {
        let grants = rig.read().grants;
        grants.iter().find(|g| g.id == id).unwrap().ended_why
    };
    assert_eq!(ended(&rig, &first.id), Some(GrantEnd::Provider));
    let again = rig.allow(&items[0]).unwrap();
    assert_ne!(again.id, first.id);

    // Another text, seen only by a grant for it.
    let rig = Rig::new();
    let flagged = rig.diagram(FLAGGED, ACTIVITY);
    rig.ask(say("first"), answer("x")).await;
    let item = rig.read().withheld[0].clone();
    let first = rig.allow(&item).unwrap();
    let edited = rig.edit(&flagged, &format!("{ACTIVITY}  a2 --> a1\n"));
    let revision = edited.revision();
    rig.allow(&Withheld { revision, ..item }).unwrap();
    rig.edit(&flagged, ACTIVITY);
    assert_eq!(ended(&rig, &first.id), Some(GrantEnd::Changed));
}

#[tokio::test]
async fn ts26_a_change_only_seen_by_the_page_or_at_startup_ends_grants() {
    type Look = fn(&Rig);
    let looks: [(&str, Look); 2] = [
        ("page", |rig| {
            let shown = rig.chat.view().unwrap().grants;
            assert_eq!(shown[0].ended_why, Some(GrantEnd::Provider));
        }),
        ("startup", |rig| rig.chat.settle().unwrap()),
    ];
    for (name, look) in looks {
        let (mut rig, id) = talked_about(ItemKind::Diagram).await;
        rig.machine
            .set("ANTHROPIC_BASE_URL", "https://proxy.example");
        rig.restart();
        look(&rig);
        rig.machine.env.retain(|(k, _)| k != "ANTHROPIC_BASE_URL");
        rig.restart();
        rig.ask(say("after"), answer("y")).await;
        assert!(!is_sent(&rig), "{name}");
        let turn = files(rig.recorded("turn").last().unwrap());
        assert!(!turn.values().any(|t| t.contains(&id)), "{name}");
        let grant = &rig.read().grants[0];
        assert_eq!(grant.ended_why, Some(GrantEnd::Provider), "{name}");
    }

    // So does a text that was there when the page looked.
    let (rig, id) = talked_about(ItemKind::Diagram).await;
    let d = rig.chat.diagrams.get(&id).unwrap();
    rig.edit(&d, &format!("{ACTIVITY}  a2 --> a1\n"));
    let shown = rig.chat.view().unwrap().grants;
    assert_eq!(shown[0].ended_why, Some(GrantEnd::Changed));
    rig.edit(&d, ACTIVITY);
    rig.ask(say("after"), answer("y")).await;
    assert!(!is_sent(&rig));
}

#[tokio::test]
async fn ts26_looking_changes_nothing_when_no_grant_ended() {
    let (rig, _) = talked_about(ItemKind::Diagram).await;
    let before = rig.read();
    assert_eq!(rig.chat.view().unwrap().grants, before.grants);
    assert_eq!(rig.read(), before);
}

/// Change the diagram, let `look` see it, and put the old text back.
fn change_and_restore(rig: &Rig, id: &str, look: impl Fn(&Rig)) {
    let d = rig.chat.diagrams.get(id).unwrap();
    let old = d.fields.body.clone();
    rig.edit(&d, &format!("{ACTIVITY}  a2 --> a1\n"));
    look(rig);
    let restored = rig.edit(&d, &old);
    assert_eq!(restored.revision(), d.revision());
}

#[tokio::test]
async fn ts26_a_grant_seen_to_end_while_a_turn_runs_stays_ended() {
    type Look = fn(&Rig);
    let looks: [(&str, Look); 2] = [
        ("page", |rig| {
            let shown = rig.chat.view().unwrap().grants;
            assert_eq!(shown[0].ended_why, Some(GrantEnd::Changed));
        }),
        ("hourly", |rig| rig.chat.settle().unwrap()),
    ];
    for (name, look) in looks {
        for is_prepared in [false, true] {
            let (rig, id) = talked_about(ItemKind::Diagram).await;
            let ready = rig.chat.host.ready().await.unwrap();
            let caller = CredentialClass::OperatorSession;
            let text = rig.steered("during", &answer("DURING"));
            let accepted = rig.chat.accept(say(&text), ready, caller).unwrap();
            if is_prepared {
                rig.chat.prepare(&accepted).unwrap();
                change_and_restore(&rig, &id, look);
                std::fs::remove_dir_all(&accepted.directory).unwrap();
            } else {
                change_and_restore(&rig, &id, look);
            }
            // The turn goes on, and must not bring the grant back.
            let prompt = rig.chat.prepare(&accepted).unwrap().prompt;
            assert!(!prompt.contains("REPLIED"), "{name} {is_prepared}");
            std::fs::remove_dir_all(&accepted.directory).unwrap();
            rig.chat.clone().run_turn(accepted).await;
            let grant = &rig.read().grants[0];
            assert_eq!(grant.ended_why, Some(GrantEnd::Changed), "{name}");
            assert!(rig.read().turn.is_none(), "{name}");

            rig.ask(say("after"), answer("y")).await;
            assert!(!is_sent(&rig), "{name} {is_prepared}");
            let turn = files(rig.recorded("turn").last().unwrap());
            assert!(!turn.values().any(|t| t.contains(&id)), "{name}");
        }
    }
}

#[tokio::test]
async fn ts26_a_grant_seen_to_end_while_the_helper_answers_stays_ended() {
    let (rig, id) = talked_about(ItemKind::Diagram).await;
    let slow = rig.steered("Hi", &answer("SLOW")) + "\nSTUB-MODE: slow";
    let caller = CredentialClass::OperatorSession;
    let turns = rig.recorded("turn").len();
    rig.chat.say(say(&slow), caller).await.unwrap();
    while rig.recorded("turn").len() == turns {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    change_and_restore(&rig, &id, |rig| {
        let shown = rig.chat.view().unwrap();
        assert!(shown.turn.is_some(), "the turn still runs");
        assert_eq!(shown.grants[0].ended_why, Some(GrantEnd::Changed));
    });
    let shown = rig.chat.view().unwrap().grants;
    assert_eq!(shown[0].ended_why, Some(GrantEnd::Changed));
    rig.idle().await;
    rig.ask(say("after"), answer("y")).await;
    assert!(!is_sent(&rig));
    assert!(!rig.last_prompt().contains("SLOW"));
    let turn = files(rig.recorded("turn").last().unwrap());
    assert!(!turn.values().any(|t| t.contains(&id)));
}

#[tokio::test]
async fn ts26_a_change_that_stops_the_turn_ends_the_grant() {
    let (rig, id) = talked_about(ItemKind::Diagram).await;
    let ready = rig.chat.host.ready().await.unwrap();
    let caller = CredentialClass::OperatorSession;
    let about = Say {
        selected_id: Some(id.clone()),
        ..say("during")
    };
    let accepted = rig.chat.accept(about, ready, caller).unwrap();
    change_and_restore(&rig, &id, |rig| {
        let stopped = rig.chat.prepare(&accepted).map(|_| ());
        assert_eq!(stopped, Err(TurnFailure::SelectedWithheld));
    });
    let grant = &rig.read().grants[0];
    assert_eq!(grant.ended_why, Some(GrantEnd::Changed));
}

#[tokio::test]
async fn ts26_a_message_whose_grant_ended_is_not_sent() {
    let rig = Rig::new();
    let text = rig.steered(FLAGGED, &answer("x"));
    let refused = rig.send(say(&text)).await;
    let Err(ChatError::NeedsGrant(items)) = refused else {
        panic!("{refused:?}");
    };
    rig.allow(&items[0]).unwrap();
    let ready = rig.chat.host.ready().await.unwrap();
    let caller = CredentialClass::OperatorSession;
    let accepted = rig.chat.accept(say(&text), ready, caller).unwrap();
    let end = |chat: &mut store::OpenChat<'_>| {
        chat.conversation.grants[0].end(GrantEnd::Provider, rig.chat.now());
        chat.save(rig.chat.now())
    };
    rig.chat.store.locked(end).unwrap();
    let stopped = rig.chat.prepare(&accepted).map(|_| ());
    assert_eq!(stopped, Err(TurnFailure::ProviderChanged));
}

#[tokio::test]
async fn ts26_a_message_first_sent_as_history_stays_with_that_provider() {
    let mut rig = Rig::new();
    let flagged = rig.diagram(FLAGGED, ACTIVITY);
    rig.ask(say("first"), answer("x")).await;
    // It is stored, and its turn ends before anything is sent.
    let ready = rig.chat.host.ready().await.unwrap();
    let caller = CredentialClass::OperatorSession;
    let accepted = rig.chat.accept(say("UNSENT"), ready, caller).unwrap();
    std::fs::create_dir_all(&accepted.directory).unwrap();
    rig.chat.clone().run_turn(accepted).await;
    let provider_of = |rig: &Rig| {
        let messages = rig.read().messages;
        let found = messages.iter().find(|m| m.text == "UNSENT").unwrap();
        (found.provider.clone(), found.grants_used.clone())
    };
    assert_eq!(provider_of(&rig), (String::new(), vec![]));

    // Another turn sends it, under what that turn was allowed.
    rig.allow(&rig.read().withheld[0]).unwrap();
    rig.ask(say("to A"), answer("x")).await;
    assert!(rig.last_prompt().contains("UNSENT"));
    let grant = rig.read().grants[0].id.clone();
    let provider = rig.chat.host.provider().unwrap();
    assert_eq!(provider_of(&rig), (provider, vec![grant]));

    rig.machine
        .set("ANTHROPIC_BASE_URL", "https://proxy.example");
    rig.restart();
    rig.ask(say("to B"), answer("x")).await;
    assert!(!rig.last_prompt().contains("UNSENT"));
    rig.machine.env.retain(|(k, _)| k != "ANTHROPIC_BASE_URL");
    rig.restart();
    rig.ask(say("to A again"), answer("x")).await;
    assert!(!rig.last_prompt().contains("UNSENT"), "its grant has ended");
    assert!(rig.last_prompt().contains("first"));
    assert!(rig.chat.diagrams.get(&flagged.id).is_ok());
}

#[tokio::test]
async fn ts26_a_grant_must_match_what_is_there_now() {
    let rig = Rig::new();
    let flagged = rig.diagram(FLAGGED, ACTIVITY);
    rig.ask(say("first"), answer("x")).await;
    let item = rig.read().withheld[0].clone();
    let refused = |item: Withheld| rig.allow(&item).unwrap_err().code();
    let provider = "claude via elsewhere".to_string();
    assert_eq!(
        refused(Withheld {
            provider,
            ..item.clone()
        }),
        "stale_grant"
    );
    let gone = Some(random_ulid());
    assert_eq!(
        refused(Withheld {
            id: gone,
            ..item.clone()
        }),
        "stale_grant"
    );
    assert_eq!(
        refused(Withheld {
            id: None,
            ..item.clone()
        }),
        "invalid"
    );
    let text = Withheld {
        kind: ItemKind::Message,
        id: None,
        revision: "not a hash".into(),
        ..item.clone()
    };
    assert_eq!(refused(text), "stale_grant");
    rig.edit(&flagged, &format!("{ACTIVITY}  a2 --> a1\n"));
    assert_eq!(refused(item), "stale_grant");
    assert!(rig.read().grants.is_empty());
}

#[tokio::test]
async fn ts26_clear_forgets_messages_and_grants() {
    let rig = Rig::new();
    rig.diagram(FLAGGED, ACTIVITY);
    rig.ask(say("first"), answer("x")).await;
    rig.allow(&rig.read().withheld[0]).unwrap();
    rig.chat.clear(CredentialClass::OperatorSession).unwrap();
    assert_eq!(
        rig.read(),
        Conversation {
            schema_version: 1,
            ..Conversation::default()
        }
    );
    rig.ask(say("second"), answer("x")).await;
    assert!(!rig.last_prompt().contains("first"));
    assert_eq!(rig.read().withheld.len(), 1);
    assert_eq!(rig.audit.of("diagram_chat.clear").len(), 1);
}

#[tokio::test]
async fn ts27_a_provider_changed_before_sending_sends_nothing() {
    let rig = Rig::new();
    let ready = rig.chat.host.ready().await.unwrap();
    let message = say(&rig.steered("hello", &answer("x")));
    let accepted = rig
        .chat
        .accept(message, ready, CredentialClass::OperatorSession)
        .unwrap();
    rig.machine
        .user_settings(json!({"env": {"CLAUDE_CODE_USE_BEDROCK": "1"}}));
    rig.chat.clone().run_turn(accepted).await;
    assert!(rig.recorded("prompt").is_empty());
    let read = rig.read();
    assert_eq!(read.messages[0].provider, "", "it was never sent");
    assert_eq!(
        read.messages[1].text,
        run::TurnFailure::ProviderChanged.to_string()
    );
    assert_eq!(rig.turn_folders(), 0);
}

#[tokio::test]
async fn ts24_a_selection_flagged_after_it_was_accepted_is_not_sent() {
    let rig = Rig::new();
    let d = rig.diagram("Intake", ACTIVITY);
    let ready = rig.chat.host.ready().await.unwrap();
    let message = about(&rig.steered("hello", &answer("x")), &d);
    let accepted = rig
        .chat
        .accept(message, ready, CredentialClass::OperatorSession)
        .unwrap();
    rig.edit(&d, &format!("sequenceDiagram\n  A->>B: {FLAGGED}"));
    rig.chat.clone().run_turn(accepted).await;
    assert!(rig.recorded("prompt").is_empty());
    assert_eq!(rig.audit.of("diagram_chat.turn")[0].outcome, "needs_grant");
}

#[tokio::test]
async fn ts29_a_failed_turn_says_so_and_the_next_one_runs() {
    let rig = Rig::new();
    std::fs::write(rig.machine.dir.join("bad"), "not json").unwrap();
    let bad = format!(
        "Hi\nSTUB-LOG: {}\nSTUB-REPLY: {}/bad",
        rig.log().display(),
        rig.machine.dir.display()
    );
    rig.send(say(&bad)).await.unwrap();
    let last = rig.read().messages.pop().unwrap();
    assert_eq!(
        (last.author, last.text),
        (Author::Error, run::TurnFailure::InvalidOutput.to_string())
    );
    assert_eq!(rig.recorded("prompt").len(), 2, "one retry");

    rig.send(say("Hi\nSTUB-MODE: exit")).await.unwrap();
    let last = rig.read().messages.pop().unwrap();
    assert_eq!(last.text, run::TurnFailure::AgentFailed.to_string());

    let limit = "factory:\n  diagrams:\n    helper: { timeout_secs: 1 }\n";
    std::fs::write(rig.machine.dir.join("sebenza.yaml"), limit).unwrap();
    rig.send(say("Hi\nSTUB-MODE: hang")).await.unwrap();
    let last = rig.read().messages.pop().unwrap();
    assert_eq!(last.text, run::TurnFailure::Timeout.to_string());

    assert_eq!(rig.ask(say("Hi"), answer("here")).await.text, "here");
    let outcomes: Vec<_> = rig
        .audit
        .of("diagram_chat.turn")
        .iter()
        .map(|l| l.outcome)
        .collect();
    assert_eq!(
        outcomes,
        ["invalid_output", "agent_failed", "timeout", "ok"]
    );
}

#[tokio::test]
async fn ts29_nothing_else_may_happen_while_a_turn_runs() {
    let rig = Rig::new();
    let slow = rig.steered("Hi", &answer("done")) + "\nSTUB-MODE: slow";
    let caller = CredentialClass::OperatorSession;
    rig.chat.say(say(&slow), caller).await.unwrap();
    assert!(rig.read().turn.is_some());
    let code = |r: Result<(), ChatError>| r.unwrap_err().code();
    assert_eq!(
        code(rig.chat.say(say("again"), caller).await.map(|_| ())),
        "turn_running"
    );
    let item = Withheld {
        kind: ItemKind::Message,
        id: None,
        title: String::new(),
        revision: "0".repeat(64),
        provider: "p".into(),
    };
    assert_eq!(code(rig.allow(&item).map(|_| ())), "turn_running");
    assert_eq!(code(rig.chat.revoke("g", caller)), "turn_running");
    assert_eq!(code(rig.chat.clear(caller)), "turn_running");
    // The hourly check leaves a running turn alone.
    rig.chat.settle().unwrap();
    assert!(rig.read().turn.is_some());
    rig.idle().await;
    assert_eq!(rig.read().messages.last().unwrap().text, "done");
}

/// A turn whose daemon stopped: its marker and its folder are left.
fn abandon(rig: &Rig) -> PathBuf {
    let dir = turn::new_directory(&rig.chat.temp_root);
    std::fs::create_dir_all(dir.join("diagrams")).unwrap();
    let leave = |chat: &mut OpenChat<'_>| {
        let asked = rig.chat.new_message(Author::Operator, "left".into());
        chat.conversation.turn = Some(TurnMarker {
            message_id: asked.id.clone(),
            directory: dir.clone(),
            started_at: asked.created_at.clone(),
        });
        chat.conversation.messages.push(asked);
        chat.save(rig.chat.now())
    };
    rig.chat.store.locked(leave).unwrap();
    dir
}

#[tokio::test]
async fn ts29_ts31_an_abandoned_turn_is_settled_at_startup_or_the_next_message() {
    let interrupted = run::TurnFailure::Interrupted.to_string();
    let mut rig = Rig::new();
    let dir = abandon(&rig);
    rig.restart();
    rig.chat.settle().unwrap();
    let read = rig.read();
    assert!(read.turn.is_none() && !dir.exists());
    assert_eq!(read.messages[1].text, interrupted);

    let dir = abandon(&rig);
    rig.ask(say("next"), answer("fine")).await;
    let texts: Vec<String> = rig.read().messages.into_iter().map(|m| m.text).collect();
    assert_eq!(texts[3], interrupted);
    assert_eq!(texts.last().unwrap(), "fine");
    assert!(!dir.exists());
}

#[tokio::test]
async fn ts30_a_helper_that_cannot_run_is_refused_before_anything_is_stored() {
    let rig = Rig::new();
    rig.machine.install("stub-old-claude.sh");
    let err = rig
        .send(say(&rig.steered("Hi", &answer("x"))))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "agent_refused");
    assert!(err.to_string().contains("2.1.358"), "{err}");
    assert!(!rig.machine.dir.join("diagram-chat").exists());
    assert!(rig.recorded("prompt").is_empty());
}

#[tokio::test]
async fn ts30_an_unproven_system_is_refused_before_anything_is_stored() {
    let machine = Machine::new();
    let host = machine.host_on("macos");
    let rig = Rig::on(machine, host, None);
    // Neither the environment nor Sebenza's settings can allow it.
    let settings = "factory:\n  diagrams:\n    helper: { timeout_secs: 60 }\n";
    std::fs::write(rig.machine.dir.join("sebenza.yaml"), settings).unwrap();
    let picked = rig.diagram("Intake", ACTIVITY);
    let text = rig.steered("Hi", &answer("x"));
    let err = rig.send(about(&text, &picked)).await.unwrap_err();
    assert_eq!(err.code(), "agent_refused");
    assert!(err.to_string().contains("operating system"), "{err}");
    assert!(!rig.machine.dir.join("diagram-chat").exists());
    assert_eq!(rig.turn_folders(), 0);
    assert!(rig.recorded("prompt").is_empty());

    // The panel is told why, and the diagrams can still be changed.
    let view = rig.chat.view().unwrap();
    assert_eq!(view.provider, None);
    assert_eq!(view.provider_problem, Some(err.to_string()));
    let edited = ACTIVITY.replace("Treat", "Refer");
    assert_eq!(rig.edit(&picked, &edited).fields.body, edited);
}

#[tokio::test]
async fn ts31_the_copies_are_owner_only_and_never_in_a_denied_folder() {
    use std::os::unix::fs::PermissionsExt;
    let rig = Rig::new();
    rig.diagram("Intake", ACTIVITY);
    rig.component("node", "Server");
    rig.ask(say("Hi"), answer("x")).await;
    let turn = rig.recorded("turn").pop().unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&turn), 0o700);
    assert_eq!(mode(&turn.join("diagrams")), 0o700);
    assert_eq!(mode(&turn.join("index.jsonl")), 0o600);

    let home = std::path::Path::new("/home/x");
    assert!(turn::is_denied(home, &home.join(".ai/tmp")));
    assert!(turn::is_denied(home, &home.join(".config")));
    assert!(!turn::is_denied(home, &home.join("tmp")) && !turn::is_denied(home, "/tmp".as_ref()));
}

#[tokio::test]
async fn ts31_a_turn_without_a_slot_shows_that_it_waits() {
    let base = std::env::temp_dir().join(format!("sebenza-chat-slot-{}", random_ulid()));
    std::fs::create_dir_all(&base).unwrap();
    let stream = Arc::new(crate::services::agent_stream::AgentStreamManager::new());
    let roles = Arc::new(RoleRunner::new(stream, base.join("roles"), 1));
    let rig = Rig::with_max_jobs(Some(roles.clone()));
    let held = roles.clone();
    let (free, wait) = tokio::sync::oneshot::channel::<()>();
    let holder = tokio::spawn(async move {
        let slot = held.hold_every_slot().await;
        let _ = wait.await;
        drop(slot);
    });
    tokio::task::yield_now().await;
    let text = rig.steered("Hi", &answer("done"));
    let caller = CredentialClass::OperatorSession;
    rig.chat.say(say(&text), caller).await.unwrap();
    for _ in 0..500 {
        if rig.chat.is_waiting() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(rig.chat.is_waiting());
    // The limit counts from the slot, not from the message.
    tokio::time::sleep(Duration::from_millis(100)).await;
    free.send(()).unwrap();
    holder.await.unwrap();
    rig.idle().await;
    assert!(!rig.chat.is_waiting());
    assert_eq!(rig.read().messages.last().unwrap().text, "done");
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test]
async fn ts42_an_unsafe_answer_is_never_stored_or_sent_on() {
    let rig = Rig::new();
    let secret = "AKIAABCDEFGHIJKLMNOP";
    let kept = rig.ask(say("Hi"), answer(&format!("Use {secret}"))).await;
    assert_eq!(kept.text, "Use [redacted: AWS access key]");
    let kept = rig
        .ask(say("Hi"), answer(&format!("Patient {FLAGGED}")))
        .await;
    assert!(kept.text.contains("looked like it held patient data"));
    let file = files(&rig.machine.dir.join("diagram-chat"));
    assert!(
        !file
            .values()
            .any(|t| t.contains(secret) || t.contains("1234567"))
    );
    rig.ask(say("Next"), answer("x")).await;
    assert!(!rig.last_prompt().contains(secret) && !rig.last_prompt().contains("1234567"));
}

#[tokio::test]
async fn ts21_proposals_are_judged_apart_and_expire() {
    let mut rig = Rig::new();
    let one = rig.diagram("One", ACTIVITY);
    let two = rig.diagram("Two", ACTIVITY);
    let change = |id: &str, find: &str| json!({"diagramId": id, "edits": [{"find": find, "replace": "Review"}]});
    let reply = json!({"reply": "Three changes", "proposals": [
        change(&one.id, "Assess"),
        change(&two.id, "nowhere"),
        change(&one.id, "Treat"),
        change(&random_ulid(), "Treat"),
        {"new": {"type": "uml", "title": "Fresh", "body": ACTIVITY}},
        {"new": {"type": "uml", "title": "Token", "body": format!("sequenceDiagram\n  A->>B: op_{}", "a1".repeat(32))}},
    ]});
    rig.ask(about("Change it", &one), reply).await;
    let found = rig.proposals();
    let states: Vec<_> = found.iter().map(|p| p.state).collect();
    use ProposalState::{Pending, Refused, Stale};
    assert_eq!(
        states,
        [Pending, Refused, Refused, Refused, Pending, Refused]
    );
    let reasons: Vec<&str> = found.iter().filter_map(|p| p.reason.as_deref()).collect();
    for (reason, part) in
        reasons
            .iter()
            .zip(["not in the diagram", "second change", "not sent", "tokens"])
    {
        assert!(reason.contains(part), "{reason}");
    }
    assert!(!found[0].is_unrequested && found[0].read_revision == Some(one.revision()));
    let body = rig.chat.store.body(&found[0].id).unwrap();
    assert_eq!(body, ACTIVITY.replace("Assess", "Review"));
    assert_eq!(found[0].body_hash, sha256_hex(&body));
    assert!(found[4].is_new && found[4].diagram_id.is_some() && found[4].title == "Fresh");
    // No diagram changed.
    assert_eq!(rig.chat.diagrams.get(&one.id).unwrap(), one);
    assert_eq!(rig.chat.diagrams.ids().unwrap().len(), 2);

    *rig.day.lock().unwrap() = 8;
    rig.restart();
    rig.chat.settle().unwrap();
    assert_eq!(rig.read().proposals[0].state, Stale);
    assert!(rig.chat.store.body(&found[0].id).is_err());
}

/// A rig whose only slot is taken until the sender is used.
async fn rig_without_a_slot() -> (Rig, tokio::sync::oneshot::Sender<()>) {
    let base = std::env::temp_dir().join(format!("sebenza-chat-slot-{}", random_ulid()));
    let stream = Arc::new(crate::services::agent_stream::AgentStreamManager::new());
    let roles = Arc::new(RoleRunner::new(stream, base, 1));
    let rig = Rig::with_max_jobs(Some(roles.clone()));
    let slot = roles.hold_every_slot().await;
    let (free, wait) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = wait.await;
        drop(slot);
    });
    (rig, free)
}

async fn until(is_true: impl Fn() -> bool) {
    for _ in 0..1000 {
        if is_true() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it did not happen");
}

/// Let a managed settings file choose the provider, or no longer.
fn managed_provider(rig: &Rig, url: Option<&str>) {
    let file = rig.machine.dir.join("managed/managed-settings.json");
    let env = url.map_or(json!({}), |url| json!({"ANTHROPIC_BASE_URL": url}));
    std::fs::write(file, json!({"env": env}).to_string()).unwrap();
}

#[tokio::test]
async fn ts26_a_turn_that_waited_is_checked_again_before_it_is_sent() {
    type Change = fn(&Rig, &str);
    let cases: [(&str, GrantEnd, TurnFailure, Change); 3] = [
        (
            "changed",
            GrantEnd::Changed,
            TurnFailure::PermissionEnded,
            |rig, id| {
                let d = rig.chat.diagrams.get(id).unwrap();
                rig.edit(&d, &format!("{ACTIVITY}  a2 --> a1\n"));
            },
        ),
        (
            "seen and restored",
            GrantEnd::Changed,
            TurnFailure::PermissionEnded,
            |rig, id| {
                change_and_restore(rig, id, |rig| {
                    rig.chat.view().unwrap();
                })
            },
        ),
        (
            "provider",
            GrantEnd::Provider,
            TurnFailure::ProviderChanged,
            |rig, _| managed_provider(rig, Some("https://proxy.example")),
        ),
    ];
    for (name, why, failure, change) in cases {
        let (rig, free) = rig_without_a_slot().await;
        let flagged = rig.diagram(FLAGGED, ACTIVITY);
        let provider = rig.chat.host.provider().unwrap();
        let item = Withheld {
            kind: ItemKind::Diagram,
            id: Some(flagged.id.clone()),
            title: String::new(),
            revision: flagged.revision(),
            provider,
        };
        rig.allow(&item).unwrap();
        let text = rig.steered("Hi", &answer("done"));
        let caller = CredentialClass::OperatorSession;
        rig.chat.say(say(&text), caller).await.unwrap();
        until(|| rig.chat.is_waiting()).await;
        change(&rig, &flagged.id);
        free.send(()).unwrap();
        rig.idle().await;
        assert!(rig.recorded("prompt").is_empty(), "{name}: it was sent");
        let read = rig.read();
        let last = read.messages.last().unwrap();
        assert_eq!(last.text, failure.to_string(), "{name}");
        assert_eq!(read.grants[0].ended_why, Some(why), "{name}");
    }
}

#[tokio::test]
async fn ts26_a_provider_seen_only_by_a_refused_turn_or_grant_ends_grants() {
    let caller = CredentialClass::OperatorSession;
    for by_grant in [false, true] {
        let (rig, _) = talked_about(ItemKind::Diagram).await;
        let grant = rig.read().grants[0].clone();
        let ready = rig.chat.host.ready().await.unwrap();
        if by_grant {
            managed_provider(&rig, Some("https://proxy.example"));
            let same = Withheld {
                kind: grant.kind,
                id: grant.item_id.clone(),
                title: String::new(),
                revision: grant.revision.clone(),
                provider: grant.provider.clone(),
            };
            let refused = rig.allow(&same).unwrap_err();
            assert_eq!(refused.code(), ChatError::StaleGrant.code());
        } else {
            let accepted = rig.chat.accept(say("during"), ready, caller).unwrap();
            managed_provider(&rig, Some("https://proxy.example"));
            let stopped = rig.chat.prepare(&accepted).map(|_| ());
            assert_eq!(stopped, Err(TurnFailure::ProviderChanged));
        }
        managed_provider(&rig, None);
        let ended = rig.read().grants[0].ended_why;
        assert_eq!(ended, Some(GrantEnd::Provider), "by grant: {by_grant}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ts26_a_change_that_makes_a_proposal_stale_ends_the_grant() {
    let caller = CredentialClass::OperatorSession;
    let edit = json!({"find": "Assess", "replace": "Review"});
    // While the helper answers, and when the proposal is applied.
    for is_during in [true, false] {
        let (rig, id) = talked_about(ItemKind::Diagram).await;
        let change = json!({"diagramId": id, "edits": [edit.clone()]});
        let reply = json!({"reply": "ok", "proposals": [change]});
        let text = rig.steered("Hi", &reply) + "\nSTUB-MODE: slow";
        let turns = rig.recorded("turn").len();
        rig.chat.say(say(&text), caller).await.unwrap();
        until(|| rig.recorded("turn").len() > turns).await;
        let judge = |rig: &Rig| {
            if is_during {
                while rig.chat.store.try_turn().unwrap().is_none() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                return;
            }
            let p = rig.proposals().pop().unwrap();
            let request = apply::ApplyRequest {
                body_hash: p.body_hash.clone(),
                ..Default::default()
            };
            assert!(rig.chat.apply(&p.id, &request, caller).is_err());
        };
        if !is_during {
            rig.idle().await;
            assert_eq!(rig.proposals()[0].state, ProposalState::Pending);
        }
        tokio::task::block_in_place(|| change_and_restore(&rig, &id, judge));
        assert_eq!(rig.proposals()[0].state, ProposalState::Stale);
        let ended = rig.read().grants[0].ended_why;
        assert_eq!(ended, Some(GrantEnd::Changed), "during: {is_during}");
    }
}

#[tokio::test]
async fn ts28_looking_ends_a_turn_that_nobody_runs() {
    let rig = Rig::new();
    let ready = rig.chat.host.ready().await.unwrap();
    let caller = CredentialClass::OperatorSession;
    let accepted = rig.chat.accept(say("lost"), ready, caller).unwrap();
    assert!(rig.chat.view().unwrap().turn.is_some(), "it still runs");
    drop(accepted);
    let shown = rig.chat.view().unwrap();
    assert!(shown.turn.is_none());
    let last = shown.messages.last().unwrap();
    assert_eq!(last.text, TurnFailure::Interrupted.to_string());
    assert!(rig.read().turn.is_none());
}

#[tokio::test]
async fn ts28_a_message_is_answered_when_its_sender_is_gone() {
    let rig = Rig::new();
    let text = rig.steered("Hi", &answer("done"));
    let caller = CredentialClass::OperatorSession;
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (locked, is_locked) = tokio::sync::oneshot::channel::<()>();
    let chat = rig.chat.clone();
    let holder = std::thread::spawn(move || {
        let held: Result<(), ChatStoreError> = chat.store.locked(|_| {
            locked.send(()).unwrap();
            wait.recv().unwrap();
            Ok(())
        });
        held.unwrap();
    });
    is_locked.await.unwrap();
    // The message is being stored when the page goes away.
    tokio::select! {
        () = until(|| rig.chat.store.try_turn().unwrap().is_none()) => {}
        _ = rig.chat.say(say(&text), caller) => panic!("it was locked"),
    }
    release.send(()).unwrap();
    holder.join().unwrap();
    until(|| !rig.read().messages.is_empty()).await;
    rig.idle().await;
    assert_eq!(rig.read().messages.last().unwrap().text, "done");
}

#[tokio::test]
async fn ts26_the_retry_is_not_sent_once_a_grant_has_ended() {
    for is_changed in [false, true] {
        let (rig, id) = talked_about(ItemKind::Diagram).await;
        let bad = rig.machine.dir.join("bad");
        std::fs::write(&bad, "not a reply").unwrap();
        let good = rig.machine.dir.join("good");
        std::fs::write(&good, answer("REPAIRED").to_string()).unwrap();
        let text = format!(
            "Hi\nSTUB-LOG: {}\nSTUB-REPLY: {}\nSTUB-REPAIR: {}\nSTUB-MODE: slow",
            rig.log().display(),
            bad.display(),
            good.display()
        );
        let before = rig.recorded("turn").len();
        let caller = CredentialClass::OperatorSession;
        rig.chat.say(say(&text), caller).await.unwrap();
        until(|| rig.recorded("turn").len() > before).await;
        if is_changed {
            let d = rig.chat.diagrams.get(&id).unwrap();
            rig.edit(&d, &format!("{ACTIVITY}  a2 --> a1\n"));
        }
        rig.idle().await;
        let sent = rig.recorded("turn").len() - before;
        let last = rig.read().messages.pop().unwrap().text;
        let ended = TurnFailure::PermissionEnded.to_string();
        let expected = if is_changed {
            (1, ended)
        } else {
            (2, "REPAIRED".into())
        };
        assert_eq!((sent, last), expected);
    }
}
