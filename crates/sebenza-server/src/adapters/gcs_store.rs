//! The remote diagrams' bucket in Google Cloud Storage (track
//! `remote_diagram_storage_20261228`).
//!
//! The lock design holds only if every write names the generation and
//! metageneration it was based on and is sent once: a resent write could
//! land after a force unlock. So no call is ever retried, and an answer that
//! leaves any doubt about a write counts as lost.
//!
//! Google's messages can name accounts and objects, so they are neither
//! logged nor passed on.

use axum::body::Bytes;
use axum::http::Extensions;
use common::adapters::remote_object_store::{
    ObjectInfo, ObjectList, Privacy, RemoteObjectStore, StoreError,
};
use common::domain::remote_diagram::{Metadata, Version};
use futures_util::future::BoxFuture;
use google_cloud_gax::error::Error;
use google_cloud_gax::error::rpc::Code;
use google_cloud_gax::options::RequestOptionsBuilder;
use google_cloud_gax::retry_policy::NeverRetry;
use google_cloud_storage::client::{Storage, StorageControl};
use google_cloud_storage::model::Object;
use google_cloud_storage::read_resume_policy::NeverResume;
use google_cloud_wkt::FieldMask;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

/// The most names Google returns in one page.
const PAGE_SIZE: usize = 1000;

/// How long each kind of call may take. The client library sets no limit
/// that covers a whole call.
#[derive(Debug, Clone, Copy)]
struct TimeLimits {
    sign_in: Duration,
    metadata: Duration,
    page: Duration,
    download: Duration,
    upload: Duration,
}

impl Default for TimeLimits {
    fn default() -> Self {
        Self {
            sign_in: Duration::from_secs(10),
            metadata: Duration::from_secs(10),
            page: Duration::from_secs(15),
            download: Duration::from_secs(20),
            upload: Duration::from_secs(30),
        }
    }
}

/// Google's two clients: objects' details go through one, content through
/// the other.
#[derive(Clone)]
struct Clients {
    control: StorageControl,
    data: Storage,
}

type Connect = Box<dyn Fn() -> BoxFuture<'static, Result<Clients, StoreError>> + Send + Sync>;

/// A bucket in Google Cloud Storage. Its methods block, so call them off the
/// async runtime.
pub struct GcsStore {
    runtime: Handle,
    /// The bucket's resource name.
    bucket: String,
    connect: Connect,
    /// Made by the first call, and again after a sign-in error.
    clients: Mutex<Option<Clients>>,
    limits: TimeLimits,
}

/// Whether a call could have changed something.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Read,
    Write,
}

/// One call to the bucket, for its time limit and its log line.
#[derive(Clone, Copy)]
struct Call<'a> {
    operation: &'static str,
    /// The object's name; empty when the call is about none.
    object: &'a str,
    kind: Kind,
    limit: Duration,
}

impl GcsStore {
    /// The bucket called `bucket`. Nothing is contacted, and no credential
    /// is read, until the first call.
    pub fn new(runtime: Handle, bucket: &str) -> Self {
        Self::with_connect(runtime, bucket, Box::new(|| Box::pin(sign_in())))
    }

    fn with_connect(runtime: Handle, bucket: &str, connect: Connect) -> Self {
        Self {
            runtime,
            bucket: format!("projects/_/buckets/{bucket}"),
            connect,
            clients: Mutex::new(None),
            limits: TimeLimits::default(),
        }
    }

    fn call<T, F>(
        &self,
        call: Call<'_>,
        send: impl FnOnce(Clients) -> F + Send,
    ) -> Result<T, StoreError>
    where
        F: Future<Output = Result<T, Failure>>,
    {
        let started = Instant::now();
        let result = self.runtime.block_on(self.send(call, send));
        tracing::info!(
            operation = call.operation,
            diagram = diagram_id(call.object),
            ms = started.elapsed().as_millis() as u64,
            outcome = result.as_ref().map_or_else(outcome, |_| "ok"),
            "remote bucket call"
        );
        result
    }

    async fn send<T, F>(
        &self,
        call: Call<'_>,
        send: impl FnOnce(Clients) -> F,
    ) -> Result<T, StoreError>
    where
        F: Future<Output = Result<T, Failure>>,
    {
        let clients = self.connected().await?;
        let error = match tokio::time::timeout(call.limit, send(clients)).await {
            Ok(Ok(done)) => return Ok(done),
            Ok(Err(Failure::Known(e))) => return Err(e),
            Ok(Err(Failure::Google(e))) => classify(&e, call.kind),
            Err(_) => doubtful(call.kind),
        };
        if error == StoreError::SignedOut {
            // The next call reads the credentials again, so signing in
            // works without a restart.
            *self.clients() = None;
        }
        Err(error)
    }

    async fn connected(&self) -> Result<Clients, StoreError> {
        if let Some(clients) = self.clients().clone() {
            return Ok(clients);
        }
        let clients = tokio::time::timeout(self.limits.sign_in, (self.connect)())
            .await
            .map_err(|_| StoreError::SignedOut)??;
        *self.clients() = Some(clients.clone());
        Ok(clients)
    }

    fn clients(&self) -> MutexGuard<'_, Option<Clients>> {
        self.clients.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read_call<'a>(&self, operation: &'static str, object: &'a str) -> Call<'a> {
        Call {
            operation,
            object,
            kind: Kind::Read,
            limit: self.limits.metadata,
        }
    }

    fn write_call<'a>(&self, operation: &'static str, object: &'a str) -> Call<'a> {
        Call {
            kind: Kind::Write,
            ..self.read_call(operation, object)
        }
    }

    /// Upload the content in a single request. The library would split a
    /// larger one into several, so the threshold is lifted.
    fn upload(
        &self,
        operation: &'static str,
        name: &str,
        bytes: &[u8],
        metadata: &Metadata,
        expected: Expected,
    ) -> Result<Version, StoreError> {
        let call = Call {
            limit: self.limits.upload,
            ..self.write_call(operation, name)
        };
        let content = Bytes::copy_from_slice(bytes);
        self.call(call, |clients| async move {
            let request = clients
                .data
                .write_object(&self.bucket, name, content)
                .set_content_type("application/json")
                .set_metadata(metadata)
                .with_resumable_upload_threshold(usize::MAX)
                .with_retry_policy(NeverRetry);
            let request = match expected {
                Expected::Absent => request.set_if_generation_match(0),
                Expected::At(version) => request
                    .set_if_generation_match(version.generation)
                    .set_if_metageneration_match(version.metageneration),
            };
            stored_as_sent(request.send_unbuffered().await?, metadata)
        })
    }
}

/// What must be there for an upload to take effect.
enum Expected {
    Absent,
    At(Version),
}

impl RemoteObjectStore for GcsStore {
    fn privacy(&self) -> Result<Privacy, StoreError> {
        self.call(self.read_call("privacy", ""), |clients| async move {
            let bucket = clients
                .control
                .get_bucket()
                .set_name(&self.bucket)
                .with_retry_policy(NeverRetry)
                .send()
                .await?;
            let prevention = bucket.iam_config.map(|c| c.public_access_prevention);
            Ok(match prevention.as_deref() {
                Some("enforced") => Privacy::Enforced,
                _ => Privacy::NotEnforced,
            })
        })
    }

    fn list(&self, prefix: &str, max: usize) -> Result<ObjectList, StoreError> {
        let mut objects = Vec::new();
        let mut page_token = String::new();
        loop {
            let call = Call {
                limit: self.limits.page,
                ..self.read_call("list", "")
            };
            // One more than wanted shows whether there are others.
            let page_size = (max + 1 - objects.len()).min(PAGE_SIZE);
            let page = self.call(call, |clients| async move {
                Ok(clients
                    .control
                    .list_objects()
                    .set_parent(&self.bucket)
                    .set_prefix(prefix)
                    .set_page_size(page_size as i32)
                    .set_page_token(page_token)
                    .with_retry_policy(NeverRetry)
                    .send()
                    .await?)
            })?;
            objects.extend(page.objects.into_iter().map(described));
            page_token = page.next_page_token;
            if page_token.is_empty() || objects.len() > max {
                break;
            }
        }
        let truncated = objects.len() > max;
        objects.truncate(max);
        Ok(ObjectList { objects, truncated })
    }

    fn stat(&self, name: &str) -> Result<ObjectInfo, StoreError> {
        self.call(self.read_call("stat", name), |clients| async move {
            let object = clients
                .control
                .get_object()
                .set_bucket(&self.bucket)
                .set_object(name)
                .with_retry_policy(NeverRetry)
                .send()
                .await?;
            Ok(described(object))
        })
    }

    fn read(&self, name: &str, generation: i64, max_bytes: usize) -> Result<Vec<u8>, StoreError> {
        let call = Call {
            limit: self.limits.download,
            ..self.read_call("read", name)
        };
        self.call(call, |clients| async move {
            let mut response = clients
                .data
                .read_object(&self.bucket, name)
                .set_generation(generation)
                .with_retry_policy(NeverRetry)
                .with_read_resume_policy(NeverResume)
                .send()
                .await?;
            let mut content = Vec::new();
            // Counted as it arrives: the size the bucket reports is not
            // trusted.
            while let Some(chunk) = response.next().await {
                let chunk = chunk?;
                if content.len() + chunk.len() > max_bytes {
                    return Err(Failure::Known(StoreError::TooLarge));
                }
                content.extend_from_slice(&chunk);
            }
            Ok(content)
        })
    }

    fn create(&self, name: &str, bytes: &[u8], metadata: &Metadata) -> Result<Version, StoreError> {
        self.upload("create", name, bytes, metadata, Expected::Absent)
    }

    fn replace(
        &self,
        name: &str,
        version: Version,
        bytes: &[u8],
        metadata: &Metadata,
    ) -> Result<Version, StoreError> {
        self.upload("replace", name, bytes, metadata, Expected::At(version))
    }

    fn set_metadata(
        &self,
        name: &str,
        version: Version,
        metadata: &Metadata,
    ) -> Result<Version, StoreError> {
        let call = self.write_call("set metadata", name);
        self.call(call, |clients| async move {
            let object = Object::new()
                .set_bucket(&self.bucket)
                .set_name(name)
                .set_metadata(metadata);
            let updated = clients
                .control
                .update_object()
                .set_object(object)
                .set_update_mask(FieldMask::default().set_paths(["metadata"]))
                .set_if_generation_match(version.generation)
                .set_if_metageneration_match(version.metageneration)
                .with_retry_policy(NeverRetry)
                .send()
                .await?;
            stored_as_sent(updated, metadata)
        })
    }

    fn delete(&self, name: &str, version: Version) -> Result<(), StoreError> {
        self.call(self.write_call("delete", name), |clients| async move {
            clients
                .control
                .delete_object()
                .set_bucket(&self.bucket)
                .set_object(name)
                .set_if_generation_match(version.generation)
                .set_if_metageneration_match(version.metageneration)
                .with_retry_policy(NeverRetry)
                .send()
                .await?;
            Ok(())
        })
    }
}

/// Clients for this machine's own Google sign-in. A token is fetched here,
/// so a missing sign-in is noticed before anything is sent.
async fn sign_in() -> Result<Clients, StoreError> {
    let credentials = google_cloud_auth::credentials::Builder::default()
        .build()
        .map_err(|_| StoreError::SignedOut)?;
    credentials
        .headers(Extensions::new())
        .await
        .map_err(|_| StoreError::SignedOut)?;
    let control = StorageControl::builder()
        .with_credentials(credentials.clone())
        .build()
        .await
        .map_err(|_| StoreError::Unavailable)?;
    let data = Storage::builder()
        .with_credentials(credentials)
        .build()
        .await
        .map_err(|_| StoreError::Unavailable)?;
    Ok(Clients { control, data })
}

/// Why a call failed, before it is put in the port's terms.
enum Failure {
    Google(Error),
    Known(StoreError),
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Failure::Google(e)
    }
}

/// Google's error in the port's terms. Only a definite refusal, or a failure
/// before anything was sent, proves that a write had no effect.
fn classify(error: &Error, kind: Kind) -> StoreError {
    // The HTTP status first: a storage error's body may lack the other one.
    let refusal = match (error.http_status_code(), error.status().map(|s| s.code)) {
        (Some(401), _) | (None, Some(Code::Unauthenticated)) => Some(StoreError::SignedOut),
        (Some(403), _) | (None, Some(Code::PermissionDenied)) => Some(StoreError::Denied),
        (Some(404), _) | (None, Some(Code::NotFound)) => Some(StoreError::NotFound),
        (Some(412), _) | (None, Some(Code::FailedPrecondition)) => {
            Some(StoreError::PreconditionFailed)
        }
        _ if error.is_authentication() => Some(StoreError::SignedOut),
        _ if error.is_connect() || error.is_binding() => Some(StoreError::Unavailable),
        _ => None,
    };
    refusal.unwrap_or_else(|| doubtful(kind))
}

fn doubtful(kind: Kind) -> StoreError {
    match kind {
        Kind::Read => StoreError::Unavailable,
        Kind::Write => StoreError::ResponseLost,
    }
}

/// The version of an object just written, if the bucket holds the metadata
/// it was sent. Anything else means it did something other than replace it.
fn stored_as_sent(object: Object, sent: &Metadata) -> Result<Version, Failure> {
    let stored = described(object);
    match stored.metadata == *sent {
        true => Ok(stored.version),
        false => Err(Failure::Known(StoreError::ResponseLost)),
    }
}

fn described(object: Object) -> ObjectInfo {
    ObjectInfo {
        name: object.name,
        version: Version {
            generation: object.generation,
            metageneration: object.metageneration,
        },
        // A size that makes no sense counts as too large.
        size: u64::try_from(object.size).unwrap_or(u64::MAX),
        content_encoding: object.content_encoding,
        metadata: HashMap::into_iter(object.metadata).collect(),
    }
}

fn diagram_id(object_name: &str) -> &str {
    let file = object_name.rsplit('/').next().unwrap_or_default();
    file.strip_suffix(".json").unwrap_or_default()
}

fn outcome(e: &StoreError) -> &'static str {
    match e {
        StoreError::NotFound => "not found",
        StoreError::PreconditionFailed => "changed meanwhile",
        StoreError::TooLarge => "too large",
        StoreError::Denied => "denied",
        StoreError::SignedOut => "not signed in",
        StoreError::Unavailable => "unavailable",
        StoreError::ResponseLost => "answer lost",
    }
}

#[cfg(test)]
#[path = "gcs_store/tests.rs"]
mod tests;
