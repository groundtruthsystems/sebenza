//! What the adapter sends to Google and how it reads the answers: TS-15 and
//! TS-65 to TS-68. The library's own stub answers metadata calls and a
//! loopback server answers uploads and downloads. Nothing here contacts
//! Google or reads a credential.

use super::*;
use google_cloud_auth::credentials::anonymous;
use google_cloud_gax::error::CredentialsError;
use google_cloud_gax::error::rpc::Status;
use google_cloud_gax::options::RequestOptions;
use google_cloud_gax::response::Response;
use google_cloud_gax::retry_policy::{AlwaysRetry, RetryPolicyExt};
use google_cloud_storage::model::bucket::IamConfig;
use google_cloud_storage::model::*;
use google_cloud_storage::{Result as GoogleResult, stub};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::runtime::Runtime;

const NAME: &str = "team/diagrams/01K0000000000000000000000A.json";
const BUCKET: &str = "projects/_/buckets/synthetic-bucket";
const AT: Version = Version {
    generation: 7,
    metageneration: 3,
};
/// Stands for text Google puts in its errors.
const PROVIDER_TEXT: &str = "SENTINEL-account@synthetic.invalid";

fn meta(value: &str) -> Metadata {
    Metadata::from([("sebenza-save-id".to_string(), value.to_string())])
}

fn object(metadata: &Metadata) -> Object {
    Object::new()
        .set_name(NAME)
        .set_generation(8)
        .set_metageneration(1)
        .set_size(9)
        .set_metadata(metadata)
}

/// A metadata call as the library was asked to make it.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
enum Request {
    Bucket(GetBucketRequest),
    List(ListObjectsRequest),
    Get(GetObjectRequest),
    Update(UpdateObjectRequest),
    Delete(DeleteObjectRequest),
}

/// The answer to one metadata call.
#[allow(clippy::large_enum_variant)]
enum Answer {
    Bucket(Bucket),
    Page(ListObjectsResponse),
    Object(Object),
    Done,
    Fails(Error),
    Never,
}

/// Google's metadata service: answers in order and keeps what it was asked.
#[derive(Clone, Default)]
struct Control {
    answers: Arc<Mutex<VecDeque<Answer>>>,
    asked: Arc<Mutex<Vec<(Request, RequestOptions)>>>,
}

impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Control")
    }
}

impl Control {
    async fn answer(&self, request: Request, options: RequestOptions) -> GoogleResult<Answer> {
        self.asked.lock().unwrap().push((request, options));
        let answer = self.answers.lock().unwrap().pop_front();
        match answer.expect("an unexpected call") {
            Answer::Fails(e) => Err(e),
            Answer::Never => std::future::pending().await,
            answer => Ok(answer),
        }
    }
}

impl stub::StorageControl for Control {
    async fn get_bucket(
        &self,
        req: GetBucketRequest,
        options: RequestOptions,
    ) -> GoogleResult<Response<Bucket>> {
        match self.answer(Request::Bucket(req), options).await? {
            Answer::Bucket(bucket) => Ok(Response::from(bucket)),
            _ => panic!("scripted for another call"),
        }
    }

    async fn list_objects(
        &self,
        req: ListObjectsRequest,
        options: RequestOptions,
    ) -> GoogleResult<Response<ListObjectsResponse>> {
        match self.answer(Request::List(req), options).await? {
            Answer::Page(page) => Ok(Response::from(page)),
            _ => panic!("scripted for another call"),
        }
    }

    async fn get_object(
        &self,
        req: GetObjectRequest,
        options: RequestOptions,
    ) -> GoogleResult<Response<Object>> {
        match self.answer(Request::Get(req), options).await? {
            Answer::Object(object) => Ok(Response::from(object)),
            _ => panic!("scripted for another call"),
        }
    }

    async fn update_object(
        &self,
        req: UpdateObjectRequest,
        options: RequestOptions,
    ) -> GoogleResult<Response<Object>> {
        match self.answer(Request::Update(req), options).await? {
            Answer::Object(object) => Ok(Response::from(object)),
            _ => panic!("scripted for another call"),
        }
    }

    async fn delete_object(
        &self,
        req: DeleteObjectRequest,
        options: RequestOptions,
    ) -> GoogleResult<Response<()>> {
        match self.answer(Request::Delete(req), options).await? {
            Answer::Done => Ok(Response::from(())),
            _ => panic!("scripted for another call"),
        }
    }
}

/// Answers every HTTP request alike and keeps the requests.
struct Server {
    endpoint: String,
    seen: Arc<Mutex<Vec<String>>>,
}

/// What the server does with a request once it has read it.
#[derive(Clone)]
enum Reply {
    Sends(Vec<u8>),
    /// Sends this much, then keeps the connection open.
    Stalls(Vec<u8>),
}

impl Server {
    fn start(reply: Reply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let requests = seen.clone();
        std::thread::spawn(move || {
            let mut open = Vec::new();
            for mut stream in listener.incoming().flatten() {
                let request = whole_request(&mut stream);
                requests.lock().unwrap().push(request);
                match &reply {
                    Reply::Sends(bytes) => drop(stream.write_all(bytes)),
                    Reply::Stalls(bytes) => {
                        let _ = stream.write_all(bytes);
                        open.push(stream);
                    }
                }
            }
        });
        Self { endpoint, seen }
    }

    fn requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

/// Read until the request pauses. Uploads have no length to go by.
fn whole_request(stream: &mut TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let mut request = Vec::new();
    let mut chunk = [0u8; 4096];
    while let Ok(n) = stream.read(&mut chunk) {
        if n == 0 {
            break;
        }
        request.extend_from_slice(&chunk[..n]);
    }
    String::from_utf8_lossy(&request).into_owned()
}

fn http(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let length = body.len();
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n{headers}\r\n"
    );
    [head.as_bytes(), body].concat()
}

fn stored(metadata: &Metadata) -> Reply {
    let body = serde_json::json!({
        "bucket": "synthetic-bucket", "name": NAME, "generation": "8",
        "metageneration": "1", "size": "9", "metadata": metadata,
    });
    let json = "content-type: application/json\r\n";
    Reply::Sends(http("200 OK", json, body.to_string().as_bytes()))
}

const DOWNLOAD: &str = "x-goog-generation: 7\r\nx-goog-metageneration: 3\r\n";

/// The adapter over a scripted Google.
struct Rig {
    // Dropped last: the store runs its calls on it.
    store: GcsStore,
    control: Control,
    connects: Arc<AtomicUsize>,
    _runtime: Runtime,
}

fn rig(endpoint: &str, answers: Vec<Answer>) -> Rig {
    let runtime = Runtime::new().unwrap();
    let control = Control {
        answers: Arc::new(Mutex::new(answers.into())),
        ..Control::default()
    };
    let connects = Arc::new(AtomicUsize::new(0));
    let (stub, count, endpoint) = (control.clone(), connects.clone(), endpoint.to_string());
    let connect: Connect = Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        let (stub, endpoint) = (stub.clone(), endpoint.clone());
        Box::pin(async move {
            let data = Storage::builder()
                .with_endpoint(endpoint)
                .with_credentials(anonymous::Builder::new().build())
                .build()
                .await
                .unwrap();
            Ok(Clients {
                control: StorageControl::from_stub(stub),
                data,
            })
        })
    });
    let mut store = GcsStore::with_connect(runtime.handle().clone(), "synthetic-bucket", connect);
    // Ample, so that a busy machine does not fail a call that is answered.
    store.limits = limits(Duration::from_secs(20));
    Rig {
        store,
        control,
        connects,
        _runtime: runtime,
    }
}

fn limits(each: Duration) -> TimeLimits {
    TimeLimits {
        sign_in: Duration::from_secs(20),
        metadata: each,
        page: each,
        download: each,
        upload: each,
    }
}

fn answered(answers: Vec<Answer>) -> Rig {
    rig("http://127.0.0.1:9", answers)
}

impl Rig {
    /// Gives up soon, for a Google that never answers.
    fn impatient(mut self) -> Self {
        self.store.limits = limits(Duration::from_millis(400));
        self
    }

    fn asked(&self) -> Vec<Request> {
        let asked = self.control.asked.lock().unwrap();
        asked.iter().map(|(request, _)| request.clone()).collect()
    }
}

fn grpc(code: Code) -> Error {
    Error::service(Status::default().set_code(code).set_message(PROVIDER_TEXT))
}

#[test]
fn ts65_every_metadata_call_names_the_version_and_is_never_retried() {
    let bucket =
        Bucket::new().set_iam_config(IamConfig::new().set_public_access_prevention("enforced"));
    let rig = answered(vec![
        Answer::Bucket(bucket),
        Answer::Page(ListObjectsResponse::new()),
        Answer::Object(object(&meta("a"))),
        Answer::Object(object(&meta("b"))),
        Answer::Done,
    ]);
    let store = &rig.store;
    assert_eq!(store.privacy(), Ok(Privacy::Enforced));
    store.list("team/diagrams/", 500).unwrap();
    let info = store.stat(NAME).unwrap();
    assert_eq!((info.name.as_str(), info.size), (NAME, 9));
    assert_eq!(info.metadata, meta("a"));
    let version = store.set_metadata(NAME, AT, &meta("b")).unwrap();
    assert_eq!((version.generation, version.metageneration), (8, 1));
    store.delete(NAME, AT).unwrap();

    let asked = rig.asked();
    let [
        Request::Bucket(bucket),
        Request::List(list),
        Request::Get(get),
        Request::Update(update),
        Request::Delete(delete),
    ] = &asked[..]
    else {
        panic!("{asked:?}");
    };
    assert_eq!(bucket.name, BUCKET);
    assert_eq!(
        (list.parent.as_str(), list.prefix.as_str()),
        (BUCKET, "team/diagrams/")
    );
    assert_eq!((get.bucket.as_str(), get.object.as_str()), (BUCKET, NAME));
    let sent = update.object.as_ref().unwrap();
    assert_eq!((sent.bucket.as_str(), sent.name.as_str()), (BUCKET, NAME));
    assert_eq!(sent.metadata, HashMap::from_iter(meta("b")));
    assert_eq!(update.update_mask.as_ref().unwrap().paths, ["metadata"]);
    let versions = [
        (update.if_generation_match, update.if_metageneration_match),
        (delete.if_generation_match, delete.if_metageneration_match),
    ];
    assert_eq!(versions, [(Some(7), Some(3)); 2]);
    assert_eq!(
        (delete.bucket.as_str(), delete.object.as_str()),
        (BUCKET, NAME)
    );
    for (_, options) in rig.control.asked.lock().unwrap().iter() {
        let policy = format!("{:?}", options.retry_policy());
        assert!(policy.contains("NeverRetry"), "{policy}");
    }
}

#[test]
fn ts65_uploads_name_what_they_replace_and_carry_content_and_metadata() {
    let server = Server::start(stored(&meta("a")));
    let rig = rig(&server.endpoint, vec![]);
    let created = rig.store.create(NAME, b"synthetic", &meta("a")).unwrap();
    let replaced = rig
        .store
        .replace(NAME, AT, b"synthetic", &meta("a"))
        .unwrap();
    assert_eq!((created.generation, replaced.generation), (8, 8));
    let [create, replace] = &server.requests()[..] else {
        panic!("{:?}", server.requests());
    };
    assert!(create.contains("ifGenerationMatch=0"), "{create}");
    assert!(replace.contains("ifGenerationMatch=7"), "{replace}");
    assert!(replace.contains("ifMetagenerationMatch=3"), "{replace}");
    for request in [create, replace] {
        assert!(request.contains("uploadType=multipart"), "{request}");
        assert!(request.contains("synthetic"));
        assert!(request.contains(r#""sebenza-save-id":"a""#), "{request}");
    }
}

#[test]
fn ts65_a_read_names_the_generation() {
    let server = Server::start(Reply::Sends(http("200 OK", DOWNLOAD, b"synthetic")));
    let rig = rig(&server.endpoint, vec![]);
    assert_eq!(rig.store.read(NAME, 7, 100).unwrap(), b"synthetic");
    assert!(server.requests()[0].contains("generation=7"));
}

#[test]
fn ts15_each_refusal_is_recognised_whatever_its_body_holds() {
    let json = format!(r#"{{"error":{{"code":0,"message":"{PROVIDER_TEXT}"}}}}"#);
    for (status, expected) in [
        ("401 Unauthorized", StoreError::SignedOut),
        ("403 Forbidden", StoreError::Denied),
        ("404 Not Found", StoreError::NotFound),
        ("412 Precondition Failed", StoreError::PreconditionFailed),
    ] {
        for body in ["", "<html>", json.as_str()] {
            let server = Server::start(Reply::Sends(http(status, "", body.as_bytes())));
            let rig = rig(&server.endpoint, vec![]);
            let put = rig.store.replace(NAME, AT, b"x", &meta("a"));
            assert_eq!(put, Err(expected), "{status} {body}");
            assert_eq!(rig.store.read(NAME, 7, 9), Err(expected), "{status} {body}");
        }
    }
    for (code, expected) in [
        (Code::Unauthenticated, StoreError::SignedOut),
        (Code::PermissionDenied, StoreError::Denied),
        (Code::NotFound, StoreError::NotFound),
        (Code::FailedPrecondition, StoreError::PreconditionFailed),
    ] {
        let rig = answered(vec![Answer::Fails(grpc(code)), Answer::Fails(grpc(code))]);
        assert_eq!(rig.store.set_metadata(NAME, AT, &meta("a")), Err(expected));
        assert_eq!(rig.store.stat(NAME), Err(expected));
    }
}

#[test]
fn ts15_only_a_failure_before_sending_proves_a_write_did_nothing() {
    let sign_in = || CredentialsError::from_msg(true, PROVIDER_TEXT);
    type Make<'a> = &'a dyn Fn() -> Error;
    let unsent: [(Make<'_>, StoreError); 2] = [
        (&|| Error::connect("refused"), StoreError::Unavailable),
        (&|| Error::authentication(sign_in()), StoreError::SignedOut),
    ];
    for (error, expected) in unsent {
        let rig = answered(vec![Answer::Fails(error()), Answer::Fails(error())]);
        assert_eq!(rig.store.delete(NAME, AT), Err(expected));
        assert_eq!(rig.store.stat(NAME), Err(expected));
    }
    let doubtful: [Make<'_>; 9] = [
        &|| Error::timeout("late"),
        &|| Error::io("reset"),
        &|| Error::deser("garbled answer"),
        &|| Error::ser("body"),
        &|| Error::transport(Default::default(), "closed"),
        &|| grpc(Code::Unavailable),
        &|| grpc(Code::DeadlineExceeded),
        &|| grpc(Code::Internal),
        &|| grpc(Code::Aborted),
    ];
    for error in doubtful {
        let rig = answered(vec![Answer::Fails(error()), Answer::Fails(error())]);
        assert_eq!(rig.store.delete(NAME, AT), Err(StoreError::ResponseLost));
        assert_eq!(rig.store.stat(NAME), Err(StoreError::Unavailable));
    }
}

#[test]
fn ts15_an_upload_to_an_unreachable_server_was_certainly_not_sent() {
    // Bound but never listening, so the port stays closed.
    let closed = tokio::net::TcpSocket::new_v4().unwrap();
    closed.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = closed.local_addr().unwrap();
    let rig = rig(&format!("http://{address}"), vec![]);
    let put = rig.store.create(NAME, b"x", &meta("a"));
    assert_eq!(put, Err(StoreError::Unavailable));
}

#[test]
fn ts66_an_upload_without_a_clear_answer_is_sent_once_and_counts_as_lost() {
    let garbled = http("200 OK", "content-type: application/json\r\n", b"{");
    for reply in [
        Reply::Sends(http("503 Service Unavailable", "", b"")),
        Reply::Sends(http("429 Too Many Requests", "", b"")),
        Reply::Sends(garbled),
        Reply::Sends(Vec::new()),
        Reply::Stalls(Vec::new()),
    ] {
        let server = Server::start(reply);
        let rig = rig(&server.endpoint, vec![]).impatient();
        let put = rig.store.replace(NAME, AT, b"x", &meta("a"));
        assert_eq!(put, Err(StoreError::ResponseLost));
        // Long enough for a second try to show.
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(server.requests().len(), 1);
    }
}

/// Shows that the count above would notice an upload sent again.
#[test]
fn ts66_an_upload_that_may_be_retried_is_sent_again() {
    let server = Server::start(Reply::Sends(http("503 Service Unavailable", "", b"")));
    let endpoint = server.endpoint.clone();
    Runtime::new().unwrap().block_on(async move {
        let client = Storage::builder()
            .with_endpoint(endpoint)
            .with_credentials(anonymous::Builder::new().build())
            .build()
            .await
            .unwrap();
        client
            .write_object(BUCKET, NAME, "synthetic")
            .set_if_generation_match(7)
            .with_resumable_upload_threshold(usize::MAX)
            .with_retry_policy(AlwaysRetry.with_attempt_limit(2))
            .send_unbuffered()
            .await
            .expect_err("the server refuses every upload");
    });
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn ts67_metadata_other_than_what_was_sent_is_never_a_success() {
    let mut merged = meta("a");
    merged.insert("sebenza-lock-id".into(), "still here".into());
    let answers = answered(vec![Answer::Object(object(&merged))]);
    let released = answers.store.set_metadata(NAME, AT, &meta("a"));
    assert_eq!(released, Err(StoreError::ResponseLost));

    let server = Server::start(stored(&merged));
    let rig = rig(&server.endpoint, vec![]);
    let saved = rig.store.replace(NAME, AT, b"x", &meta("a"));
    assert_eq!(saved, Err(StoreError::ResponseLost));
}

#[test]
fn only_enforced_counts_as_private() {
    let answers = ["inherited", "", "unspecified", "ENFORCED"].map(|value| {
        let config = IamConfig::new().set_public_access_prevention(value);
        Answer::Bucket(Bucket::new().set_iam_config(config))
    });
    let mut answers = Vec::from(answers);
    answers.push(Answer::Bucket(Bucket::new()));
    let rig = answered(answers);
    for _ in 0..5 {
        assert_eq!(rig.store.privacy(), Ok(Privacy::NotEnforced));
    }
}

#[test]
fn ts68_a_listing_follows_pages_and_stops_at_its_limit() {
    let page = |count: usize, token: &str| {
        let objects = (0..count).map(|_| object(&meta("a")));
        let page = ListObjectsResponse::new().set_objects(objects);
        Answer::Page(page.set_next_page_token(token))
    };
    let rig = answered(vec![
        page(1000, "second"),
        page(1000, "third"),
        page(1, "fourth"),
        page(3, "second"),
        page(2, ""),
    ]);
    let listed = rig.store.list("p", 2000).unwrap();
    assert_eq!((listed.objects.len(), listed.truncated), (2000, true));
    let listed = rig.store.list("p", 5).unwrap();
    assert_eq!((listed.objects.len(), listed.truncated), (5, false));
    let pages: Vec<_> = rig
        .asked()
        .into_iter()
        .map(|request| match request {
            Request::List(list) => (list.page_size, list.page_token),
            other => panic!("{other:?}"),
        })
        .collect();
    let expected = [
        (1000, ""),
        (1000, "second"),
        (1, "third"),
        (6, ""),
        (3, "second"),
    ];
    assert_eq!(
        pages,
        expected.map(|(size, token)| (size, token.to_string()))
    );
}

#[test]
fn ts68_a_compressed_object_and_an_impossible_size_are_reported_as_such() {
    let zipped = object(&meta("a")).set_content_encoding("gzip");
    let odd = object(&meta("a")).set_size(-1);
    let rig = answered(vec![Answer::Object(zipped), Answer::Object(odd)]);
    assert_eq!(rig.store.stat(NAME).unwrap().content_encoding, "gzip");
    assert_eq!(rig.store.stat(NAME).unwrap().size, u64::MAX);
}

#[test]
fn ts68_a_download_stops_at_the_byte_limit_whatever_size_is_reported() {
    let long = vec![b'x'; 101];
    let server = Server::start(Reply::Sends(http("200 OK", DOWNLOAD, &long)));
    let rig = rig(&server.endpoint, vec![]);
    assert_eq!(rig.store.read(NAME, 7, 100), Err(StoreError::TooLarge));
    assert_eq!(rig.store.read(NAME, 7, 101).unwrap(), long);
}

#[test]
fn ts68_a_call_that_takes_too_long_is_given_up() {
    let started = Instant::now();
    let answers = answered(vec![Answer::Never, Answer::Never]).impatient();
    assert_eq!(answers.store.stat(NAME), Err(StoreError::Unavailable));
    assert_eq!(
        answers.store.delete(NAME, AT),
        Err(StoreError::ResponseLost)
    );

    let half = http("200 OK", DOWNLOAD, &[b'x'; 50]);
    let server = Server::start(Reply::Stalls(half[..half.len() - 25].to_vec()));
    let rig = rig(&server.endpoint, vec![]).impatient();
    assert_eq!(rig.store.read(NAME, 7, 100), Err(StoreError::Unavailable));
    assert_eq!(server.requests().len(), 1);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn ts68_the_clients_are_made_once_and_again_after_a_sign_in_error() {
    let ok = || Answer::Object(object(&meta("a")));
    let rig = answered(vec![
        ok(),
        Answer::Fails(grpc(Code::PermissionDenied)),
        Answer::Fails(grpc(Code::Unauthenticated)),
        ok(),
        ok(),
    ]);
    assert_eq!(
        rig.connects.load(Ordering::SeqCst),
        0,
        "nothing before a call"
    );
    let _ = (rig.store.stat(NAME), rig.store.stat(NAME));
    assert_eq!(rig.store.stat(NAME), Err(StoreError::SignedOut));
    assert_eq!(rig.connects.load(Ordering::SeqCst), 1);
    assert!(rig.store.stat(NAME).is_ok() && rig.store.stat(NAME).is_ok());
    assert_eq!(rig.connects.load(Ordering::SeqCst), 2);
}

#[test]
fn ts68_a_failed_or_endless_sign_in_is_reported_and_tried_again() {
    let runtime = Runtime::new().unwrap();
    let tries = Arc::new(AtomicUsize::new(0));
    let count = tries.clone();
    let connect: Connect = Box::new(move || match count.fetch_add(1, Ordering::SeqCst) {
        0 => Box::pin(async { Err(StoreError::SignedOut) }),
        _ => Box::pin(std::future::pending()),
    });
    let mut store = GcsStore::with_connect(runtime.handle().clone(), "synthetic-bucket", connect);
    store.limits.sign_in = Duration::from_millis(50);
    assert_eq!(store.delete(NAME, AT), Err(StoreError::SignedOut));
    assert_eq!(store.delete(NAME, AT), Err(StoreError::SignedOut));
    assert_eq!(tries.load(Ordering::SeqCst), 2);
}
