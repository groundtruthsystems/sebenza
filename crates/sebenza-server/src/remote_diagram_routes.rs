//! The remote diagram routes (track `remote_diagram_storage_20261228`):
//! `/api/remote-diagrams` and below. The paths are separate from
//! `/api/diagrams` because an older daemon could ignore a parameter that
//! asks for the remote space and write locally instead.
//!
//! Reads refuse a foreign `Host` or `Origin`; changes, locks included, are
//! operator-only and audited. Both are settled before the bucket is
//! contacted. Nothing Google says reaches a response or a log.

use crate::diagram_routes::{
    CreateBody, DeleteParams, DiagramWire, SummaryWire, UnreadableWire, UpdateBody, body_error,
};
use crate::inbox_routes::check_read;
use crate::library_routes::{Write, missing_revision};
use crate::server::{ApiError, AppState};
use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use common::adapters::remote_object_store::RemoteObjectStore;
use common::adapters::unlock_journal::UnlockJournal;
use common::domain::config::RemoteDiagramsSetting;
use common::domain::remote_diagram::Space;
use common::services::diagram_space::DiagramSpaceError;
use common::services::remote_diagram_space::{
    Confirmation, Deleted, LockStatus, LockView, RemoteDiagram, RemoteDiagramService, RemoteError,
    RemoteListing, RemoteSaved, RemoteSummary,
};
use common::util::id::is_ulid;
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

/// Carries the lock token; never a URL, which ends up in logs.
const LOCK_TOKEN: &str = "x-sebenza-lock-token";
/// Carries the `space` a user was shown as the destination of a new diagram.
const REMOTE_SPACE: &str = "x-sebenza-remote-space";

/// Remote operations that may run at once, listings aside. The rest of the
/// daemon keeps its threads however slow the bucket is.
const OPERATIONS_AT_ONCE: usize = 4;
const LISTINGS_AT_ONCE: usize = 1;
/// How long a request waits for its turn.
const PATIENCE: Duration = Duration::from_secs(10);

/// The remote diagram space as this daemon was configured at start.
pub struct RemoteSpace {
    service: Result<Arc<RemoteDiagramService>, Off>,
    operations: Arc<Semaphore>,
    listings: Arc<Semaphore>,
    patience: Duration,
}

/// Why there is no remote space.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Off {
    NotConfigured,
    /// The settings are unusable, for this reason.
    Invalid(String),
}

impl RemoteSpace {
    /// The space `setting` asks for. `store` makes its bucket, and is not
    /// called when there is none.
    pub fn new(
        setting: RemoteDiagramsSetting,
        store: impl FnOnce(&Space) -> Arc<dyn RemoteObjectStore>,
        journal: UnlockJournal,
    ) -> Self {
        let service = match setting {
            RemoteDiagramsSetting::NotConfigured => Err(Off::NotConfigured),
            RemoteDiagramsSetting::Invalid(reason) => {
                tracing::warn!(%reason, "remote diagrams are off");
                Err(Off::Invalid(reason))
            }
            RemoteDiagramsSetting::Configured(config) => {
                // Shown so that a changed setting is noticed.
                tracing::info!(bucket = %config.space.bucket, "remote diagrams are on");
                let store = store(&config.space);
                Ok(Arc::new(RemoteDiagramService::new(store, config, journal)))
            }
        };
        Self {
            service,
            operations: Arc::new(Semaphore::new(OPERATIONS_AT_ONCE)),
            listings: Arc::new(Semaphore::new(LISTINGS_AT_ONCE)),
            patience: PATIENCE,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_patience(mut self, patience: Duration) -> Self {
        self.patience = patience;
        self
    }

    /// Find out how force unlocks ended that a stopped daemon left open.
    /// With none open, the bucket is not contacted.
    pub async fn reconcile(&self) {
        if self.service.is_err() {
            return;
        }
        if let Err(e) = self.run(|service| service.reconcile()).await {
            tracing::warn!(
                code = status_and_code(&e).1,
                "force unlocks were not checked"
            );
        }
    }

    /// Run one operation off the async runtime.
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&RemoteDiagramService) -> Result<T, RemoteError> + Send + 'static,
    ) -> Result<T, RemoteError> {
        self.within(&self.operations, work).await
    }

    /// Run `work` once `limit` allows. Its place is kept until the work ends,
    /// even if the client has gone.
    async fn within<T: Send + 'static>(
        &self,
        limit: &Arc<Semaphore>,
        work: impl FnOnce(&RemoteDiagramService) -> Result<T, RemoteError> + Send + 'static,
    ) -> Result<T, RemoteError> {
        let service = self.service.clone().map_err(|_| RemoteError::Internal)?;
        let place = tokio::time::timeout(self.patience, limit.clone().acquire_owned());
        let Ok(Ok(place)) = place.await else {
            return Err(RemoteError::Unavailable);
        };
        let work = tokio::task::spawn_blocking(move || {
            let _place = place;
            work(&service)
        });
        work.await.unwrap_or(Err(RemoteError::Internal))
    }

    fn usable(&self) -> Result<(), ApiError> {
        match &self.service {
            Ok(_) => Ok(()),
            Err(off) => Err(ApiError::coded(409, NOT_CONFIGURED, off.message())),
        }
    }
}

const NOT_CONFIGURED: &str = "remote_not_configured";

impl Off {
    fn message(&self) -> String {
        match self {
            Off::NotConfigured => "no remote bucket is set in ~/.ai/sebenza.yaml".into(),
            Off::Invalid(reason) => {
                format!("remote diagrams are off: {reason}; fix it and restart Sebenza")
            }
        }
    }
}

/// The daemon's remote space. A router without one has none configured.
pub struct Remote(Arc<RemoteSpace>);

impl<S: Send + Sync> FromRequestParts<S> for Remote {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        let configured = parts.extensions.get::<Arc<RemoteSpace>>().cloned();
        Ok(Remote(configured.unwrap_or_else(|| {
            Arc::new(RemoteSpace {
                service: Err(Off::NotConfigured),
                operations: Arc::new(Semaphore::new(0)),
                listings: Arc::new(Semaphore::new(0)),
                patience: PATIENCE,
            })
        })))
    }
}

/// `GET /status`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusWire {
    /// The settings name a remote space, even if wrongly.
    configured: bool,
    /// It can be used right now.
    enabled: bool,
    /// Why it cannot, as an error code, and how to fix that.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bucket: Option<String>,
    /// Sent back when creating or copying, to prove which bucket was meant.
    #[serde(skip_serializing_if = "Option::is_none")]
    space: Option<String>,
}

/// A diagram's lock, beside its other fields.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockWire {
    lock_state: &'static str,
    /// Names damaged lock data when force unlocking it.
    lock_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    lock_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lock_holder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lock_started_at: Option<String>,
}

impl From<LockStatus> for LockWire {
    fn from(lock: LockStatus) -> Self {
        let (lock_state, holder) = match lock.state {
            LockView::Unlocked => ("unlocked", None),
            LockView::Locked(holder) => ("locked", Some(holder)),
            LockView::Malformed => ("malformed", None),
        };
        LockWire {
            lock_state,
            lock_version: lock.version.to_string(),
            lock_id: holder.as_ref().map(|h| h.lock_id.clone()),
            lock_holder: holder.as_ref().map(|h| h.label.clone()),
            lock_started_at: holder.map(|h| h.started_at),
        }
    }
}

/// A local answer's fields with the lock's beside them.
#[derive(Debug, Serialize)]
pub struct WithLock<T> {
    #[serde(flatten)]
    diagram: T,
    #[serde(flatten)]
    lock: LockWire,
}

type RemoteWire = WithLock<DiagramWire>;

impl From<RemoteDiagram> for RemoteWire {
    fn from(remote: RemoteDiagram) -> Self {
        WithLock {
            diagram: remote.diagram.into(),
            lock: remote.lock.into(),
        }
    }
}

impl From<RemoteSummary> for WithLock<SummaryWire> {
    fn from(entry: RemoteSummary) -> Self {
        WithLock {
            diagram: entry.summary.into(),
            lock: entry.lock.into(),
        }
    }
}

/// `GET /`.
#[derive(Debug, Serialize)]
pub struct RemoteListWire {
    entries: Vec<WithLock<SummaryWire>>,
    unreadable: Vec<UnreadableWire>,
    /// There are more objects than a listing looks at.
    truncated: bool,
}

impl From<RemoteListing> for RemoteListWire {
    fn from(listing: RemoteListing) -> Self {
        RemoteListWire {
            entries: listing.entries.into_iter().map(Into::into).collect(),
            unreadable: listing.unreadable.into_iter().map(Into::into).collect(),
            truncated: listing.truncated,
        }
    }
}

/// `POST /{id}/lock`: the only answer that ever holds a token.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcquiredWire {
    lock_id: String,
    token: String,
}

/// `DELETE /{id}`: `deleted`, or `gone` when only the diagram's absence is
/// known.
#[derive(Debug, Serialize)]
pub struct DeletedWire {
    result: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForceUnlockedWire {
    operation_id: String,
}

/// `POST /copies`: the local diagram to copy.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CopyBody {
    id: String,
    #[serde(default)]
    confirm_sensitive: bool,
}

/// `POST /{id}/force-unlock`: the lock the user was shown, as exactly one of
/// these.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ForceUnlockBody {
    lock_id: Option<String>,
    lock_version: Option<String>,
}

impl ForceUnlockBody {
    fn confirmation(self) -> Result<Confirmation, ApiError> {
        match (self.lock_id, self.lock_version.map(|v| v.parse())) {
            (Some(id), None) => Ok(Confirmation::Lock(id)),
            (None, Some(Ok(version))) => Ok(Confirmation::Damaged(version)),
            _ => Err(ApiError::coded(
                400,
                "bad_request",
                "send the lockId that was shown, or the lockVersion of damaged lock data".into(),
            )),
        }
    }
}

/// `GET /api/remote-diagrams/status`: whether the space can be used, checked
/// now.
pub async fn status(
    State(state): State<AppState>,
    remote: Remote,
    headers: HeaderMap,
) -> Result<Json<StatusWire>, ApiError> {
    checked_read(&state, &headers)?;
    let Remote(remote) = remote;
    let service = match &remote.service {
        Ok(service) => service,
        Err(off) => {
            return Ok(Json(StatusWire {
                configured: *off != Off::NotConfigured,
                enabled: false,
                reason: Some(NOT_CONFIGURED),
                message: Some(off.message()),
                bucket: None,
                space: None,
            }));
        }
    };
    let problem = remote.run(|service| service.check()).await.err();
    Ok(Json(StatusWire {
        configured: true,
        enabled: problem.is_none(),
        reason: problem.as_ref().map(|e| status_and_code(e).1),
        message: problem.map(|e| e.to_string()),
        bucket: Some(service.space().bucket.clone()),
        space: Some(service.space().tag()),
    }))
}

/// `GET /api/remote-diagrams`: every diagram without its body.
pub async fn list(
    State(state): State<AppState>,
    remote: Remote,
    headers: HeaderMap,
) -> Result<Json<RemoteListWire>, ApiError> {
    let remote = readable(&state, &headers, remote)?;
    let listing = remote.within(&remote.listings, |service| service.list());
    Ok(Json(listing.await?.into()))
}

/// `GET /api/remote-diagrams/{id}`. No lock is needed.
pub async fn get(
    State(state): State<AppState>,
    remote: Remote,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<RemoteWire>, ApiError> {
    let remote = readable(&state, &headers, remote)?;
    let found = remote.run(move |service| service.get(&id)).await?;
    Ok(Json(found.into()))
}

/// `POST /api/remote-diagrams`: save a new, unlocked diagram.
pub async fn create(
    State(state): State<AppState>,
    remote: Remote,
    headers: HeaderMap,
    body: Result<Json<CreateBody>, JsonRejection>,
) -> Result<(StatusCode, Json<RemoteWire>), ApiError> {
    let (write, remote) = writable(&state, &headers, remote, "remote_diagram.create", None)?;
    let space = write.outcome(shown_space(&headers))?;
    let (fields, confirmed) = write.request(body.map_err(body_error))?.into_fields();
    let saved = remote.run(move |service| service.create(&space, fields, confirmed));
    let stored = stored(&write, saved.await)?;
    Ok((StatusCode::CREATED, Json(stored)))
}

/// `POST /api/remote-diagrams/copies`: save a copy of a local diagram, which
/// stays as it is.
pub async fn copy(
    State(state): State<AppState>,
    remote: Remote,
    headers: HeaderMap,
    body: Result<Json<CopyBody>, JsonRejection>,
) -> Result<(StatusCode, Json<RemoteWire>), ApiError> {
    let (write, remote) = writable(&state, &headers, remote, "remote_diagram.copy", None)?;
    let space = write.outcome(shown_space(&headers))?;
    let body = write.request(body.map_err(body_error))?;
    let local = state.diagrams.clone();
    let original = tokio::task::spawn_blocking(move || local.get(&body.id))
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))?;
    let fields = write.outcome(original)?.fields;
    let confirmed = body.confirm_sensitive;
    let saved = remote.run(move |service| service.create(&space, fields, confirmed));
    let stored = stored(&write, saved.await)?;
    Ok((StatusCode::CREATED, Json(stored)))
}

/// `PUT /api/remote-diagrams/{id}`: replace a diagram its caller has locked.
/// It never creates one.
pub async fn update(
    State(state): State<AppState>,
    remote: Remote,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Result<Json<UpdateBody>, JsonRejection>,
) -> Result<Json<RemoteWire>, ApiError> {
    let action = "remote_diagram.update";
    let (write, remote) = writable(&state, &headers, remote, action, Some(&id))?;
    let (revision, fields, confirmed) = write.request(body.map_err(body_error))?.into_fields();
    let token = lock_token(&headers);
    let saved = remote
        .run(move |service| service.save(&id, token.as_deref(), &revision, fields, confirmed));
    Ok(Json(stored(&write, saved.await)?))
}

/// `DELETE /api/remote-diagrams/{id}?expectedRevision=`.
pub async fn delete(
    State(state): State<AppState>,
    remote: Remote,
    Path(id): Path<String>,
    headers: HeaderMap,
    params: Result<Query<DeleteParams>, QueryRejection>,
) -> Result<Json<DeletedWire>, ApiError> {
    let action = "remote_diagram.delete";
    let (write, remote) = writable(&state, &headers, remote, action, Some(&id))?;
    let Query(params) = params.map_err(|_| write.refused(missing_revision()))?;
    let (token, revision) = (lock_token(&headers), params.expected_revision);
    let sent = revision.clone();
    let deleted = remote.run(move |service| service.delete(&id, token.as_deref(), &sent));
    // Nobody can say who deleted a diagram that is merely gone.
    let (result, doubt) = match write.outcome(deleted.await)? {
        Deleted::Confirmed => ("deleted", None),
        Deleted::Gone => ("gone", Some("unconfirmed")),
    };
    write.audit(write.id.as_deref(), Some(&revision), doubt);
    Ok(Json(DeletedWire { result }))
}

/// `POST /api/remote-diagrams/{id}/lock`.
pub async fn lock(
    State(state): State<AppState>,
    remote: Remote,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<AcquiredWire>, ApiError> {
    let action = "remote_diagram.lock";
    let (write, remote) = writable(&state, &headers, remote, action, Some(&id))?;
    let acquired = remote.run(move |service| service.lock(&id)).await;
    let acquired = write.outcome(acquired)?;
    write.audit(write.id.as_deref(), None, None);
    Ok(Json(AcquiredWire {
        lock_id: acquired.lock_id,
        token: acquired.token.reveal(),
    }))
}

/// `DELETE /api/remote-diagrams/{id}/lock`.
pub async fn release(
    State(state): State<AppState>,
    remote: Remote,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let action = "remote_diagram.release";
    let (write, remote) = writable(&state, &headers, remote, action, Some(&id))?;
    let token = lock_token(&headers);
    let released = remote.run(move |service| service.release(&id, token.as_deref()));
    write.outcome(released.await)?;
    write.audit(write.id.as_deref(), None, None);
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/remote-diagrams/{id}/force-unlock`: remove the lock the user
/// was shown, whoever holds it.
pub async fn force_unlock(
    State(state): State<AppState>,
    remote: Remote,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Result<Json<ForceUnlockBody>, JsonRejection>,
) -> Result<Json<ForceUnlockedWire>, ApiError> {
    let action = "remote_diagram.force_unlock";
    let (write, remote) = writable(&state, &headers, remote, action, Some(&id))?;
    let body = write.request(body.map_err(body_error))?;
    let confirmed = write.outcome(body.confirmation())?;
    let unlocked = remote.run(move |service| service.force_unlock(&id, &confirmed));
    let operation_id = write.outcome(unlocked.await)?.operation_id;
    write.audit(write.id.as_deref(), None, None);
    Ok(Json(ForceUnlockedWire { operation_id }))
}

/// Refuse a foreign `Host` or `Origin`, and audit that.
fn checked_read(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    check_read(headers).inspect_err(|_| audit_foreign(state, "remote_diagram.read", None))
}

fn readable(
    state: &AppState,
    headers: &HeaderMap,
    Remote(remote): Remote,
) -> Result<Arc<RemoteSpace>, ApiError> {
    checked_read(state, headers)?;
    remote.usable()?;
    Ok(remote)
}

/// The authorised write, if there is a remote space.
fn writable<'a>(
    state: &'a AppState,
    headers: &HeaderMap,
    Remote(remote): Remote,
    action: &'static str,
    id: Option<&str>,
) -> Result<(Write<'a>, Arc<RemoteSpace>), ApiError> {
    let write = Write::authorise(state, headers, action, id).inspect_err(|e| {
        // The shared guard audits a bad credential but not a foreign caller.
        if e.status == StatusCode::FORBIDDEN && e.code.is_none() {
            audit_foreign(state, action, id.filter(|id| is_ulid(id)));
        }
    })?;
    write.outcome(remote.usable())?;
    Ok((write, remote))
}

fn audit_foreign(state: &AppState, action: &'static str, id: Option<&str>) {
    let inbox = &state.inbox;
    inbox.audit_operator(action, id, None, None, Some("foreign_origin"));
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    let value = headers.get(name)?.to_str().ok()?;
    Some(value.to_string())
}

fn lock_token(headers: &HeaderMap) -> Option<String> {
    header(headers, LOCK_TOKEN)
}

fn shown_space(headers: &HeaderMap) -> Result<String, ApiError> {
    header(headers, REMOTE_SPACE).ok_or_else(|| {
        let message = "send X-Sebenza-Remote-Space, the space that /status reports";
        ApiError::coded(400, "bad_request", message.into())
    })
}

/// The saved diagram, audited, with any sensitive text the operator kept
/// logged by field and category only; or its audited refusal.
fn stored(
    write: &Write<'_>,
    result: Result<RemoteSaved, RemoteError>,
) -> Result<RemoteWire, ApiError> {
    let RemoteSaved { remote, confirmed } = write.outcome(result)?;
    for (field, finding) in &confirmed {
        tracing::warn!(
            diagram = %remote.diagram.id,
            category = finding.category.as_str(),
            field = *field,
            "operator confirmed sensitive remote diagram content"
        );
    }
    let revision = remote.diagram.revision();
    write.audit(Some(&remote.diagram.id), Some(&revision), None);
    Ok(remote.into())
}

/// The HTTP status and code of a refusal. Refusals that a local diagram
/// shares keep the local ones.
fn status_and_code(e: &RemoteError) -> (u16, &'static str) {
    match e {
        RemoteError::InvalidId => (400, "bad_request"),
        RemoteError::NotFound => (404, "diagram_not_found"),
        RemoteError::Unusable(_) => (422, "diagram_unusable"),
        RemoteError::Check(_) => (422, "invalid_diagram"),
        RemoteError::StaleRevision(_) => (409, "stale_revision"),
        RemoteError::Full => (409, "space_full"),
        RemoteError::Locked(_) => (409, "diagram_locked"),
        RemoteError::LockRequired => (409, "lock_required"),
        RemoteError::LockLost => (409, "lock_lost"),
        RemoteError::LockChanged => (409, "lock_changed"),
        RemoteError::LockMalformed => (409, "lock_malformed"),
        RemoteError::SpaceChanged => (409, "remote_space_changed"),
        RemoteError::NotPrivate => (409, "remote_bucket_not_private"),
        RemoteError::PrivacyUnverified => (503, "remote_privacy_unverified"),
        // Not 403, which means that the operator must sign in to Sebenza.
        RemoteError::AccessDenied | RemoteError::SignedOut => (502, "remote_access_denied"),
        RemoteError::Unavailable => (503, "remote_unavailable"),
        RemoteError::AuditUnavailable => (503, "audit_unavailable"),
        RemoteError::OutcomeUnknown => (504, "remote_outcome_unknown"),
        RemoteError::Internal => (500, "diagrams_unavailable"),
    }
}

impl From<RemoteError> for ApiError {
    fn from(e: RemoteError) -> Self {
        let (status, code) = status_and_code(&e);
        let error = ApiError::coded(status, code, e.to_string());
        match e {
            RemoteError::Check(refused) => DiagramSpaceError::from(refused).into(),
            RemoteError::StaleRevision(current) => {
                error.with_detail("current", serde_json::json!(DiagramWire::from(*current)))
            }
            RemoteError::Locked(holder) => error
                .with_detail("lockId", holder.lock_id)
                .with_detail("lockHolder", holder.label)
                .with_detail("lockStartedAt", holder.started_at),
            _ => error,
        }
    }
}
