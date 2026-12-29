//! Loopback tests for the remote diagram routes (track
//! `remote_diagram_storage_20261228`), over an in-memory bucket. The rules of
//! locking and saving are tested in `common`'s `remote_diagram_space_tests`.

use crate::inbox_routes::diagram_tests::logs;
use crate::operator_e2e_tests::{Call, Daemon, TOKEN};
use crate::remote_diagram_routes::RemoteSpace;
use crate::server::route_table::{self, Freeze};
use common::adapters::fake_object_store::{FakeObjectStore, Fault, Op};
use common::adapters::remote_object_store::{Privacy, StoreError};
use common::adapters::unlock_journal::{Intent, Outcome, UnlockJournal};
use common::domain::config::{RemoteDiagramsConfig, RemoteDiagramsSetting};
use common::domain::remote_diagram::Space;
use common::util::id::random_ulid;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const ROOT: &str = "/api/remote-diagrams";
const STATUS: &str = "/api/remote-diagrams/status";
const COPIES: &str = "/api/remote-diagrams/copies";
const UNKNOWN: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
const SECRET: &str = "sk-TEST-0000000000000000000000";
const PREFIX: &str = "team-prefix";
const TOKEN_HEADER: &str = "X-Sebenza-Lock-Token";
const SPACE_HEADER: &str = "X-Sebenza-Remote-Space";

fn at(id: &str) -> String {
    format!("{ROOT}/{id}")
}

fn lock_path(id: &str) -> String {
    format!("{ROOT}/{id}/lock")
}

fn unlock_path(id: &str) -> String {
    format!("{ROOT}/{id}/force-unlock")
}

fn delete_path(id: &str, revision: &str) -> String {
    format!("{ROOT}/{id}?expectedRevision={revision}")
}

fn space(bucket: &str) -> Space {
    Space {
        bucket: bucket.into(),
        prefix: PREFIX.into(),
    }
}

fn setting(bucket: &str) -> RemoteDiagramsSetting {
    RemoteDiagramsSetting::Configured(RemoteDiagramsConfig {
        space: space(bucket),
        display_name: "Alex".into(),
    })
}

fn uml(title: &str) -> Value {
    json!({
        "type": "uml", "title": title, "description": "How parcels move",
        "tags": ["dispatch"], "body": "flowchart LR\n  a[Parcel] --> b[Van]\n",
    })
}

/// `body` with more or replaced members.
fn with(mut body: Value, extra: Value) -> Value {
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("no {key}: {v}"))
}

fn refusal(reply: &(u16, Value)) -> (u16, &str) {
    (reply.0, reply.1["code"].as_str().unwrap_or(""))
}

/// A daemon with a remote space, signed in to as the operator.
struct Remote {
    d: Daemon,
    store: Arc<FakeObjectStore>,
    space: Arc<RemoteSpace>,
    op: String,
    /// The space tag sent when creating.
    tag: String,
}

impl Remote {
    async fn start() -> Remote {
        Self::over(Arc::new(FakeObjectStore::new()), "team-bucket").await
    }

    async fn over(store: Arc<FakeObjectStore>, bucket: &str) -> Remote {
        Self::with_patience(store, bucket, Duration::from_secs(10)).await
    }

    async fn with_patience(
        store: Arc<FakeObjectStore>,
        bucket: &str,
        patience: Duration,
    ) -> Remote {
        let mut d = Daemon::start().await;
        let (objects, journal) = (store.clone(), journal(&d));
        let remote = RemoteSpace::new(setting(bucket), move |_| objects, journal);
        let remote = Arc::new(remote.with_patience(patience));
        serve(&mut d, remote.clone()).await;
        let op = d.operator_token().await;
        let tag = space(bucket).tag();
        Remote {
            d,
            store,
            space: remote,
            op,
            tag,
        }
    }

    fn request<'a>(&self, method: &'a str, path: &str, body: Value) -> Call<'a> {
        let mut c = self.d.spa(method, path, &self.op);
        c.body = (!body.is_null()).then_some(body);
        c.extra = vec![(SPACE_HEADER, self.tag.clone())];
        c
    }

    async fn call(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        self.d.send(self.request(method, path, body)).await
    }

    /// A call that sends `token` as the lock token.
    async fn holding(&self, token: &str, method: &str, path: &str, body: Value) -> (u16, Value) {
        let mut c = self.request(method, path, body);
        c.extra.push((TOKEN_HEADER, token.to_string()));
        self.d.send(c).await
    }

    async fn get(&self, path: &str) -> Value {
        let (code, v) = self.d.send(self.d.spa("GET", path, "")).await;
        assert_eq!(code, 200, "{v}");
        v
    }

    async fn create(&self, title: &str) -> Value {
        let (code, v) = self.call("POST", ROOT, uml(title)).await;
        assert_eq!(code, 201, "{v}");
        v
    }

    async fn lock(&self, id: &str) -> String {
        let (code, v) = self.call("POST", &lock_path(id), Value::Null).await;
        assert_eq!(code, 200, "{v}");
        text(&v, "token").to_string()
    }

    async fn local(&self, title: &str) -> Value {
        let (code, v) = self.call("POST", "/api/diagrams", uml(title)).await;
        assert_eq!(code, 201, "{v}");
        v
    }

    fn object(&self, id: &str) -> (common::domain::remote_diagram::Metadata, Vec<u8>) {
        let name = space("").object_name(id);
        let (info, bytes) = self.store.object(&name).expect("the object exists");
        (info.metadata, bytes)
    }

    /// Every audited remote change: action, id, credential and refusal.
    fn audited(&self) -> Vec<(&'static str, String, String, &'static str)> {
        let all = self.d.audit.all().into_iter();
        all.filter(|r| r.action.starts_with("remote_diagram."))
            .map(|r| {
                let caller = r.caller.unwrap_or_default();
                (r.action, r.draft_id, caller, r.refusal.unwrap_or(""))
            })
            .collect()
    }
}

fn journal(d: &Daemon) -> UnlockJournal {
    UnlockJournal::new(d.base.join("remote").join("journal.jsonl"))
}

/// Serve `d` again on a new port, with `remote` as `main` adds it.
async fn serve(d: &mut Daemon, remote: Arc<RemoteSpace>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    d.port = listener.local_addr().unwrap().port();
    let app = crate::server::build_router(d.state.clone()).layer(axum::Extension(remote));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
}

/// Every route that changes something, for diagram `id`.
fn changes(id: &str) -> Vec<(&'static str, String, Value, &'static str)> {
    let lock_id = json!({"lockId": UNKNOWN});
    let replaced = with(uml("Other"), json!({"expectedRevision": "x"}));
    vec![
        ("POST", ROOT.into(), uml("New"), "remote_diagram.create"),
        (
            "POST",
            COPIES.into(),
            json!({"id": id}),
            "remote_diagram.copy",
        ),
        ("PUT", at(id), replaced, "remote_diagram.update"),
        (
            "DELETE",
            delete_path(id, "x"),
            Value::Null,
            "remote_diagram.delete",
        ),
        ("POST", lock_path(id), Value::Null, "remote_diagram.lock"),
        (
            "DELETE",
            lock_path(id),
            Value::Null,
            "remote_diagram.release",
        ),
        (
            "POST",
            unlock_path(id),
            lock_id,
            "remote_diagram.force_unlock",
        ),
    ]
}

/// Files of the local diagram folder with their bytes.
fn local_files(d: &Daemon) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<_> = std::fs::read_dir(d.base.join("diagrams"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
        .map(|(name, path)| (name, std::fs::read(path).unwrap()))
        .collect();
    out.sort();
    out
}

#[tokio::test]
async fn ts01_status_names_the_bucket_and_space_but_not_the_prefix() {
    let r = Remote::start().await;
    let v = r.get(STATUS).await;
    let expected = json!({
        "configured": true, "enabled": true, "bucket": "team-bucket", "space": r.tag,
    });
    assert_eq!(v, expected);

    let problems = [
        (Ok(Privacy::NotEnforced), "remote_bucket_not_private"),
        (Err(StoreError::Unavailable), "remote_unavailable"),
        (Err(StoreError::Denied), "remote_privacy_unverified"),
        (Err(StoreError::SignedOut), "remote_access_denied"),
    ];
    for (privacy, reason) in problems {
        r.store.set_privacy(privacy);
        let v = r.get(STATUS).await;
        assert_eq!(
            (&v["configured"], &v["enabled"]),
            (&json!(true), &json!(false))
        );
        assert_eq!(text(&v, "reason"), reason);
        assert!(!text(&v, "message").is_empty());
        assert!(!v.to_string().contains(PREFIX));
    }
    assert_eq!(r.store.writes(), 0);
}

#[tokio::test]
async fn ts02_ts04_without_a_usable_bucket_nothing_is_contacted() {
    let invalid = RemoteDiagramsSetting::Invalid("remoteDiagrams.bucket is not valid".into());
    for (setting, configured) in [
        (RemoteDiagramsSetting::NotConfigured, false),
        (invalid, true),
    ] {
        let mut d = Daemon::start().await;
        let factory = |_: &Space| panic!("a client was built");
        let remote = Arc::new(RemoteSpace::new(setting, factory, journal(&d)));
        serve(&mut d, remote.clone()).await;
        remote.reconcile().await;
        assert_off(&d, configured).await;
    }
}

#[tokio::test]
async fn a_router_without_a_remote_space_has_none_configured() {
    assert_off(&Daemon::start().await, false).await;
}

/// Every remote route says there is no space, and local diagrams work.
async fn assert_off(d: &Daemon, configured: bool) {
    let (code, v) = d.send(d.spa("GET", STATUS, "")).await;
    assert_eq!((code, &v["enabled"]), (200, &json!(false)));
    assert_eq!(v["configured"], configured);
    assert_eq!(text(&v, "reason"), "remote_not_configured");
    assert_eq!(
        text(&v, "message").contains("bucket is not valid"),
        configured
    );
    let op = d.operator_token().await;
    let reads = [
        ("GET", ROOT.to_string(), Value::Null),
        ("GET", at(UNKNOWN), Value::Null),
    ];
    let writes = changes(UNKNOWN).into_iter().map(|(m, p, b, _)| (m, p, b));
    for (method, path, body) in reads.into_iter().chain(writes) {
        let mut c = d.spa(method, &path, &op);
        c.body = (!body.is_null()).then_some(body);
        let reply = d.send(c).await;
        assert_eq!(
            refusal(&reply),
            (409, "remote_not_configured"),
            "{method} {path}"
        );
    }
    assert_eq!(d.send(d.spa("GET", "/api/diagrams", "")).await.0, 200);
}

#[tokio::test]
async fn ts09_a_viewer_sees_the_diagram_and_who_holds_it() {
    let r = Remote::start().await;
    let made = r.create("Dispatch").await;
    let id = text(&made, "id");
    assert_eq!(made["lockState"], "unlocked");
    let (_, acquired) = r.call("POST", &lock_path(id), Value::Null).await;
    let hash = r.object(id).0.into_values().find(|v| v.len() == 64);
    let hash = hash.expect("a token hash is stored");
    let open = r.get(&at(id)).await;
    let listing = r.get(ROOT).await;
    assert_eq!(open["body"], made["body"]);
    assert_eq!(listing["truncated"], false);
    assert!(listing["entries"][0].get("body").is_none());
    for shown in [&open, &listing["entries"][0]] {
        assert_eq!(shown["lockState"], "locked");
        assert_eq!(shown["lockId"], acquired["lockId"]);
        assert!(text(shown, "lockHolder").starts_with("Alex"));
        assert!(!text(shown, "lockStartedAt").is_empty());
        assert!(!text(shown, "lockVersion").is_empty());
        let sent = shown.to_string();
        assert!(!sent.contains(text(&acquired, "token")) && !sent.contains(&hash));
    }
    let second = r.call("POST", &lock_path(id), Value::Null).await;
    assert_eq!(refusal(&second), (409, "diagram_locked"));
    assert_eq!(second.1["lockHolder"], open["lockHolder"]);
    assert_eq!(second.1["lockId"], open["lockId"]);
}

#[tokio::test]
async fn ts11_an_unusable_object_is_never_reported_as_absent() {
    let r = Remote::start().await;
    let made = r.create("Dispatch").await;
    let id = text(&made, "id");
    let token = r.lock(id).await;
    let name = space("").object_name(id);
    let metadata = r.object(id).0;
    r.store.put_directly(&name, b"not JSON", metadata);
    let before = r.object(id);
    let revision = text(&made, "revision");
    let body = with(uml("Other"), json!({"expectedRevision": revision}));
    let (path, delete) = (at(id), delete_path(id, revision));
    let replies = [
        r.call("GET", &path, Value::Null).await,
        r.holding(&token, "PUT", &path, body).await,
        r.holding(&token, "DELETE", &delete, Value::Null).await,
    ];
    for reply in &replies {
        assert_eq!(refusal(reply), (422, "diagram_unusable"), "{}", reply.1);
    }
    assert_eq!(r.object(id), before);
    let listing = r.get(ROOT).await;
    assert_eq!(listing["unreadable"][0]["id"], id);
}

#[tokio::test]
async fn ts11_a_diagram_with_a_doctype_or_a_newer_format_is_refused() {
    let r = Remote::start().await;
    let bpmn = include_str!("../../common/tests/fixtures/bpmn/minimal.bpmn");
    let made = r.call(
        "POST",
        ROOT,
        with(uml("Flow"), json!({"type": "diagram", "body": bpmn})),
    );
    let made = made.await.1;
    let id = text(&made, "id");
    let name = space("").object_name(id);
    let (metadata, bytes) = r.object(id);
    let mut file: Value = serde_json::from_slice(&bytes).unwrap();
    let doctype = "?>\n<!DOCTYPE x [<!ENTITY e \"boom\">]>";
    file["body"] = bpmn.replacen("?>", doctype, 1).into();
    r.store
        .put_directly(&name, file.to_string().as_bytes(), metadata.clone());
    let open = r.call("GET", &at(id), Value::Null).await;
    assert_eq!(refusal(&open), (422, "diagram_unusable"));

    let mut newer = metadata;
    newer.insert("sebenza-format".into(), "99".into());
    r.store.put_directly(&name, &bytes, newer);
    let before = r.object(id);
    let lock = r.call("POST", &lock_path(id), Value::Null).await;
    let body = json!({"lockId": UNKNOWN});
    let unlock = r.call("POST", &unlock_path(id), body).await;
    for reply in [lock, unlock] {
        assert_eq!(refusal(&reply), (422, "diagram_unusable"), "{}", reply.1);
    }
    assert_eq!(r.object(id), before);
}

#[tokio::test]
async fn ts14_a_failing_bucket_leaves_local_diagrams_alone() {
    let r = Remote::start().await;
    r.local("Local").await;
    let cases = [
        (StoreError::Denied, 502, "remote_access_denied"),
        (StoreError::SignedOut, 502, "remote_access_denied"),
        (StoreError::Unavailable, 503, "remote_unavailable"),
    ];
    for (error, status, code) in cases {
        r.store.fail(Op::List, 0, Fault::Error(error));
        let reply = r.call("GET", ROOT, Value::Null).await;
        assert_eq!(refusal(&reply), (status, code));
        let local = r.get("/api/diagrams").await;
        assert_eq!(local["entries"].as_array().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn ts17_bad_input_is_refused_as_it_is_locally() {
    let r = Remote::start().await;
    let xml = "<not-bpmn/>";
    let bodies = [
        with(uml("Big"), json!({"body": "x".repeat(300 * 1024)})),
        with(uml("Bad"), json!({"type": "diagram", "body": xml})),
        with(uml("Secret"), json!({"description": SECRET})),
        with(uml(""), json!({})),
        with(uml("Odd"), json!({"unknown": true})),
        json!({"type": "uml"}),
    ];
    for body in bodies {
        let local = r.call("POST", "/api/diagrams", body.clone()).await;
        let remote = r.call("POST", ROOT, body).await;
        assert!(local.0 >= 400, "{}", local.1);
        assert_eq!(remote, local);
    }
    assert!(r.store.names().is_empty());
    assert_eq!(r.store.writes(), 0);
}

#[tokio::test]
async fn ts17_a_full_space_takes_no_more() {
    let r = Remote::start().await;
    for _ in 0..common::adapters::diagram_space_store::MAX_DIAGRAMS {
        let name = space("").object_name(&random_ulid());
        r.store.put_directly(&name, b"{}", Default::default());
    }
    let reply = r.call("POST", ROOT, uml("One more")).await;
    assert_eq!(refusal(&reply), (409, "space_full"));
    assert_eq!(r.store.writes(), 0);
}

#[tokio::test]
async fn ts20_ts60_a_copy_is_new_and_unlocked_and_leaves_the_original() {
    let r = Remote::start().await;
    let local = r.local("Dispatch").await;
    let before = local_files(&r.d);
    let (code, copy) = r.call("POST", COPIES, json!({"id": local["id"]})).await;
    assert_eq!(code, 201, "{copy}");
    assert_ne!(copy["id"], local["id"]);
    assert_eq!(copy["lockState"], "unlocked");
    for field in ["type", "title", "description", "tags", "body"] {
        assert_eq!(copy[field], local[field], "{field}");
    }
    assert_eq!(local_files(&r.d), before);

    let absent = r.call("POST", COPIES, json!({"id": UNKNOWN})).await;
    assert_eq!(refusal(&absent), (404, "diagram_not_found"));
    let malformed = r.call("POST", COPIES, json!({"id": "../x"})).await;
    assert_eq!(refusal(&malformed), (400, "bad_request"));
    assert_eq!(r.store.names().len(), 1);
}

#[tokio::test]
async fn ts60_the_ten_routes_are_open_and_none_writes_settings() {
    let mut found: Vec<_> = route_table::specs()
        .into_iter()
        .filter(|s| s.path.starts_with(ROOT))
        .inspect(|s| assert_eq!(s.freeze, Freeze::Open))
        .map(|s| format!("{} {}", s.method, s.path.trim_start_matches(ROOT)))
        .collect();
    found.sort();
    let expected = [
        "DELETE /{id}",
        "DELETE /{id}/lock",
        "GET ",
        "GET /status",
        "GET /{id}",
        "POST ",
        "POST /copies",
        "POST /{id}/force-unlock",
        "POST /{id}/lock",
        "PUT /{id}",
    ];
    assert_eq!(found, expected);
}

#[tokio::test]
async fn ts22_one_lock_covers_several_saves_until_it_is_released() {
    let r = Remote::start().await;
    let made = r.create("Dispatch").await;
    let id = text(&made, "id");
    let token = r.lock(id).await;
    let mut revision = text(&made, "revision").to_string();
    for title in ["One", "Two"] {
        let body = with(uml(title), json!({"expectedRevision": revision}));
        let (code, saved) = r.holding(&token, "PUT", &at(id), body).await;
        assert_eq!((code, text(&saved, "title")), (200, title), "{saved}");
        assert_eq!(saved["lockState"], "locked");
        revision = text(&saved, "revision").to_string();
    }
    let released = r
        .holding(&token, "DELETE", &lock_path(id), Value::Null)
        .await;
    assert_eq!(released.0, 204, "{}", released.1);
    assert_eq!(r.get(&at(id)).await["lockState"], "unlocked");
    r.lock(id).await;
}

#[tokio::test]
async fn ts26_a_change_needs_the_current_token_and_revision() {
    let r = Remote::start().await;
    let made = r.create("Dispatch").await;
    let id = text(&made, "id");
    let token = r.lock(id).await;
    let wrong = format!("{}.{}", r.tag, "0".repeat(64));
    let revision = text(&made, "revision");
    let before = r.object(id);
    let save = |revision: &str| with(uml("Other"), json!({"expectedRevision": revision}));
    let (path, delete, lock) = (at(id), delete_path(id, revision), lock_path(id));
    for (method, path, body) in [
        ("PUT", &path, save(revision)),
        ("DELETE", &delete, Value::Null),
        ("DELETE", &lock, Value::Null),
    ] {
        let none = r.call(method, path, body.clone()).await;
        assert_eq!(refusal(&none), (409, "lock_required"), "{method} {path}");
        let lost = r.holding(&wrong, method, path, body).await;
        assert_eq!(refusal(&lost), (409, "lock_lost"), "{method} {path}");
    }
    let stale = r.holding(&token, "PUT", &path, save("old")).await;
    assert_eq!(refusal(&stale), (409, "stale_revision"));
    assert_eq!(stale.1["current"]["revision"], revision);
    let retyped = with(save(revision), json!({"type": "diagram"}));
    let retyped = r.holding(&token, "PUT", &path, retyped).await;
    assert_eq!(refusal(&retyped), (422, "invalid_diagram"));
    let no_revision = r.holding(&token, "DELETE", &path, Value::Null).await;
    assert_eq!(refusal(&no_revision), (400, "bad_request"));
    assert_eq!(r.object(id), before);
}

#[tokio::test]
async fn ts29_a_force_unlock_ends_the_former_holders_edit() {
    let r = Remote::start().await;
    let made = r.create("Dispatch").await;
    let id = text(&made, "id");
    let token = r.lock(id).await;
    let shown = r.get(&at(id)).await;
    let path = unlock_path(id);
    for body in [
        json!({}),
        json!({"lockId": shown["lockId"], "lockVersion": shown["lockVersion"]}),
        json!({"lockVersion": "newest"}),
    ] {
        let reply = r.call("POST", &path, body).await;
        assert_eq!(refusal(&reply), (400, "bad_request"));
    }
    let other = r.call("POST", &path, json!({"lockId": UNKNOWN})).await;
    assert_eq!(refusal(&other), (409, "lock_changed"));
    let (code, v) = r
        .call("POST", &path, json!({"lockId": shown["lockId"]}))
        .await;
    assert_eq!(code, 200, "{v}");
    let outcome = journal(&r.d).outcome(text(&v, "operationId")).unwrap();
    assert_eq!(outcome, Some(Outcome::Committed));

    let before = r.object(id);
    let body = with(uml("Late"), json!({"expectedRevision": made["revision"]}));
    let late = r.holding(&token, "PUT", &at(id), body).await;
    assert_eq!(refusal(&late), (409, "lock_lost"));
    assert_eq!(r.object(id), before);
}

#[tokio::test]
async fn ts38_a_change_needs_the_operator() {
    let r = Remote::start().await;
    let bearers = [
        ("", 401, "bad_token"),
        ("guess", 401, "bad_token"),
        (TOKEN, 403, "operator_required"),
    ];
    for (bearer, status, refused) in bearers {
        for (method, path, body, action) in changes(UNKNOWN) {
            let mut c = r.request(method, &path, body);
            c.bearer = Some(bearer.to_string());
            assert_eq!(r.d.send(c).await.0, status, "{method} {path}");
            let last = r.d.audit.all().pop().unwrap();
            assert_eq!((last.action, last.refusal), (action, Some(refused)));
        }
    }
    assert!(r.store.calls().is_empty());
}

#[tokio::test]
async fn ts39_a_foreign_host_or_origin_is_refused_and_audited() {
    let r = Remote::start().await;
    let reads = [ROOT.to_string(), STATUS.to_string(), at(UNKNOWN)]
        .map(|path| ("GET", path, Value::Null, "remote_diagram.read"));
    for (method, path, body, action) in reads.into_iter().chain(changes(UNKNOWN)) {
        let mut origin = r.request(method, &path, body.clone());
        origin.origin = Some("http://evil.test".into());
        let mut host = r.request(method, &path, body);
        host.host = Some("evil.test".into());
        host.origin = Some("http://evil.test".into());
        for c in [origin, host] {
            let seen = r.audited().len();
            assert_eq!(r.d.send(c).await.0, 403, "{method} {path}");
            let audited = r.audited().split_off(seen);
            assert_eq!(audited.len(), 1);
            assert_eq!((audited[0].0, audited[0].3), (action, "foreign_origin"));
        }
    }
    assert!(r.store.calls().is_empty());
}

#[tokio::test]
async fn ts50_ts73_a_deleted_diagram_is_gone_and_stays_gone() {
    let r = Remote::start().await;
    let made = r.create("Dispatch").await;
    let (id, revision) = (text(&made, "id"), text(&made, "revision"));
    let token = r.lock(id).await;
    let path = delete_path(id, revision);
    let reply = r.holding(&token, "DELETE", &path, Value::Null).await;
    assert_eq!(reply, (200, json!({"result": "deleted"})));
    assert!(r.store.names().is_empty());

    let writes = r.store.writes();
    let body = with(uml("Late"), json!({"expectedRevision": revision}));
    let save = r.holding(&token, "PUT", &at(id), body).await;
    let delete = r.holding(&token, "DELETE", &path, Value::Null).await;
    for reply in [save, delete] {
        assert_eq!(refusal(&reply), (404, "diagram_not_found"));
    }
    assert!(r.store.names().is_empty());
    assert_eq!(r.store.writes(), writes);
}

#[tokio::test]
async fn ts72_a_restart_settles_a_force_unlock_that_was_left_open() {
    let r = Remote::start().await;
    r.space.reconcile().await;
    assert!(r.store.calls().is_empty(), "nothing was pending");

    let made = r.create("Dispatch").await;
    let id = text(&made, "id");
    r.lock(id).await;
    let shown = r.get(&at(id)).await;
    let operation_id = random_ulid();
    let version: common::domain::remote_diagram::Version =
        text(&shown, "lockVersion").parse().unwrap();
    let intent = Intent {
        operation_id: operation_id.clone(),
        ts: "2026-12-28T10:00:00Z".into(),
        bucket: "team-bucket".into(),
        prefix: PREFIX.into(),
        diagram_id: id.into(),
        confirmed_lock_id: Some(text(&shown, "lockId").into()),
        generation: version.generation,
        metageneration: version.metageneration,
        previous_holder: "unknown".into(),
        actor: "operator".into(),
    };
    journal(&r.d).append_intent(&intent).unwrap();
    // The write landed, but the daemon stopped before it could say so.
    r.store.edit_directly(&space("").object_name(id), |o| {
        o.metadata = common::domain::remote_diagram::with_force_unlock(&o.metadata, &operation_id);
    });
    let writes = r.store.writes();
    r.space.reconcile().await;
    let outcome = journal(&r.d).outcome(&operation_id).unwrap();
    assert_eq!(outcome, Some(Outcome::Committed));
    assert_eq!(r.store.writes(), writes, "it only reads");
}

#[tokio::test]
async fn ts76_each_change_is_audited_once_and_a_guess_is_marked() {
    let r = Remote::start().await;
    let made = r.create("Dispatch").await;
    let (id, revision) = (text(&made, "id"), text(&made, "revision"));
    let local = r.local("Local").await;
    let copy = r.call("POST", COPIES, json!({"id": local["id"]})).await.1;
    let token = r.lock(id).await;
    let body = with(uml("Dispatch"), json!({"expectedRevision": revision}));
    r.holding(&token, "PUT", &at(id), body).await;
    r.holding(&token, "DELETE", &lock_path(id), Value::Null)
        .await;
    r.lock(id).await;
    let shown = r.get(&at(id)).await;
    r.call("POST", &unlock_path(id), json!({"lockId": shown["lockId"]}))
        .await;
    let token = r.lock(id).await;
    r.store.fail(Op::Delete, 0, Fault::LostAfterApplying);
    let path = delete_path(id, text(&shown, "revision"));
    let reply = r.holding(&token, "DELETE", &path, Value::Null).await;
    assert_eq!(reply, (200, json!({"result": "gone"})));

    let expected = [
        ("remote_diagram.create", id, ""),
        ("remote_diagram.copy", text(&copy, "id"), ""),
        ("remote_diagram.lock", id, ""),
        ("remote_diagram.update", id, ""),
        ("remote_diagram.release", id, ""),
        ("remote_diagram.lock", id, ""),
        ("remote_diagram.force_unlock", id, ""),
        ("remote_diagram.lock", id, ""),
        ("remote_diagram.delete", id, "unconfirmed"),
    ];
    let audited = r.audited();
    let seen: Vec<_> = audited.iter().map(|a| (a.0, a.1.as_str(), a.3)).collect();
    assert_eq!(seen, expected);
    assert!(
        audited.iter().all(|a| a.2.starts_with("operator")),
        "{audited:?}"
    );
}

#[tokio::test]
async fn ts76_kept_sensitive_text_is_logged_without_the_text() {
    let logs = logs();
    let r = Remote::start().await;
    let body = with(uml("Keys"), json!({"description": SECRET}));
    let refused = r.call("POST", ROOT, body.clone()).await;
    assert_eq!(refusal(&refused), (422, "sensitive_content"));
    let kept = with(body, json!({"confirmSensitive": true}));
    let (code, made) = r.call("POST", ROOT, kept).await;
    assert_eq!(code, 201, "{made}");
    let written = String::from_utf8_lossy(&logs.lock().unwrap()).to_string();
    let line = written
        .lines()
        .find(|l| l.contains("confirmed sensitive remote diagram") && l.contains(text(&made, "id")))
        .expect("the confirmation is logged");
    assert!(line.contains("description") && !line.contains(SECRET));
}

#[tokio::test]
async fn ts58_a_lock_token_is_sent_once_and_written_nowhere() {
    let logs = logs();
    let r = Remote::start().await;
    let made = r.create("Dispatch").await;
    let (id, revision) = (text(&made, "id"), text(&made, "revision"));
    let token = r.lock(id).await;
    let secret = token.split_once('.').unwrap().1;
    let mut replies = vec![
        r.call("GET", &at(id), Value::Null).await.1,
        r.call("GET", ROOT, Value::Null).await.1,
        r.call("GET", STATUS, Value::Null).await.1,
        r.call("POST", &lock_path(id), Value::Null).await.1,
    ];
    let body = with(uml("One"), json!({"expectedRevision": revision}));
    replies.push(r.holding(&token, "PUT", &at(id), body.clone()).await.1);
    r.store
        .fail(Op::Replace, 0, Fault::Error(StoreError::Unavailable));
    replies.push(r.holding(&token, "PUT", &at(id), body).await.1);
    let shown = r.get(&at(id)).await;
    let lock_id = json!({"lockId": shown["lockId"]});
    replies.push(r.call("POST", &unlock_path(id), lock_id).await.1);
    replies.push(
        r.holding(&token, "DELETE", &lock_path(id), Value::Null)
            .await
            .1,
    );

    let journal = std::fs::read(r.d.base.join("remote").join("journal.jsonl")).unwrap();
    let (metadata, bytes) = r.object(id);
    let places = [
        ("replies", format!("{replies:?}")),
        ("audit", format!("{:?}", r.d.audit.all())),
        (
            "logs",
            String::from_utf8_lossy(&logs.lock().unwrap()).to_string(),
        ),
        ("journal", String::from_utf8_lossy(&journal).to_string()),
        (
            "object",
            format!("{metadata:?} {}", String::from_utf8_lossy(&bytes)),
        ),
    ];
    for (place, written) in places {
        assert!(!written.contains(secret), "the token is in the {place}");
    }
}

#[tokio::test]
async fn ts79_a_token_from_another_bucket_changes_nothing() {
    let old = Remote::start().await;
    let made = old.create("Dispatch").await;
    let id = text(&made, "id");
    let token = old.lock(id).await;
    let new = Remote::over(Arc::new(FakeObjectStore::new()), "other-bucket").await;
    let body = with(uml("Late"), json!({"expectedRevision": made["revision"]}));
    let late = new.holding(&token, "PUT", &at(id), body).await;
    assert_eq!(refusal(&late), (409, "lock_lost"));
    assert!(new.store.names().is_empty());
    assert_eq!(new.store.writes(), 0);
}

#[tokio::test]
async fn ts83_a_new_diagram_goes_only_where_the_user_was_told() {
    let r = Remote::start().await;
    let local = r.local("Dispatch").await;
    for (path, body) in [(ROOT, uml("New")), (COPIES, json!({"id": local["id"]}))] {
        let mut moved = r.request("POST", path, body.clone());
        moved.extra = vec![(SPACE_HEADER, space("other-bucket").tag())];
        let reply = r.d.send(moved).await;
        assert_eq!(refusal(&reply), (409, "remote_space_changed"));
        let mut unsaid = r.request("POST", path, body);
        unsaid.extra.clear();
        assert_eq!(refusal(&r.d.send(unsaid).await), (400, "bad_request"));
    }
    assert!(r.store.calls().is_empty());
}

#[tokio::test]
async fn ts82_a_slow_bucket_holds_up_only_remote_diagrams() {
    let store = Arc::new(FakeObjectStore::new());
    let r = Remote::with_patience(store, "team-bucket", Duration::from_millis(100)).await;
    let made = r.create("Dispatch").await;
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Arc::new(std::sync::Mutex::new(held));
    let entered = Arc::new(AtomicUsize::new(0));
    for _ in 0..5 {
        let (held, entered) = (held.clone(), entered.clone());
        r.store.before(Op::Read, 0, move || {
            entered.fetch_add(1, Ordering::SeqCst);
            // Ends when the test drops the sender.
            let _ = held.lock().unwrap().recv();
        });
    }
    let path = at(text(&made, "id"));
    let opens = futures_util::future::join_all((0..6).map(|_| r.call("GET", &path, Value::Null)));
    let others = async {
        while entered.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(r.call("GET", "/api/diagrams", Value::Null).await.0, 200);
        tokio::time::sleep(Duration::from_millis(400)).await;
        drop(release);
    };
    let (replies, ()) = tokio::join!(opens, others);
    let turned_away = replies.iter().filter(|r| r.0 != 200).collect::<Vec<_>>();
    assert_eq!(turned_away.len(), 2, "{replies:?}");
    for reply in turned_away {
        assert_eq!(refusal(reply), (503, "remote_unavailable"));
    }
    assert_eq!(
        r.call("GET", &path, Value::Null).await.0,
        200,
        "places are given back"
    );
}
