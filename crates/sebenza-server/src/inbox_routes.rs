//! The `/api/inbox` hub routes.
//!
//! Global, not project-prefixed: a draft may exist before it belongs to any
//! project. That breadth is exactly why every mutating route here runs through
//! [`guard_inbox_request`] — a control token *and* a same-origin check, neither
//! substituting for the other.

use crate::adapters::inbox_store::EventAuthor;
use crate::domain::inbox_events::{InboxEvent, InboxEventKind, Thread, WorktreeKey, request_id_of};
use crate::domain::model::{
    DraftStatus, FileRevision, InboxDraft, InboxDraftView, Priority, PrioritySource,
};
use crate::domain::policies::{
    InboxGuard, InboxGuardDenial, allowed_hosts_from_env, guard_inbox_request, host_is_allowed,
    is_safe_project_path, origin_is_acceptable, sanitize_caller_marker,
};
use crate::inbox_runner::ServerConversionRunner;
use crate::services::inbox_convert::{
    Advisory, ConversionTarget, sandbox_advisory, scan_item_for_secrets, validate_targets,
};
use crate::services::inbox_jobs::{JobEvent, JobSnapshot, JobSubscription};
use crate::services::inbox_service::{
    CommentGroups, DraftSummary, InboxService, InboxServiceError, ListQuery, ListScope, NoteActor,
    ProjectLink, parse_worktree_ingress,
};
use crate::services::system_agent::{EnqueueError, JobRecord};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::response::Json;
use axum::response::{IntoResponse, Response};
use common::adapters::inbox_store::{InboxStoreError, NotePatch};
use common::bpmn::{BpmnValidator, Rejection, ScanMode, Validated};
use common::domain::note_codec::{InboxNote, MAX_DIAGRAM_BYTES, list_hash, parse_notes};
use common::domain::request_lifecycle::RequestFilter;
use common::services::content_scan::ScanFinding;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::server::ApiError;

/// Wire shape of a project link. `resolved` is false when the stored path no
/// longer matches a registered project — the draft is still perfectly usable.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLinkWire {
    pub path: String,
    pub name: Option<String>,
    pub resolved: bool,
}

impl From<ProjectLink> for ProjectLinkWire {
    fn from(link: ProjectLink) -> Self {
        match link {
            ProjectLink::Resolved { path, name } => Self {
                path,
                name: Some(name),
                resolved: true,
            },
            ProjectLink::Unresolved { path } => Self {
                path,
                name: None,
                resolved: false,
            },
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftSummaryWire {
    pub id: String,
    pub title: String,
    pub status: DraftStatus,
    pub created_at: String,
    pub updated_at: String,
    pub project: Option<ProjectLinkWire>,
    pub priority: Priority,
    pub priority_source: PrioritySource,
    /// A request needs the operator (triage or delivery failed).
    pub flagged: bool,
    /// Requests a worktree agent is waiting on the operator for.
    pub open_request_count: usize,
    pub is_raw: bool,
    /// Set while the item is a closed solution (FR-06).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
}

impl From<DraftSummary> for DraftSummaryWire {
    fn from(s: DraftSummary) -> Self {
        Self {
            id: s.id,
            title: s.title,
            status: s.status,
            created_at: s.created_at,
            updated_at: s.updated_at,
            project: s.project.map(Into::into),
            priority: s.priority,
            priority_source: s.priority_source,
            flagged: s.flagged,
            open_request_count: s.open_request_count,
            is_raw: s.is_raw,
            closed_at: s.closed_at,
        }
    }
}

/// A full draft. `bodyHash` is what a later save must echo back; it is the only
/// thing that gates a write, so the frontmatter may move underneath an open
/// editor without provoking a conflict.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftWire {
    pub id: String,
    pub title: String,
    pub status: DraftStatus,
    pub created_at: String,
    pub updated_at: String,
    pub body: String,
    pub body_hash: String,
    pub project: Option<ProjectLinkWire>,
    pub priority: Priority,
    /// `operator` while an override stands; the agent may not move it then.
    pub priority_source: PrioritySource,
    /// Every wave this draft has produced, so a second conversion can start
    /// from the last one rather than a blank form.
    pub conversions: Vec<serde_yaml::Value>,
    /// The item's notes in operator order, each with its edit token.
    pub notes: Vec<NoteWire>,
    /// The token for adding, deleting or reordering notes.
    pub list_hash: String,
    /// Present instead of the fields above when the file did not parse.
    pub raw: Option<RawWire>,
    /// `solution` for a software-factory item; absent for a note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<common::domain::solution::DraftKind>,
    /// Set by `GET /api/inbox/{id}` while the item is a closed solution, so a
    /// page opened by link need not rely on the list. Writes never set it:
    /// they are refused while an item is closed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
}

/// One note as the API shows it: the codec's fields plus its edit token.
#[derive(Debug, Serialize)]
pub struct NoteWire {
    pub id: String,
    #[serde(rename = "type")]
    pub note_type: String,
    pub title: String,
    pub body: String,
    pub hash: String,
}

impl From<&InboxNote> for NoteWire {
    fn from(n: &InboxNote) -> Self {
        Self {
            id: n.id.clone(),
            note_type: n.note_type.clone(),
            title: n.title.clone(),
            body: n.body.clone(),
            hash: n.hash(),
        }
    }
}

fn notes_json(notes: &[InboxNote]) -> serde_json::Value {
    serde_json::json!({
        "notes": notes.iter().map(NoteWire::from).collect::<Vec<_>>(),
        "listHash": list_hash(notes),
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RawWire {
    pub text: String,
    pub error: String,
}

fn to_wire(view: InboxDraftView, link: Option<ProjectLink>) -> DraftWire {
    match view {
        InboxDraftView::Parsed(d) => {
            let notes = parse_notes(&d.body, d.frontmatter.schema_version);
            DraftWire {
                list_hash: list_hash(&notes),
                notes: notes.iter().map(NoteWire::from).collect(),
                body_hash: FileRevision::of_body(&d.body).body_hash,
                id: d.id,
                title: d.frontmatter.title,
                status: d.frontmatter.status,
                created_at: d.frontmatter.created_at,
                updated_at: d.frontmatter.updated_at,
                body: d.body,
                project: link.map(Into::into),
                priority: d.frontmatter.priority,
                priority_source: d.frontmatter.priority_source,
                conversions: d.frontmatter.conversions,
                raw: None,
                kind: d.frontmatter.kind,
                closed_at: None,
            }
        }
        InboxDraftView::Raw {
            id,
            raw_text,
            error,
        } => DraftWire {
            id,
            title: String::new(),
            status: DraftStatus::Draft,
            created_at: String::new(),
            updated_at: String::new(),
            body: String::new(),
            body_hash: String::new(),
            notes: Vec::new(),
            list_hash: String::new(),
            project: None,
            priority: Priority::default(),
            priority_source: PrioritySource::default(),
            conversions: Vec::new(),
            raw: Some(RawWire {
                text: raw_text,
                error,
            }),
            kind: None,
            closed_at: None,
        },
    }
}

fn draft_to_wire(draft: InboxDraft, link: Option<ProjectLink>) -> DraftWire {
    to_wire(InboxDraftView::Parsed(draft), link)
}

impl From<InboxServiceError> for ApiError {
    fn from(err: InboxServiceError) -> Self {
        use crate::adapters::inbox_store::InboxStoreError;
        match err {
            InboxServiceError::ConfirmationRequired(_) => ApiError::new(409, err.to_string()),
            InboxServiceError::UseClose(_) => ApiError::coded(409, "use_close", err.to_string()),
            InboxServiceError::Store(InboxStoreError::NotFound(_)) => {
                ApiError::new(404, err.to_string())
            }
            InboxServiceError::Store(InboxStoreError::InvalidId(_)) => {
                ApiError::new(400, err.to_string())
            }
            InboxServiceError::Store(InboxStoreError::Conflict { .. }) => {
                ApiError::new(409, err.to_string())
            }
            InboxServiceError::Store(InboxStoreError::Unparsed { .. }) => {
                ApiError::new(422, err.to_string())
            }
            InboxServiceError::Store(InboxStoreError::NoteNotFound { .. }) => {
                ApiError::new(404, err.to_string())
            }
            InboxServiceError::Store(InboxStoreError::InvalidNote(_)) => {
                ApiError::new(400, err.to_string())
            }
            InboxServiceError::Store(
                InboxStoreError::NoteConflict { .. } | InboxStoreError::NoteIdsDropped { .. },
            ) => ApiError::new(409, err.to_string()),
            InboxServiceError::Store(InboxStoreError::DocConflict { .. }) => {
                ApiError::coded(409, "doc_conflict", err.to_string())
            }
            InboxServiceError::Store(InboxStoreError::InvalidDocName(_)) => {
                ApiError::new(400, err.to_string())
            }
            InboxServiceError::Store(InboxStoreError::SolutionClosed(_)) => {
                ApiError::coded(409, "solution_closed", err.to_string())
            }
            InboxServiceError::Invalid(_) => ApiError::new(400, err.to_string()),
            InboxServiceError::TooLarge { .. } => ApiError::new(413, err.to_string()),
            InboxServiceError::RateLimited | InboxServiceError::TooManyOpenRequests(_) => {
                ApiError::new(429, err.to_string())
            }
            InboxServiceError::ForeignWorktree(_) => ApiError::new(403, err.to_string()),
            InboxServiceError::UnknownRequest(_) | InboxServiceError::UnknownEvent(_) => {
                ApiError::new(404, err.to_string())
            }
            InboxServiceError::HashMismatch | InboxServiceError::WrongState(..) => {
                ApiError::new(409, err.to_string())
            }
            InboxServiceError::Rejected { note_id, rejection } => {
                with_note_id(rejection_error(rejection), note_id)
            }
            InboxServiceError::Sensitive {
                field,
                note_id,
                findings,
            } => with_note_id(sensitive_error(field, &findings), note_id),
            InboxServiceError::VersionNotFound { .. } => {
                ApiError::coded(404, "version_not_found", err.to_string())
            }
            InboxServiceError::BudgetExceeded(_) | InboxServiceError::PromptTooLarge(_) => {
                ApiError::coded(
                    422,
                    common::services::brief::BudgetExceeded::CODE,
                    err.to_string(),
                )
            }
            // Neither is the caller's fault: the daemon cannot admit the
            // write right now, so nothing is stored and a retry may pass.
            InboxServiceError::BriefUnavailable(_) => {
                ApiError::coded(503, "brief_unavailable", err.to_string())
            }
            InboxServiceError::NoBriefContext => {
                ApiError::coded(503, "no_brief_context", err.to_string())
            }
            other => ApiError::new(500, other.to_string()),
        }
    }
}

/// Run the guard for this request, or turn its refusal into a 401/403.
///
/// `self_origin` is derived from the request's own `Host` header rather than a
/// configured value, so `localhost:5111` and `127.0.0.1:5111` both work without
/// the server having to know which one the browser used.
pub(crate) fn check(headers: &HeaderMap, method: &str) -> Result<(), ApiError> {
    let header = |name: axum::http::HeaderName| -> Option<String> {
        headers.get(name)?.to_str().ok().map(str::to_string)
    };
    let bearer = header(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.strip_prefix("Bearer ").map(str::to_string));
    let origin = header(axum::http::header::ORIGIN);
    let referer = header(axum::http::header::REFERER);
    let host = header(axum::http::header::HOST).unwrap_or_default();
    check_host(&host)?;
    let self_origin = format!("http://{host}");

    let expected =
        crate::adapters::control_token::load_control_token().map_err(|e| ApiError::new(500, e))?;

    match guard_inbox_request(
        method,
        bearer.as_deref(),
        origin.as_deref(),
        referer.as_deref(),
        &expected,
        &self_origin,
    ) {
        InboxGuard::Allow => Ok(()),
        InboxGuard::Deny(InboxGuardDenial::BadToken) => {
            Err(ApiError::new(401, "Unauthorized".to_string()))
        }
        InboxGuard::Deny(InboxGuardDenial::CrossOrigin) => Err(ApiError::new(
            403,
            "Cross-origin request refused".to_string(),
        )),
    }
}

/// The gate for the writes a closed solution still allows (delete,
/// redaction): the operator alone may make them, since the control token is
/// also held by the solution's own agents (S-03). On an open item either
/// token will do, so the dashboard can send the operator's throughout.
pub(crate) fn check_item_write(
    state: &AppState,
    headers: &HeaderMap,
    method: &str,
    route: &'static str,
    id: &str,
) -> Result<(), ApiError> {
    let closed = state
        .inbox
        .store()
        .read_events(id)
        .is_ok_and(|e| crate::domain::inbox_events::is_closed(&e));
    if closed {
        crate::operator_routes::require_operator(state, headers, route, Some(id)).map(|_| ())
    } else {
        check(headers, method).or_else(|err| {
            let token = headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .unwrap_or_default();
            state.operator.classify(token).map(|_| ()).ok_or(err)
        })
    }
}

/// Refuse a `Host` that is not this loopback daemon (T-10). The origin check
/// trusts `Host` to say what "same origin" means, so on its own it waves
/// through a DNS-rebinding page whose `Origin` and `Host` agree.
pub(crate) fn check_host(host: &str) -> Result<(), ApiError> {
    if host_is_allowed(Some(host), &allowed_hosts_from_env()) {
        Ok(())
    } else {
        Err(ApiError::new(403, "Host not allowed".to_string()))
    }
}

pub(crate) fn inbox(state: &AppState) -> Arc<InboxService> {
    state.inbox.clone()
}

use crate::server::AppState;

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    pub search: Option<String>,
    /// Also list closed solutions and dropped items.
    pub include_completed: Option<bool>,
    /// The former name of `includeCompleted`, kept for one release so an
    /// older CLI's `inbox ls --all` still works.
    pub include_dropped: Option<bool>,
}

impl ListParams {
    fn scope(&self) -> ListScope {
        if self.include_completed == Some(true) || self.include_dropped == Some(true) {
            ListScope::All
        } else {
            ListScope::Active
        }
    }
}

/// `GET /api/inbox` — active drafts by priority, then newest first; closed
/// solutions and dropped items only with `includeCompleted=true`.
pub async fn list_drafts(
    State(state): State<AppState>,
    Query(params): Query<ListParams>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let query = ListQuery {
        scope: params.scope(),
        search: params.search,
    };
    let drafts: Vec<DraftSummaryWire> = inbox(&state)
        .list(&query)?
        .into_iter()
        .map(Into::into)
        .collect();
    Ok(Json(serde_json::json!({ "drafts": drafts })))
}

/// `GET /api/inbox/summary` — inbox-wide counts for the navigation badge:
/// `{ "openRequests": n }`, requests waiting on the operator across every
/// item that is not dropped.
pub async fn inbox_summary(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let svc = inbox(&state);
    let summary = tokio::task::spawn_blocking(move || svc.summary())
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))??;
    Ok(Json(serde_json::to_value(summary).unwrap_or_default()))
}

/// `GET /api/inbox/{id}/notes` — the item's notes and list hash.
pub async fn list_notes(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (notes, _) = inbox(&state).notes(&id)?;
    Ok(Json(notes_json(&notes)))
}

/// `POST /api/inbox/{id}/notes`. Unknown fields (such as an `encoding`) are
/// ignored: a diagram body is a plain JSON string (Q2).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddNoteBody {
    #[serde(rename = "type")]
    pub note_type: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub after_id: Option<String>,
    pub expected_list_hash: String,
    /// Save despite a sensitive-content hit; needs the operator token (Q7).
    #[serde(default, rename = "confirm_sensitive", alias = "confirmSensitive")]
    pub confirm_sensitive: bool,
}

/// `PUT /api/inbox/{id}/notes/{nid}`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateNoteBody {
    #[serde(rename = "type", default)]
    pub note_type: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    pub expected_hash: String,
    /// Save despite a sensitive-content hit; needs the operator token (Q7).
    #[serde(default, rename = "confirm_sensitive", alias = "confirmSensitive")]
    pub confirm_sensitive: bool,
}

/// `POST /api/inbox/{id}/notes/diagram/validate`: exactly these fields.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateDiagramBody {
    pub xml: String,
    #[serde(default)]
    pub replaces_note_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderNotesBody {
    pub order: Vec<String>,
    pub expected_list_hash: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteNoteParams {
    pub expected_list_hash: String,
}

type NoteResponse = Result<(StatusCode, Json<serde_json::Value>), ApiError>;

/// A note write's outcome: `ok` with the response body, a 409 carrying what
/// the note (or list) now is so the editor can show it, or the mapped error.
fn note_outcome(
    result: Result<serde_json::Value, InboxServiceError>,
    ok: StatusCode,
) -> NoteResponse {
    match result {
        Ok(v) => Ok((ok, Json(v))),
        Err(InboxServiceError::Store(InboxStoreError::NoteConflict {
            current, list_hash, ..
        })) => Ok((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": "the note changed since you read it",
                "current": current.as_deref().map(NoteWire::from),
                "listHash": list_hash,
            })),
        )),
        Err(e) => Err(e.into()),
    }
}

/// The streaming body cap on note POST, PUT and the diagram dry-run:
/// twice the diagram cap (the worst-case JSON escaping of valid XML) plus
/// 8 KiB for the rest of the request (FR-04).
pub const NOTE_BODY_LIMIT: usize = 2 * MAX_DIAGRAM_BYTES + 8 * 1024;

/// `Json<T>` for note routes: a body over [`NOTE_BODY_LIMIT`] becomes the
/// usual `{error, code: "too_large"}` 413; every other rejection is axum's,
/// unchanged.
pub struct NoteJson<T>(pub T);

impl<T, S> axum::extract::FromRequest<S> for NoteJson<T>
where
    T: serde::de::DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(v)) => Ok(NoteJson(v)),
            Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                Err(ApiError::coded(
                    413,
                    "too_large",
                    format!("the request is over the {NOTE_BODY_LIMIT}-byte limit for note writes"),
                )
                .into_response())
            }
            Err(rejection) => Err(rejection.into_response()),
        }
    }
}

/// The guard for a note write. A plain write needs the control token
/// ([`check`]). Confirming sensitive content needs the operator token
/// instead; the control token gets 403 `operator_required` (Q7). Returns
/// whether the write is confirmed.
fn authorise_note_write(
    state: &AppState,
    headers: &HeaderMap,
    method: &str,
    confirm_sensitive: bool,
    item: &str,
) -> Result<bool, ApiError> {
    if confirm_sensitive {
        crate::operator_routes::require_operator(
            state,
            headers,
            "inbox.note.sensitive_confirmed",
            Some(item),
        )?;
        Ok(true)
    } else {
        check(headers, method)?;
        Ok(false)
    }
}

/// Runs the shared validator off the async runtime.
pub(crate) async fn validate_blocking(xml: String, mode: ScanMode) -> Result<Validated, ApiError> {
    let validator = BpmnValidator::shared().map_err(|e| ApiError::new(500, e.to_string()))?;
    tokio::task::spawn_blocking(move || validator.validate(&xml, mode))
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))?
        .map_err(rejection_error)
}

/// A pipeline refusal as the API's error: 422 with the reason code, the
/// schema reasons, or a sensitive hit's category and location.
pub(crate) fn rejection_error(rejection: Rejection) -> ApiError {
    match rejection {
        Rejection::Internal(message) => ApiError::new(500, message),
        Rejection::SensitiveContent(findings) => sensitive_error("body", &findings),
        other => {
            ApiError::coded(422, other.code(), other.to_string()).with_reasons(other.reasons())
        }
    }
}

/// 422 `sensitive_content` for hits in one `field` of a note.
fn sensitive_error(field: &str, findings: &[ScanFinding]) -> ApiError {
    let findings: Vec<_> = findings.iter().map(|f| (field, f.clone())).collect();
    sensitive_refusal("note", &findings)
}

/// 422 `sensitive_content`: the first hit's category and location, and every
/// hit's kind; never the matched text. `subject` is what the fields belong to.
pub(crate) fn sensitive_refusal(subject: &str, findings: &[(&str, ScanFinding)]) -> ApiError {
    let distinct = |all: Vec<&str>| {
        let mut out: Vec<&str> = Vec::new();
        for item in all {
            if !out.contains(&item) {
                out.push(item);
            }
        }
        out.join(", ")
    };
    let fields = distinct(findings.iter().map(|(field, _)| *field).collect());
    let kinds = distinct(findings.iter().map(|(_, f)| f.kind).collect());
    let mut err = ApiError::coded(
        422,
        "sensitive_content",
        format!(
            "the {subject}'s {fields} looks like it contains sensitive content ({kinds}); the operator must confirm it"
        ),
    );
    if let Some((field, first)) = findings.first() {
        err = err
            .with_detail("category", first.category.as_str())
            .with_detail("location", first.location(field));
    }
    err.with_detail(
        "findings",
        findings
            .iter()
            .map(|(field, f)| {
                serde_json::json!({
                    "category": f.category.as_str(),
                    "kind": f.kind,
                    "location": f.location(field),
                })
            })
            .collect::<Vec<_>>(),
    )
}

/// `err` naming the note a whole-body save was refused on.
fn with_note_id(err: ApiError, note_id: Option<String>) -> ApiError {
    match note_id {
        Some(id) => err.with_detail("noteId", id.as_str()),
        None => err,
    }
}

/// Logs an operator-confirmed sensitive write: item, note and category
/// only, never the content (Q7).
fn log_confirmation(item: &str, note: &str, findings: &[(&'static str, ScanFinding)]) {
    for (field, finding) in findings {
        tracing::warn!(
            item = %item,
            note = %note,
            category = finding.category.as_str(),
            field = *field,
            "operator confirmed sensitive note content"
        );
    }
}

/// `POST /api/inbox/{id}/notes/diagram/validate` — the dry-run: steps 0–3
/// and the scan on `xml`, then brief admission (step 4), in a save's order.
/// Advisory only: it stores nothing, and a save re-runs everything.
/// `replaces_note_id` must name a note of the item.
pub async fn validate_diagram(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    NoteJson(body): NoteJson<ValidateDiagramBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "POST")?;
    let (notes, _) = inbox(&state).notes(&id)?;
    if let Some(replaces) = &body.replaces_note_id
        && !notes.iter().any(|n| &n.id == replaces)
    {
        return Err(ApiError::coded(
            404,
            "note_not_found",
            format!("no note {replaces:?} on this item"),
        ));
    }
    let validated = validate_blocking(body.xml, ScanMode::Refuse).await?;
    let svc = inbox(&state);
    blocking(move || svc.dry_run_admission(&id, &validated.xml, body.replaces_note_id.as_deref()))
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `POST /api/inbox/{id}/notes` — add a note (201), gated on the list hash.
/// The service runs the pipeline: a diagram is validated and every note is
/// scanned (Q7).
pub async fn add_note(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    NoteJson(body): NoteJson<AddNoteBody>,
) -> NoteResponse {
    let confirmed = authorise_note_write(&state, &headers, "POST", body.confirm_sensitive, &id)?;
    let actor = NoteActor {
        caller: caller_marker(&headers),
        confirmed,
    };
    let svc = inbox(&state);
    let result = note_blocking(move || {
        let written = svc.add_note_as(
            &id,
            &actor,
            &body.expected_list_hash,
            &body.note_type,
            &body.title,
            &body.body,
            body.after_id.as_deref(),
        )?;
        log_confirmation(&id, &written.note.id, &written.findings);
        Ok(written_json(&written.note, &written.notes))
    })
    .await?;
    note_outcome(result, StatusCode::CREATED)
}

/// `PUT /api/inbox/{id}/notes/{nid}` — edit one note, gated on its hash.
/// The service validates a note that is, or becomes, a diagram, scans
/// changed text (Q7) and versions the superseded note.
pub async fn update_note(
    State(state): State<AppState>,
    Path((id, nid)): Path<(String, String)>,
    headers: HeaderMap,
    NoteJson(body): NoteJson<UpdateNoteBody>,
) -> NoteResponse {
    let confirmed = authorise_note_write(&state, &headers, "PUT", body.confirm_sensitive, &id)?;
    let actor = NoteActor {
        caller: caller_marker(&headers),
        confirmed,
    };
    let svc = inbox(&state);
    let result = note_blocking(move || {
        let patch = NotePatch {
            note_type: body.note_type,
            title: body.title,
            body: body.body,
        };
        let written = svc.update_note_as(&id, &actor, &nid, &body.expected_hash, patch)?;
        log_confirmation(&id, &nid, &written.findings);
        Ok(written_json(&written.note, &written.notes))
    })
    .await?;
    note_outcome(result, StatusCode::OK)
}

/// The note list with the written note, as note writes answer.
fn written_json(note: &InboxNote, notes: &[InboxNote]) -> serde_json::Value {
    let mut v = notes_json(notes);
    v["note"] = serde_json::to_value(NoteWire::from(note)).unwrap_or_default();
    v
}

/// Runs a note write on a blocking thread (the validator blocks), keeping
/// its result for [`note_outcome`].
async fn note_blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, InboxServiceError> + Send + 'static,
) -> Result<Result<T, InboxServiceError>, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))
}

/// `DELETE /api/inbox/{id}/notes/{nid}?expectedListHash=` — remove a note;
/// the last one is cleared instead.
pub async fn delete_note(
    State(state): State<AppState>,
    Path((id, nid)): Path<(String, String)>,
    Query(params): Query<DeleteNoteParams>,
    headers: HeaderMap,
) -> NoteResponse {
    check(&headers, "DELETE")?;
    let caller = caller_marker(&headers);
    let svc = inbox(&state);
    let result = tokio::task::spawn_blocking(move || {
        svc.delete_note(&id, &caller, &nid, &params.expected_list_hash)
            .map(|notes| notes_json(&notes))
    })
    .await
    .map_err(|_| ApiError::new(500, "task panicked".to_string()))?;
    note_outcome(result, StatusCode::OK)
}

/// `?generation=g` on the version routes: which generation of a reused
/// note id. Absent means the live one, or the latest of a deleted note.
#[derive(Debug, Deserialize, Default)]
pub struct GenerationQuery {
    #[serde(default)]
    pub generation: Option<u32>,
}

/// `GET /api/inbox/{id}/notes/{nid}/versions` — one generation of the
/// note's committed versions, metadata only:
/// `[{version, generation, note_hash, sha256, at, author, caller, bytes,
/// kind, duplicate, withheld, withheld_reason}]`. A withheld version is
/// listed with its number, so numbers stay contiguous; a confirmed add's
/// marker is not a version and is never listed. Works for deleted notes.
/// Read under the item lock, so it matches the draft. Operator token only
/// (`require_operator`): agents hold the control token.
pub async fn list_note_versions(
    State(state): State<AppState>,
    Path((id, nid)): Path<(String, String)>,
    Query(query): Query<GenerationQuery>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    crate::operator_routes::require_operator(
        &state,
        &headers,
        "inbox.note.versions.list",
        Some(&id),
    )?;
    let svc = inbox(&state);
    let listed = note_blocking(move || svc.note_versions(&id, &nid, query.generation)).await??;
    Ok(Json(
        serde_json::to_value(listed.versions).unwrap_or_default(),
    ))
}

/// `GET /api/inbox/{id}/notes/{nid}/versions/{n}` — one earlier body, with
/// its metadata. Operator token only (`require_operator`): a body may hold
/// confirmed sensitive content. `status` is `kept` or `withheld`; a
/// withheld version has `body: null` and a `withheld_reason`.
pub async fn get_note_version(
    State(state): State<AppState>,
    Path((id, nid, n)): Path<(String, String, u32)>,
    Query(query): Query<GenerationQuery>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    crate::operator_routes::require_operator(
        &state,
        &headers,
        "inbox.note.version.read",
        Some(&id),
    )?;
    let svc = inbox(&state);
    let version = note_blocking(move || svc.note_version(&id, &nid, query.generation, n)).await??;
    Ok(Json(serde_json::to_value(version).unwrap_or_default()))
}

/// `GET /api/inbox/{id}/deleted-notes` — `[{note_id, generation, title,
/// deleted_at}]`, one row per generation that ended in a committed
/// `deleted` version. Read-only: there is no restore in v1. Operator token
/// only (`require_operator`).
pub async fn list_deleted_notes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    crate::operator_routes::require_operator(
        &state,
        &headers,
        "inbox.notes.deleted.list",
        Some(&id),
    )?;
    let svc = inbox(&state);
    let deleted = note_blocking(move || svc.deleted_notes(&id)).await??;
    Ok(Json(serde_json::to_value(deleted).unwrap_or_default()))
}

/// `POST /api/inbox/{id}/notes/reorder` — put the notes in a new order.
pub async fn reorder_notes(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ReorderNotesBody>,
) -> NoteResponse {
    check(&headers, "POST")?;
    let caller = caller_marker(&headers);
    let svc = inbox(&state);
    let result = tokio::task::spawn_blocking(move || {
        svc.reorder_notes(&id, &caller, &body.order, &body.expected_list_hash)
            .map(|notes| notes_json(&notes))
    })
    .await
    .map_err(|_| ApiError::new(500, "task panicked".to_string()))?;
    note_outcome(result, StatusCode::OK)
}

/// `GET /api/inbox/{id}/graph` — the item's worktrees, tracks, tasks and
/// dependencies ([`build_task_graph`]). Read-only and Host-checked like the
/// other inbox reads. Answers 304 when `If-None-Match` matches the etag, which
/// is computed from file stats before anything is parsed.
pub async fn get_graph(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    use common::services::task_graph::{GraphInput, build_task_graph, graph_etag};
    check(&headers, "GET")?;
    let if_none_match = headers
        .get(axum::http::header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim_matches('"').to_string());
    let svc = inbox(&state);
    let manager = state.manager.clone();
    let outcome = tokio::task::spawn_blocking(move || -> Result<_, InboxServiceError> {
        let draft = match svc.get(&id)?.0 {
            InboxDraftView::Parsed(d) => d,
            InboxDraftView::Raw { error, .. } => {
                return Err(InboxServiceError::Store(InboxStoreError::Unparsed {
                    id,
                    error,
                }));
            }
        };
        let requests = svc.list_requests(&id)?;
        let ports = crate::services::inbox_graph::ServerGraphPorts::new(manager);
        let input = GraphInput {
            draft_id: &id,
            conversions: &draft.frontmatter.conversions,
            requests: &requests,
            now: chrono::Utc::now().to_rfc3339(),
        };
        let etag = graph_etag(&input, &ports);
        if if_none_match.as_deref() == Some(etag.as_str()) {
            return Ok((etag, None));
        }
        Ok((etag, Some(build_task_graph(&input, &ports, &ports))))
    })
    .await
    .map_err(|_| ApiError::new(500, "task panicked".to_string()))??;
    let (etag, graph) = outcome;
    let etag_header = [(axum::http::header::ETAG, format!("\"{etag}\""))];
    Ok(match graph {
        None => (StatusCode::NOT_MODIFIED, etag_header).into_response(),
        Some(g) => (StatusCode::OK, etag_header, Json(g)).into_response(),
    })
}

/// `GET /api/inbox/{id}` — one draft, with its project link resolved.
pub async fn get_draft(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<DraftWire>, ApiError> {
    let svc = inbox(&state);
    let (view, link) = svc.get(&id)?;
    Ok(Json(DraftWire {
        closed_at: svc.closed_at(&id),
        ..to_wire(view, link)
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBody {
    pub title: String,
    /// `solution` creates a software-factory item; absent is a note.
    #[serde(default)]
    pub kind: Option<common::domain::solution::DraftKind>,
}

/// `POST /api/inbox` — a new, empty draft.
pub async fn create_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateBody>,
) -> Result<Json<DraftWire>, ApiError> {
    check(&headers, "POST")?;
    let draft = inbox(&state).create_kind(&body.title, body.kind.unwrap_or_default())?;
    Ok(Json(draft_to_wire(draft, None)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveBodyBody {
    pub expected_hash: String,
    pub body: String,
    /// Save despite a sensitive-content hit; needs the operator token (Q7).
    #[serde(default, rename = "confirm_sensitive", alias = "confirmSensitive")]
    pub confirm_sensitive: bool,
}

/// `PUT /api/inbox/{id}/body` — replace the body, gated on `expectedHash`.
/// A mismatch is a 409 and writes nothing. Notes the save adds or changes
/// are screened like a note write: diagrams are validated and every
/// changed note is scanned (Q7); unchanged notes are not re-checked. Every
/// changed note is versioned.
pub async fn save_draft_body(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<SaveBodyBody>,
) -> Result<Json<DraftWire>, ApiError> {
    let confirmed = authorise_note_write(&state, &headers, "PUT", body.confirm_sensitive, &id)?;
    let actor = NoteActor {
        caller: caller_marker(&headers),
        confirmed,
    };
    let svc = inbox(&state);
    let item = id.clone();
    let saved = note_blocking({
        let svc = svc.clone();
        move || svc.save_body_as(&id, &actor, &body.expected_hash, &body.body)
    })
    .await??;
    for (note_id, findings) in &saved.confirmed {
        log_confirmation(&item, note_id, findings);
    }
    let (_, link) = svc.get(&item)?;
    Ok(Json(draft_to_wire(saved.draft, link)))
}

/// Frontmatter edits the editor owns. `projectPath: null` unlinks; omitting the
/// field leaves the link alone.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PatchBody {
    pub title: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub project_path: Option<Option<String>>,
    pub status: Option<DraftStatus>,
}

/// Distinguish `"projectPath": null` (unlink) from an absent key (no change).
fn double_option<'de, D>(de: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(de)?))
}

/// `PATCH /api/inbox/{id}` — rename, (un)link a project, or drop.
pub async fn patch_draft(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<PatchBody>,
) -> Result<Json<DraftWire>, ApiError> {
    check(&headers, "PATCH")?;
    let svc = inbox(&state);

    if let Some(title) = body.title {
        svc.rename(&id, &title)?;
    }
    if let Some(project) = body.project_path {
        match project {
            Some(path) => {
                if !is_safe_project_path(&path) {
                    return Err(ApiError::new(400, format!("unsafe project path {path:?}")));
                }
                svc.link_project(&id, &path)?;
            }
            None => {
                svc.unlink_project(&id)?;
            }
        }
    }
    if let Some(status) = body.status {
        match status {
            DraftStatus::Dropped => {
                svc.drop_draft(&id)?;
            }
            // Promoted belongs to the conversion job, not to a client request.
            other => {
                return Err(ApiError::new(
                    400,
                    format!("status {other:?} is not settable here"),
                ));
            }
        }
    }

    let (view, link) = svc.get(&id)?;
    Ok(Json(to_wire(view, link)))
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeleteParams {
    pub confirmed: Option<bool>,
}

/// `DELETE /api/inbox/{id}` — remove the file. A promoted draft needs
/// `?confirmed=true`, otherwise this is a 409 and nothing is written.
pub async fn delete_draft(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(params): Query<DeleteParams>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check_item_write(&state, &headers, "DELETE", "inbox.delete", &id)?;
    inbox(&state).delete(&id, params.confirmed.unwrap_or(false))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `GET /api/inbox/session` — hands the SPA the control token it must send on
/// every mutating inbox call.
///
/// Safe over GET because this server mounts no CORS layer: a cross-origin page
/// can issue the request but the browser will not let it read the response. The
/// origin check is belt-and-braces, so the route fails closed if a permissive
/// CORS layer is ever added.
pub async fn inbox_session(headers: HeaderMap) -> Result<Json<serde_json::Value>, ApiError> {
    let header = |name: axum::http::HeaderName| -> Option<String> {
        headers.get(name)?.to_str().ok().map(str::to_string)
    };
    let host = header(axum::http::header::HOST).unwrap_or_default();
    check_host(&host)?;
    let self_origin = format!("http://{host}");
    if !origin_is_acceptable(
        header(axum::http::header::ORIGIN).as_deref(),
        header(axum::http::header::REFERER).as_deref(),
        &self_origin,
    ) {
        return Err(ApiError::new(
            403,
            "Cross-origin request refused".to_string(),
        ));
    }
    let token =
        crate::adapters::control_token::load_control_token().map_err(|e| ApiError::new(500, e))?;
    Ok(Json(serde_json::json!({ "token": token })))
}

// --- Conversion -----------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertBody {
    pub targets: Vec<ConversionTarget>,
}

/// `POST /api/inbox/{id}/convert` — start a fan-out, return its job id.
///
/// Returns immediately: `git worktree add` plus a tmux launch is multiple
/// seconds per target, far too long to hold a request open. Validation still
/// happens synchronously, so a bad request is a 400 here rather than a job that
/// fails a moment later.
pub async fn convert_draft(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ConvertBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "POST")?;
    let svc = inbox(&state);
    // A solution item reaches worktrees only through approved handovers.
    if let Ok((InboxDraftView::Parsed(d), _)) = svc.get(&id)
        && d.frontmatter.kind() == common::domain::solution::DraftKind::Solution
    {
        return Err(ApiError::coded(
            409,
            "approval_required",
            "A solution item is converted per project, after the operator approves the design and that project's handover.".to_string(),
        ));
    }

    // Validate before promising a job id. `convert` re-validates inside the
    // job, but a caller deserves the errors now, not by polling for them.
    let known: Vec<String> = state
        .manager
        .list()
        .iter()
        .map(|a| a.path.clone())
        .collect();
    let errors = validate_targets(&body.targets, &known);
    if !errors.is_empty() {
        let detail = errors
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(ApiError::new(400, detail));
    }
    // A draft that does not parse has no body to copy into a worktree.
    let (view, _) = svc.get(&id)?;

    // Advisory only — never a gate. A heuristic that can block work is a
    // heuristic that gets switched off.
    let mut advisories: Vec<Advisory> = Vec::new();
    if let InboxDraftView::Parsed(ref d) = view {
        advisories.extend(item_secret_advisories(&svc, &id, &d.body));
    }
    for target in &body.targets {
        let sandboxed = state
            .manager
            .list()
            .iter()
            .find(|a| a.path == target.project_path)
            .map(|a| {
                let config = a.config();
                // The profile a converted worktree will actually launch under.
                let profile = common::services::config_view::get_default_profile_name(&config);
                config
                    .profiles
                    .get(&profile)
                    .map(|p| common::domain::config::is_sandboxed(p.runtime))
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if let Some(warning) = sandbox_advisory(&target.branch, sandboxed) {
            advisories.push(warning);
        }
    }

    let job_id = state.inbox_jobs.start(&id, body.targets.len());
    let runner = ServerConversionRunner::new(state.clone());
    let jobs = state.inbox_jobs.clone();
    let targets = body.targets.clone();
    let draft_id = id.clone();
    let job = job_id.clone();
    let fill_state = state.clone();

    // Drafting instructions waits on the system agent, so it runs inside the
    // job, after the job id is returned. The fan-out itself is blocking (git,
    // tmux), so it then owns a blocking thread rather than stalling the
    // async runtime.
    tokio::spawn(async move {
        let targets = fill_missing_instructions(&fill_state, &draft_id, targets, &headers).await;
        let _ = tokio::task::spawn_blocking(move || {
        let span = tracing::info_span!("inbox_convert", job_id = %job, draft_id = %draft_id, targets = targets.len());
        let _enter = span.enter();
        match svc.convert_streaming(&draft_id, &targets, &runner, |outcome| {
            // The audit line: which draft produced which worktree, where, with
            // which agent, and when. Structured so it can be grepped after the
            // fact, which is the whole point of recording it.
            tracing::info!(
                audit = "inbox.convert.target",
                draft_id = %draft_id,
                branch = %outcome.branch,
                project = %outcome.project_path,
                agent = outcome.agent_id.as_deref().unwrap_or("default"),
                outcome = %outcome.outcome,
                at = %outcome.at,
                error = outcome.error.as_deref().unwrap_or(""),
                "inbox conversion target finished"
            );
            jobs.push_outcome(&job, outcome.clone());
        }) {
            Ok(_) => jobs.finish(&job),
            Err(e) => jobs.fail(&job, e.to_string()),
        }
    })
    .await;
    });

    Ok(Json(
        serde_json::json!({ "jobId": job_id, "advisories": advisories }),
    ))
}

/// The secret scan over a draft's body and its conversational events
/// (comments, requests, proposals, advice), redactions applied. Advisory
/// only: a log that cannot be read just scans the body.
fn item_secret_advisories(svc: &InboxService, id: &str, body: &str) -> Vec<Advisory> {
    use crate::domain::inbox_events::InboxEventKind;
    let bodies: Vec<String> = svc
        .events(id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| match e.kind {
            InboxEventKind::Comment { body, .. }
            | InboxEventKind::Proposal { body, .. }
            | InboxEventKind::Advice { body, .. } => Some(body),
            InboxEventKind::RequestOpened { title, body, .. } => Some(format!("{title}\n{body}")),
            _ => None,
        })
        .collect();
    let refs: Vec<&str> = bodies.iter().map(String::as_str).collect();
    scan_item_for_secrets(body, &refs)
}

/// `GET /api/inbox/jobs/{id}` — a job's state.
///
/// Exists for `sebenza-cli`, which is not a WebSocket client. An unknown id is
/// a 404, and since job ids are ULIDs that is the whole access check.
pub async fn get_conversion_job(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<JobSnapshot>, ApiError> {
    state
        .inbox_jobs
        .snapshot(&id)
        .map(Json)
        .ok_or_else(|| ApiError::new(404, "Unknown conversion job".to_string()))
}

/// `GET /api/inbox/{id}/conversions` — a draft's durable conversion history.
///
/// The job manager is in-memory and dies with the process, so after a restart
/// this is the only thing that still knows what a wave produced. It reads the
/// draft's own frontmatter, which is why each outcome is flushed as it happens.
pub async fn get_draft_conversions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let history = inbox(&state).conversion_history(&id)?;
    Ok(Json(serde_json::json!({ "conversions": history })))
}

/// `GET /api/inbox/jobs/{id}/stream` — live per-target progress.
///
/// The server's first non-project-prefixed WebSocket, because a conversion is
/// cross-project. An unknown id closes immediately: job ids are ULIDs, so that
/// is the access check, and this channel carries project paths and prompt text.
pub async fn ws_conversion_job(
    ws: WebSocketUpgrade,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Response {
    let Some(subscription) = state.inbox_jobs.subscribe(&id) else {
        return (StatusCode::NOT_FOUND, "Unknown conversion job").into_response();
    };
    ws.on_upgrade(move |socket| conversion_job_socket(socket, subscription))
}

async fn conversion_job_socket(mut socket: WebSocket, subscription: JobSubscription) {
    // Replay first: a client attaching after the first target finished would
    // otherwise never learn of it.
    let snapshot = subscription.snapshot;
    let already_finished = snapshot.finished;
    if let Ok(text) = serde_json::to_string(&serde_json::json!({
        "type": "snapshot",
        "snapshot": snapshot,
    })) && socket.send(Message::Text(text.into())).await.is_err()
    {
        return;
    }
    if already_finished {
        return;
    }

    let mut receiver = subscription.receiver;
    loop {
        match receiver.recv().await {
            Ok(event) => {
                let Ok(text) = serde_json::to_string(&event) else {
                    continue;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    return;
                }
                if matches!(event, JobEvent::Done { .. } | JobEvent::Failed { .. }) {
                    return;
                }
            }
            // Lagged: the snapshot route is authoritative, so drop rather than
            // stream a gap the client would silently treat as complete.
            Err(_) => return,
        }
    }
}

// --- Priority, comments and requests ---------------------------------------

/// The unauthenticated `X-Sebenza-Caller` marker (T-01), normalised.
fn caller_marker(headers: &HeaderMap) -> Option<String> {
    sanitize_caller_marker(
        headers
            .get("x-sebenza-caller")
            .and_then(|v| v.to_str().ok()),
    )
}

/// `PATCH /api/inbox/{id}/priority` — `{"priority": "P0"}` sets the operator
/// override; `{"priority": null}` clears it and hands control back to the
/// agent. The key is required, so an empty body cannot clear by accident.
pub async fn patch_priority(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<DraftWire>, ApiError> {
    check(&headers, "PATCH")?;
    let priority = match body.get("priority") {
        None => {
            return Err(ApiError::new(
                400,
                "priority is required; send null to clear the override".to_string(),
            ));
        }
        Some(serde_json::Value::Null) => None,
        Some(v) => Some(
            serde_json::from_value::<Priority>(v.clone())
                .map_err(|_| ApiError::new(400, format!("unknown priority {v}")))?,
        ),
    };
    let svc = inbox(&state);
    svc.set_priority(&id, priority, caller_marker(&headers))?;
    let (view, link) = svc.get(&id)?;
    Ok(Json(to_wire(view, link)))
}

/// `GET /api/inbox/{id}/comments` — the overall thread plus one per worktree.
pub async fn list_comments(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<CommentGroups>, ApiError> {
    Ok(Json(inbox(&state).list_comments(&id)?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostCommentBody {
    pub body: String,
    /// A worktree thread; absent or null posts to the overall thread.
    #[serde(default)]
    pub worktree: Option<WorktreeKey>,
    /// Paste a worktree-thread comment into that worktree's agent pane.
    /// Absent means yes; overall-thread comments are never pasted.
    #[serde(default)]
    pub deliver: Option<bool>,
}

/// `POST /api/inbox/{id}/comments` — an operator comment.
pub async fn post_comment(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<PostCommentBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "POST")?;
    let thread = body
        .worktree
        .map(Thread::Worktree)
        .unwrap_or(Thread::Overall);
    // The token holder is the operator as far as the server can tell; the
    // marker records what the caller claimed to be (T-01).
    let author = EventAuthor {
        caller: caller_marker(&headers),
        ..EventAuthor::operator()
    };
    let svc = inbox(&state);
    let deliver = body.deliver.unwrap_or(true);
    let text = body.body;
    let comment_id = id.clone();
    let (event, _) = tokio::task::spawn_blocking({
        let svc = svc.clone();
        move || svc.post_operator_comment(&comment_id, author, thread, &text, deliver)
    })
    .await
    .map_err(|_| ApiError::new(500, "task panicked".to_string()))??;
    Ok(Json(
        serde_json::json!({ "comment": comment_with_delivery(&svc, &id, &event) }),
    ))
}

/// `POST /api/inbox/{id}/comments/{eventId}/redeliver` — retry pasting an
/// operator comment whose delivery failed.
pub async fn redeliver_comment(
    State(state): State<AppState>,
    Path((id, event_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "POST")?;
    let caller = caller_marker(&headers);
    let svc = inbox(&state);
    let (item, target) = (id.clone(), event_id.clone());
    tokio::task::spawn_blocking({
        let svc = svc.clone();
        move || svc.redeliver_comment(&item, &target, caller)
    })
    .await
    .map_err(|_| ApiError::new(500, "task panicked".to_string()))??;
    let comment = svc
        .events(&id)?
        .into_iter()
        .find(|e| e.event_id == event_id)
        .map(|e| comment_with_delivery(&svc, &id, &e));
    Ok(Json(serde_json::json!({ "comment": comment })))
}

/// The thread row for `event` as `list_comments` shows it, delivery state
/// included; falls back to the bare view if the threads cannot be read.
fn comment_with_delivery(
    svc: &InboxService,
    id: &str,
    event: &InboxEvent,
) -> Option<common::services::inbox_service::CommentView> {
    svc.list_comments(id)
        .ok()
        .and_then(|groups| {
            groups
                .overall
                .into_iter()
                .chain(groups.worktrees.into_iter().flat_map(|g| g.comments))
                .find(|c| c.event_id == event.event_id)
        })
        .or_else(|| svc.comment_view(event))
}

#[derive(Debug, Deserialize, Default)]
pub struct RequestListQuery {
    /// `unanswered | answered | dismissed | all` (default `all`).
    #[serde(default)]
    pub filter: Option<String>,
}

/// `GET /api/inbox/{id}/requests[?filter=…]` — requests folded from the log,
/// each with its archived flag, notice state, summary and timestamps (FR-05).
pub async fn list_requests(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<RequestListQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let filter = match q.filter.as_deref() {
        None => RequestFilter::All,
        Some(s) => RequestFilter::parse(s).ok_or_else(|| {
            ApiError::new(
                400,
                "filter must be unanswered, answered, dismissed or all".to_string(),
            )
        })?,
    };
    let requests = inbox(&state).list_requests_filtered(&id, filter)?;
    Ok(Json(serde_json::json!({ "requests": requests })))
}

/// `GET /api/inbox/{id}/requests/{rid}/history` — the request, its answers
/// and its ordered events (FR-07).
pub async fn request_history(
    State(state): State<AppState>,
    Path((id, rid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check_read(&headers)?;
    let history = inbox(&state).request_history(&id, &rid)?;
    Ok(Json(serde_json::json!({ "history": history })))
}

/// `POST /api/inbox/{id}/requests/{rid}/dismiss` — operator only (NFR-05).
/// The actor is the presented credential, never anything in the body.
pub async fn dismiss_request(
    State(state): State<AppState>,
    Path((id, rid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = crate::operator_routes::require_operator(
        &state,
        &headers,
        "inbox.request.dismissed",
        Some(&id),
    )?;
    let svc = inbox(&state);
    let request = blocking(move || svc.dismiss_request(&id, &rid, class)).await?;
    crate::services::notice_dispatcher::kick(state.inbox.clone());
    Ok(Json(serde_json::json!({ "request": request })))
}

/// `POST /api/inbox/{id}/requests/{rid}/archive` — operator only.
pub async fn archive_request(
    State(state): State<AppState>,
    Path((id, rid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = crate::operator_routes::require_operator(
        &state,
        &headers,
        "inbox.request.archived",
        Some(&id),
    )?;
    let svc = inbox(&state);
    let request = blocking(move || svc.archive_request(&id, &rid, class)).await?;
    Ok(Json(serde_json::json!({ "request": request })))
}

/// `POST /api/inbox/{id}/requests/{rid}/notice/retry` — operator only; a
/// manual attempt on a failed dismissal notice.
pub async fn retry_notice(
    State(state): State<AppState>,
    Path((id, rid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = crate::operator_routes::require_operator(
        &state,
        &headers,
        "inbox.notice.retry",
        Some(&id),
    )?;
    let svc = inbox(&state);
    let request = blocking(move || svc.retry_notice(&id, &rid, class)).await?;
    Ok(Json(serde_json::json!({ "request": request })))
}

// --- Decisions, triage retry, agent jobs and redaction ------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmBody {
    /// The edited or operator-authored text; absent confirms the proposal.
    #[serde(default)]
    pub body: Option<String>,
    /// `content_hash` of the text the operator was shown (T-12).
    pub content_hash: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RejectBody {
    pub reason: String,
}

impl From<EnqueueError> for ApiError {
    fn from(err: EnqueueError) -> Self {
        let status = match err {
            EnqueueError::Disabled | EnqueueError::NoRuntime => 503,
            EnqueueError::QueueFull(_) => 429,
            EnqueueError::Invalid(_) => 400,
            EnqueueError::UnknownRequest(_) => 404,
            EnqueueError::NotRetryable(_) => 409,
        };
        ApiError::new(status, err.to_string())
    }
}

/// Run a blocking inbox call off the async runtime. Confirm and redeliver
/// paste through tmux, so they must not stall a runtime thread.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, InboxServiceError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))?
        .map_err(ApiError::from)
}

/// The read-side guard for routes that carry agent output: the Host
/// allowlist and, when a browser names an origin, the same-origin check.
/// Reads need no token, like every other inbox GET.
pub(crate) fn check_read(headers: &HeaderMap) -> Result<(), ApiError> {
    let header = |name: axum::http::HeaderName| -> Option<String> {
        headers.get(name)?.to_str().ok().map(str::to_string)
    };
    let host = header(axum::http::header::HOST).unwrap_or_default();
    check_host(&host)?;
    if origin_is_acceptable(
        header(axum::http::header::ORIGIN).as_deref(),
        header(axum::http::header::REFERER).as_deref(),
        &format!("http://{host}"),
    ) {
        Ok(())
    } else {
        Err(ApiError::new(
            403,
            "Cross-origin request refused".to_string(),
        ))
    }
}

/// `POST /api/inbox/{id}/requests/{rid}/confirm` — confirm and deliver.
///
/// `contentHash` binds the confirm to the text the operator was shown (the
/// proposal, or the authored `body` when there is none); a stale hash is a
/// 409 and nothing is delivered (T-12). The control token is the only
/// credential, so a worktree agent holding it is accepted here too; the
/// audit records its unauthenticated caller marker (T-01, accepted).
pub async fn confirm_request(
    State(state): State<AppState>,
    Path((id, rid)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<ConfirmBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    // A solution problem's answer steers the design, so only the operator
    // may confirm it, and the audit caller is the credential, not the header.
    let problem = inbox(&state)
        .request(&id, &rid)
        .map(|r| r.origin == common::domain::solution::RequestOrigin::SolutionProblem)
        .unwrap_or(false);
    let operator = if problem {
        Some(crate::operator_routes::require_operator(
            &state,
            &headers,
            "inbox.problem.confirmed",
            Some(&id),
        )?)
    } else {
        check(&headers, "POST")?;
        None
    };
    let caller = match operator {
        Some(class) => Some(class.as_str().to_string()),
        None => caller_marker(&headers),
    };
    let svc = inbox(&state);
    let request = blocking(move || {
        let request =
            svc.confirm_resolution(&id, &rid, body.body.as_deref(), &body.content_hash, caller)?;
        if let Some(class) = operator {
            let hash = request.content_hash.clone();
            svc.record_gated_action(&id, "inbox.problem.confirmed", class, hash.as_deref())?;
        }
        Ok(request)
    })
    .await?;
    Ok(Json(serde_json::json!({ "request": request })))
}

/// `POST /api/inbox/{id}/requests/{rid}/reject` — back to open, with a reason.
pub async fn reject_request(
    State(state): State<AppState>,
    Path((id, rid)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<RejectBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "POST")?;
    let caller = caller_marker(&headers);
    let svc = inbox(&state);
    let request = blocking(move || svc.reject_request(&id, &rid, &body.reason, caller)).await?;
    Ok(Json(serde_json::json!({ "request": request })))
}

/// `POST /api/inbox/{id}/requests/{rid}/redeliver` — retry a failed delivery.
pub async fn redeliver_request(
    State(state): State<AppState>,
    Path((id, rid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "POST")?;
    let caller = caller_marker(&headers);
    let svc = inbox(&state);
    let request = blocking(move || svc.redeliver(&id, &rid, caller)).await?;
    Ok(Json(serde_json::json!({ "request": request })))
}

/// `POST /api/inbox/{id}/requests/{rid}/retry-triage` — re-run triage on an
/// open (typically flagged) request as its next attempt.
pub async fn retry_triage(
    State(state): State<AppState>,
    Path((id, rid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "POST")?;
    let agent = state.system_agent.clone();
    let job_id = tokio::task::spawn_blocking(move || agent.retry_triage(&id, &rid))
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))??;
    Ok(Json(serde_json::json!({ "jobId": job_id })))
}

/// `GET /api/inbox/{id}/agent/jobs/{jobId}` — one system-agent job. A job
/// of another item is a 404, as is an unknown or expired id.
pub async fn get_agent_job(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<JobRecord>, ApiError> {
    check_read(&headers)?;
    state
        .system_agent
        .job(&job_id)
        .filter(|j| j.draft_id == id)
        .map(Json)
        .ok_or_else(|| ApiError::new(404, "Unknown system agent job".to_string()))
}

/// `GET /api/inbox/{id}/agent/stream` — a WebSocket of `inbox.job` events
/// for one item: each of its known jobs first, then every state change.
pub async fn ws_agent_jobs(
    ws: WebSocketUpgrade,
    Path(id): Path<String>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Response {
    if let Err(e) = check_read(&headers) {
        return e.into_response();
    }
    let agent = state.system_agent.clone();
    ws.on_upgrade(move |socket| agent_job_socket(socket, agent, id))
}

fn job_event(job: &JobRecord) -> Option<String> {
    serde_json::to_string(&serde_json::json!({ "type": "inbox.job", "job": job })).ok()
}

async fn agent_job_socket(
    mut socket: WebSocket,
    agent: Arc<crate::services::system_agent::SystemAgentService>,
    draft_id: String,
) {
    // Subscribe before the snapshot, so a change between the two is not lost.
    let mut updates = agent.subscribe();
    let snapshot = |agent: &crate::services::system_agent::SystemAgentService| {
        agent
            .jobs_for(&draft_id)
            .iter()
            .filter_map(job_event)
            .collect::<Vec<_>>()
    };
    for text in snapshot(&agent) {
        if socket.send(Message::Text(text.into())).await.is_err() {
            return;
        }
    }
    loop {
        tokio::select! {
            update = updates.recv() => {
                let texts = match update {
                    Ok(job) if job.draft_id == draft_id => job_event(&job).into_iter().collect(),
                    Ok(_) => continue,
                    // Lagged: resend the item's jobs rather than leave a gap.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => snapshot(&agent),
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                };
                for text in texts {
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
            }
            incoming = socket.recv() => {
                if !matches!(incoming, Some(Ok(_))) {
                    return;
                }
            }
        }
    }
}

// --- Draft help and conversion instructions ---------------------------------

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DraftHelpBody {
    /// Optional steer for the proposal ("make it shorter").
    #[serde(default)]
    pub instruction: Option<String>,
    /// The note to improve; absent means the whole item.
    #[serde(default)]
    pub note_id: Option<String>,
}

/// `POST /api/inbox/{id}/agent/draft-help` — queue a draft-help job and return
/// its id. The proposal arrives on the job (GET or WS); it is never written to
/// the draft. Applying it is the hash-gated `PUT …/body` (FR-29).
pub async fn draft_help(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<DraftHelpBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    use crate::services::system_agent::JobInput;
    use crate::services::system_agent::output::MAX_NOTE_BYTES;
    check(&headers, "POST")?;
    let note_id = body.note_id.filter(|n| !n.trim().is_empty());
    let instruction = body
        .instruction
        .map(|i| i.trim().to_string())
        .filter(|i| !i.is_empty());
    if instruction
        .as_ref()
        .is_some_and(|i| i.len() > MAX_NOTE_BYTES)
    {
        return Err(ApiError::new(
            400,
            format!("instruction exceeds {MAX_NOTE_BYTES} bytes"),
        ));
    }
    // An unknown draft is a 404 here rather than the queue's 400.
    inbox(&state).get(&id)?;
    let agent = state.system_agent.clone();
    let draft_id = id.clone();
    let job_id = tokio::task::spawn_blocking(move || {
        agent.enqueue(
            &draft_id,
            JobInput::DraftHelp {
                instruction,
                note_id,
            },
        )
    })
    .await
    .map_err(|_| ApiError::new(500, "task panicked".to_string()))??;
    tracing::info!(
        audit = "inbox.agent.draft_help",
        draft_id = %id,
        job_id = %job_id,
        caller = caller_marker(&headers).as_deref().unwrap_or(""),
        "draft help requested"
    );
    Ok(Json(serde_json::json!({ "jobId": job_id })))
}

/// One target the dialog wants an instruction for.
#[derive(Debug, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct InstructionTargetBody {
    /// Absolute path of a registered project.
    pub project: String,
    pub branch: String,
    /// The operator's prompt so far; may be empty.
    #[serde(default)]
    pub prompt: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertInstructionsBody {
    pub targets: Vec<InstructionTargetBody>,
}

/// One target's instruction, for the dialog to show and the operator to edit.
#[derive(Debug, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstructionTargetWire {
    pub project: String,
    pub branch: String,
    /// How the agent was asked about this target (`<project name>/<branch>`).
    pub key: String,
    /// `None` when the agent was unavailable or failed: convert with the
    /// operator prompt alone (UC-07a).
    pub system_instruction: Option<String>,
    /// The project has `.ai/sebenza/index.md`, so architect-first can run.
    pub sebenza_workspace: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertInstructionsResponse {
    pub job_id: Option<String>,
    /// `succeeded`, `failed`, `unavailable` or `pending`.
    pub status: &'static str,
    /// True when no instruction is coming: convert with the operator prompt.
    pub fallback: bool,
    pub error: Option<String>,
    pub targets: Vec<InstructionTargetWire>,
    pub advisories: Vec<Advisory>,
}

/// How each target is named to the agent: `<project dir name>/<branch>`,
/// or the full path where two targets would share a short name.
fn instruction_keys(targets: &[InstructionTargetBody]) -> Vec<String> {
    let short: Vec<String> = targets
        .iter()
        .map(|t| {
            let name = std::path::Path::new(&t.project)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| t.project.clone());
            format!("{name}/{}", t.branch)
        })
        .collect();
    short
        .iter()
        .zip(targets)
        .map(|(key, t)| {
            if short.iter().filter(|k| *k == key).count() > 1 {
                format!("{}/{}", t.project.trim_end_matches('/'), t.branch)
            } else {
                key.clone()
            }
        })
        .collect()
}

/// Longest the route waits for the instruction job past its own timeout.
const INSTRUCTIONS_WAIT_SLACK_SECS: u64 = 15;
/// Longest the route ever holds a request open.
const INSTRUCTIONS_WAIT_CAP_SECS: u64 = 300;

/// `POST /api/inbox/{id}/convert/instructions` — ask the system agent for a
/// `systemInstruction` per target (FR-30), drawn from the item and its
/// comments, for the convert dialog to show and the operator to edit.
///
/// Waits for the job, bounded by the agent's timeout plus slack, because
/// the dialog has nothing to show until it ends. The answer is always a 200
/// with a `status`:
/// - `succeeded`: each target carries its `systemInstruction`;
/// - `unavailable` (agent disabled, not running, or its queue is full) or
///   `failed`: `fallback` is true and every instruction is null; convert
///   with the operator prompt alone (UC-07a);
/// - `pending`: the bound elapsed first; follow `jobId` on
///   `GET …/agent/jobs/{jobId}` or the agent stream, whose convert output
///   names each target by its `key`.
///
/// Nothing is written: the instructions reach a worktree only when the
/// operator submits them with the convert request.
pub async fn convert_instructions(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ConvertInstructionsBody>,
) -> Result<Json<ConvertInstructionsResponse>, ApiError> {
    use crate::services::inbox_convert::TargetError;
    check(&headers, "POST")?;
    let svc = inbox(&state);
    let draft = match svc.get(&id)?.0 {
        InboxDraftView::Parsed(d) => d,
        InboxDraftView::Raw { .. } => {
            return Err(ApiError::new(422, "the draft does not parse".to_string()));
        }
    };

    // The operator may ask before writing a prompt; everything else is
    // checked exactly as convert will check it.
    let known: Vec<String> = state
        .manager
        .list()
        .iter()
        .map(|a| a.path.clone())
        .collect();
    let as_targets: Vec<ConversionTarget> = body
        .targets
        .iter()
        .map(|t| ConversionTarget {
            project_path: t.project.clone(),
            branch: t.branch.clone(),
            prompt: t.prompt.clone(),
            ..Default::default()
        })
        .collect();
    let errors: Vec<String> = validate_targets(&as_targets, &known)
        .into_iter()
        .filter(|e| !matches!(e, TargetError::EmptyPrompt { .. }))
        .map(|e| e.to_string())
        .collect();
    if !errors.is_empty() {
        return Err(ApiError::new(400, errors.join("; ")));
    }

    let advisories = item_secret_advisories(&svc, &id, &draft.body);
    let drafted = draft_system_instructions(&state, &id, &body.targets, &headers).await?;
    Ok(Json(ConvertInstructionsResponse {
        job_id: drafted.job_id,
        status: drafted.status,
        fallback: drafted.fallback,
        error: drafted.error,
        targets: drafted.targets,
        advisories,
    }))
}

/// What one round of instruction drafting produced.
struct DraftedInstructions {
    job_id: Option<String>,
    status: &'static str,
    fallback: bool,
    error: Option<String>,
    targets: Vec<InstructionTargetWire>,
}

/// Ask the item's system agent for one instruction per target and wait for
/// it, bounded. Never fails for agent reasons: an unavailable agent, a failed
/// job, or the bound elapsing each come back as a status with no
/// instructions, so convert can proceed without them (UC-07a).
async fn draft_system_instructions(
    state: &AppState,
    id: &str,
    body_targets: &[InstructionTargetBody],
    headers: &HeaderMap,
) -> Result<DraftedInstructions, ApiError> {
    use crate::services::inbox_convert::SEBENZA_INDEX_REL_PATH;
    use crate::services::system_agent::{JobInput, JobOutput, JobStatus};
    let keys = instruction_keys(body_targets);
    let mut targets: Vec<InstructionTargetWire> = body_targets
        .iter()
        .zip(&keys)
        .map(|(t, key)| InstructionTargetWire {
            project: t.project.clone(),
            branch: t.branch.clone(),
            key: key.clone(),
            system_instruction: None,
            sebenza_workspace: std::path::Path::new(&t.project)
                .join(SEBENZA_INDEX_REL_PATH)
                .is_file(),
        })
        .collect();
    let respond = |job_id, status, fallback, error, targets| DraftedInstructions {
        job_id,
        status,
        fallback,
        error,
        targets,
    };

    let operator_prompt = body_targets
        .iter()
        .zip(&keys)
        .filter(|(t, _)| !t.prompt.trim().is_empty())
        .map(|(t, key)| format!("{key}: {}", t.prompt.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    let input = JobInput::Convert {
        targets: keys.clone(),
        operator_prompt: (!operator_prompt.is_empty()).then_some(operator_prompt),
    };
    let agent = state.system_agent.clone();
    let draft_id = id.to_string();
    let enqueued = tokio::task::spawn_blocking(move || agent.enqueue(&draft_id, input))
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))?;
    let job_id = match enqueued {
        Ok(job_id) => job_id,
        Err(
            e @ (EnqueueError::Disabled | EnqueueError::NoRuntime | EnqueueError::QueueFull(_)),
        ) => {
            tracing::info!(draft_id = %id, "convert instructions unavailable: {e}");
            return Ok(respond(
                None,
                "unavailable",
                true,
                Some(e.to_string()),
                targets,
            ));
        }
        Err(e) => return Err(e.into()),
    };
    tracing::info!(
        audit = "inbox.agent.convert_instructions",
        draft_id = %id,
        job_id = %job_id,
        targets = keys.len(),
        caller = caller_marker(headers).as_deref().unwrap_or(""),
        "convert instructions requested"
    );

    let bound = std::time::Duration::from_secs(
        state
            .system_agent
            .config()
            .timeout_secs
            .saturating_add(INSTRUCTIONS_WAIT_SLACK_SECS)
            .min(INSTRUCTIONS_WAIT_CAP_SECS),
    );
    let job = match tokio::time::timeout(bound, state.system_agent.wait(&job_id)).await {
        Ok(Some(job)) => job,
        Ok(None) => {
            return Ok(respond(
                Some(job_id),
                "failed",
                true,
                Some("the instruction job was lost".to_string()),
                targets,
            ));
        }
        Err(_) => return Ok(respond(Some(job_id), "pending", false, None, targets)),
    };
    match (job.status, &job.output) {
        (JobStatus::Succeeded, Some(JobOutput::Convert(out))) => {
            for target in &mut targets {
                target.system_instruction = out
                    .targets
                    .iter()
                    .find(|o| o.project == target.key)
                    .map(|o| o.system_instruction.clone());
            }
            Ok(respond(Some(job_id), "succeeded", false, None, targets))
        }
        _ => Ok(respond(
            Some(job_id),
            "failed",
            true,
            Some(
                job.error
                    .unwrap_or_else(|| "the instruction job produced no instructions".into()),
            ),
            targets,
        )),
    }
}

/// Fill in a system instruction for every target the operator did not
/// review one for, so a plain "Create" still briefs each worktree from the
/// item (UC-07). Targets that already carry one keep it; on any agent failure
/// the targets are returned unchanged and conversion proceeds (UC-07a).
async fn fill_missing_instructions(
    state: &AppState,
    id: &str,
    mut targets: Vec<ConversionTarget>,
    headers: &HeaderMap,
) -> Vec<ConversionTarget> {
    let missing: Vec<usize> = targets
        .iter()
        .enumerate()
        .filter(|(_, t)| t.system_instruction.is_none())
        .map(|(i, _)| i)
        .collect();
    if missing.is_empty() {
        return targets;
    }
    let ask: Vec<InstructionTargetBody> = missing
        .iter()
        .map(|&i| InstructionTargetBody {
            project: targets[i].project_path.clone(),
            branch: targets[i].branch.clone(),
            prompt: targets[i].prompt.clone(),
        })
        .collect();
    match draft_system_instructions(state, id, &ask, headers).await {
        Ok(drafted) => {
            if drafted.status != "succeeded" {
                tracing::info!(
                    draft_id = %id,
                    status = drafted.status,
                    error = drafted.error.as_deref().unwrap_or(""),
                    "convert: no system instructions, launching with the item note and operator prompt"
                );
            }
            for (&i, wire) in missing.iter().zip(drafted.targets) {
                targets[i].system_instruction = wire.system_instruction;
            }
        }
        Err(e) => {
            tracing::warn!(draft_id = %id, "convert: drafting instructions failed: {}", e.message)
        }
    }
    targets
}

/// `POST /api/inbox/{id}/comments/{eventId}/redact` — tombstone a comment,
/// request, proposal or advice body (FR-11). The original line stays in the
/// log; every read masks it. Redacting twice returns the first tombstone.
pub async fn redact_comment(
    State(state): State<AppState>,
    Path((id, event_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check_item_write(&state, &headers, "POST", "inbox.comment.redact", &id)?;
    let caller = caller_marker(&headers);
    let svc = inbox(&state);
    let target = event_id.clone();
    let tombstone = blocking(move || svc.redact(&id, &target, caller)).await?;
    Ok(Json(serde_json::json!({
        "eventId": tombstone.event_id,
        "targetEventId": event_id,
    })))
}

/// Handle a `/api/runtime/events` body if it is inbox ingress
/// (`sebenza-agentctl request|comment`). `None` when it is an ordinary
/// runtime event. The bearer check has already happened.
pub async fn inbox_runtime_event(
    state: &AppState,
    raw: &serde_json::Value,
) -> Option<Result<Json<serde_json::Value>, ApiError>> {
    let ingress = match parse_worktree_ingress(raw)? {
        Ok(ingress) => ingress,
        Err(msg) => return Some(Err(ApiError::new(400, msg))),
    };
    let svc = inbox(state);
    let draft_id = ingress.draft_id.clone();
    let outcome = tokio::task::spawn_blocking(move || svc.ingest(&ingress)).await;
    Some(match outcome {
        Err(_) => Err(ApiError::new(500, "task panicked".to_string())),
        Ok(Err(e)) => Err(e.into()),
        Ok(Ok(event)) => {
            notify_request_opened(state, &draft_id, &event);
            Ok(Json(serde_json::json!({
                "ok": true,
                "eventId": event.event_id,
                "requestId": request_id_of(&event.kind),
            })))
        }
    })
}

/// Tell the operator a worktree agent is waiting on them: a notification on
/// the project that owns the worktree, linking to the item. The text names the
/// item, branch and request title only; the body may hold PHI and stays in the
/// item (NFR-02). A project the server does not serve gets no notification;
/// the item's count and the Inbox badge still show the request.
fn notify_request_opened(state: &AppState, draft_id: &str, event: &InboxEvent) {
    let InboxEventKind::RequestOpened {
        worktree, title, ..
    } = &event.kind
    else {
        return;
    };
    let Some(app) = state.manager.get_by_path(&worktree.project) else {
        return;
    };
    let item_title = match inbox(state).get(draft_id) {
        Ok((InboxDraftView::Parsed(draft), _)) => draft.frontmatter.title,
        _ => String::new(),
    };
    app.notifications
        .record_inbox_request(&worktree.branch, &item_title, title, draft_id);
}

#[cfg(test)]
mod tests {
    //! Route-level tests: each handler is driven directly with a tempdir
    //! store, a pinned control token, and a capturing audit sink, so nothing
    //! touches `~/.ai/sebenza` or the operator's real token.

    use super::*;
    use crate::adapters::inbox_store::{FrontmatterAuthor, FrontmatterPatch, InboxStore};
    use crate::adapters::projects_registry::ProjectsRegistry;
    use crate::domain::inbox_events::{AuthorKind, InboxEventKind};
    use crate::services::inbox_convert::ConversionOutcome;
    use crate::services::inbox_limits::{InboxLimits, RateLimit};
    use crate::services::inbox_service::{AuditRecord, AuditSink};
    use axum::http::HeaderValue;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const TOKEN: &str = "route-test-token";
    const HOST: &str = "127.0.0.1:5111";
    static SEQ: AtomicUsize = AtomicUsize::new(0);

    #[derive(Default)]
    struct Captured(Mutex<Vec<AuditRecord>>);
    impl AuditSink for Captured {
        fn record(&self, r: &AuditRecord) {
            self.0.lock().unwrap().push(r.clone());
        }
    }

    /// Records every paste; never touches tmux.
    #[derive(Default)]
    struct FakePane(Mutex<Vec<(crate::domain::inbox_events::WorktreeKey, String)>>);
    impl common::services::resolution_delivery::PaneSink for FakePane {
        fn send(
            &self,
            worktree: &crate::domain::inbox_events::WorktreeKey,
            text: &str,
        ) -> Result<(), String> {
            self.0
                .lock()
                .unwrap()
                .push((worktree.clone(), text.to_string()));
            Ok(())
        }
    }

    struct Fixture {
        state: AppState,
        store: InboxStore,
        audit: Arc<Captured>,
        pane: Arc<FakePane>,
        base: std::path::PathBuf,
        /// The stub agent's directory, when the system agent is enabled.
        stub_dir: Option<std::path::PathBuf>,
    }

    fn fixture_with(limits: InboxLimits) -> Fixture {
        fixture_inner(limits, None)
    }

    /// A fixture whose system agent is enabled and runs the stub CLI in
    /// `mode`, with the production result sink.
    fn agent_fixture(mode: &str) -> Fixture {
        fixture_inner(InboxLimits::default(), Some(mode))
    }

    fn fixture_inner(limits: InboxLimits, agent_mode: Option<&str>) -> Fixture {
        crate::adapters::control_token::pin_control_token(TOKEN);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("sebenza-inbox-routes-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("temp base");
        let audit = Arc::new(Captured::default());
        let inbox = InboxService::new(
            InboxStore::with_dir(base.join("inbox")),
            ProjectsRegistry::with_file(base.join("projects.json")),
        )
        .with_limits(limits)
        .with_audit_sink(audit.clone());
        let pane = Arc::new(FakePane::default());
        inbox.set_pane_sink(pane.clone());
        let inbox = Arc::new(inbox);
        let agent_stream = Arc::new(crate::services::agent_stream::AgentStreamManager::new());
        // Disabled unless asked: then only ever the stub CLI.
        let (agent_config, agent_options, stub_dir) = match agent_mode {
            Some(mode) => {
                let (c, o, dir) = crate::services::system_agent::stub_agent_for_tests(&base, mode);
                (c, o, Some(dir))
            }
            None => (Default::default(), Default::default(), None),
        };
        let system_agent = crate::services::system_agent::SystemAgentService::new(
            agent_config,
            inbox.clone(),
            agent_stream.clone(),
            agent_options,
        );
        if stub_dir.is_some() {
            system_agent.set_sink(Arc::new(
                crate::services::system_agent::apply::TriageApplier::new(inbox.clone()),
            ));
        }
        let factory = Arc::new(crate::operator_routes::FactorySettings::new(
            base.join("sebenza.yaml"),
        ));
        let inbox_for_solution = inbox.clone();
        let library = Arc::new(
            common::services::diagram_library::DiagramLibraryService::new(
                common::adapters::diagram_library_store::LibraryStore::with_dir(
                    base.join("diagram-library"),
                ),
            ),
        );
        let diagrams = Arc::new(common::services::diagram_space::DiagramSpaceService::new(
            common::adapters::diagram_space_store::DiagramStore::with_dir(base.join("diagrams")),
        ));
        let state = AppState {
            manager: Arc::new(crate::services::project_manager::ProjectManager::new(
                ProjectsRegistry::with_file(base.join("server-projects.json")),
                "http://127.0.0.1:5111".into(),
            )),
            terminal: Arc::new(crate::adapters::terminal::TerminalManager::new(0)),
            agent_stream,
            project_inits: Arc::new(
                crate::services::project_init_service::ProjectInitTracker::new(),
            ),
            inbox,
            inbox_jobs: Arc::new(crate::services::inbox_jobs::ConversionJobManager::new()),
            system_agent,
            operator: Arc::new(crate::operator_auth::OperatorAuth::new()),
            factory: factory.clone(),
            solution: Arc::new(crate::services::solution::SolutionService::new(
                inbox_for_solution.clone(),
                Arc::new(crate::services::role_runner::test_runner(&base)),
                factory.clone(),
            )),
            reviews: Arc::new(crate::services::project_review::ProjectReviewService::new(
                inbox_for_solution.clone(),
                Arc::new(crate::services::role_runner::test_runner(&base)),
                factory.clone(),
                base.join("snapshots"),
            )),
            chat_gate: Arc::new(crate::services::chat::gate::ChatGate::new(
                Default::default(),
                std::env::temp_dir().join(format!("sebenza-chat-test-{}", std::process::id())),
            )),
            completion: Arc::new(
                crate::services::track_completion::TrackCompletionService::new(
                    base.join("reviews"),
                ),
            ),
            diagram_chat: crate::services::diagram_chat::chat_tests::test_service(
                &base,
                diagrams.clone(),
                library.clone(),
                factory.clone(),
            ),
            library,
            diagrams,
            frontend_dist: None,
        };
        Fixture {
            state,
            store: InboxStore::with_dir(base.join("inbox")),
            audit,
            pane,
            base,
            stub_dir,
        }
    }

    fn fixture() -> Fixture {
        fixture_with(InboxLimits::default())
    }

    /// A same-origin, token-bearing request, as the SPA sends it.
    fn good_headers() -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(
            "authorization",
            HeaderValue::from_static("Bearer route-test-token"),
        );
        h.insert("host", HeaderValue::from_static(HOST));
        h.insert("origin", HeaderValue::from_static("http://127.0.0.1:5111"));
        h
    }

    fn without(mut h: HeaderMap, name: &str) -> HeaderMap {
        h.remove(name);
        h
    }

    fn with(mut h: HeaderMap, name: &'static str, value: &'static str) -> HeaderMap {
        h.insert(name, HeaderValue::from_static(value));
        h
    }

    fn new_draft(f: &Fixture) -> String {
        f.state.inbox.create("Idea").expect("create").id
    }

    fn convert_into(f: &Fixture, id: &str, project: &str, branch: &str, path: &str) {
        let target = crate::services::inbox_convert::ConversionTarget {
            agent_model: None,
            reviewer: None,
            project_path: project.into(),
            branch: branch.into(),
            base_branch: None,
            agent_id: None,
            prompt: "go".into(),
            system_instruction: None,
            architect_first: None,
        };
        let mut all = match f.store.get(id).expect("get") {
            InboxDraftView::Parsed(d) => d.frontmatter.conversions,
            _ => panic!("unparsed"),
        };
        all.push(
            serde_yaml::to_value(ConversionOutcome::created(&target, path.into(), "t".into()))
                .unwrap(),
        );
        f.store
            .merge_frontmatter(
                id,
                FrontmatterAuthor::Job,
                FrontmatterPatch {
                    conversions: Some(all),
                    ..Default::default()
                },
            )
            .expect("record conversion");
    }

    fn converted(f: &Fixture) -> String {
        let id = new_draft(f);
        convert_into(f, &id, "/code/acme-demo", "feat-x", "/wt/acme-demo/feat-x");
        id
    }

    async fn patch(
        f: &Fixture,
        id: &str,
        h: HeaderMap,
        body: serde_json::Value,
    ) -> Result<DraftWire, ApiError> {
        patch_priority(State(f.state.clone()), Path(id.to_string()), h, Json(body))
            .await
            .map(|Json(w)| w)
    }

    async fn comment(
        f: &Fixture,
        id: &str,
        h: HeaderMap,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, ApiError> {
        let body: PostCommentBody = serde_json::from_value(body).expect("comment body");
        post_comment(State(f.state.clone()), Path(id.to_string()), h, Json(body))
            .await
            .map(|Json(v)| v)
    }

    /// POST a raw body to `/api/runtime/events`, as agentctl does.
    async fn runtime(
        f: &Fixture,
        bearer: Option<&str>,
        raw: Vec<u8>,
    ) -> Result<serde_json::Value, ApiError> {
        let mut h = HeaderMap::new();
        if let Some(t) = bearer {
            h.insert(
                "authorization",
                HeaderValue::from_str(&format!("Bearer {t}")).unwrap(),
            );
        }
        crate::server::runtime_event(State(f.state.clone()), h, axum::body::Bytes::from(raw))
            .await
            .map(|Json(v)| v)
    }

    fn request_payload(id: &str, path: &str, branch: &str, body: &str) -> Vec<u8> {
        serde_json::json!({
            "type": "inbox.request",
            "worktreeId": "wt-id-1",
            "branch": branch,
            "draftId": id,
            "worktreePath": path,
            "title": "Need a decision",
            "body": body,
            "caller": "worktree",
        })
        .to_string()
        .into_bytes()
    }

    fn status(r: Result<impl Sized, ApiError>) -> u16 {
        match r {
            Ok(_) => 200,
            Err(e) => e.status.as_u16(),
        }
    }

    // --- TS-06: priority ------------------------------------------------------

    #[tokio::test]
    async fn priority_override_then_clear() {
        let f = fixture();
        let id = new_draft(&f);
        let w = patch(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"priority": "P0"}),
        )
        .await
        .expect("set");
        assert_eq!(w.priority, Priority::P0);
        assert_eq!(w.priority_source, PrioritySource::Operator);

        let w = patch(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"priority": null}),
        )
        .await
        .expect("clear");
        assert_eq!(w.priority, Priority::P0);
        assert_eq!(
            w.priority_source,
            PrioritySource::Agent,
            "control is back with the agent"
        );

        let (view, _) = f.state.inbox.get(&id).expect("get");
        let InboxDraftView::Parsed(d) = view else {
            panic!("parsed")
        };
        assert_eq!(d.frontmatter.priority_source, PrioritySource::Agent);

        let actions: Vec<_> = f.audit.0.lock().unwrap().iter().map(|r| r.action).collect();
        assert_eq!(
            actions,
            ["inbox.priority.changed", "inbox.priority.override_cleared"]
        );
    }

    #[tokio::test]
    async fn a_priority_patch_without_the_key_or_with_a_bad_value_is_a_400() {
        let f = fixture();
        let id = new_draft(&f);
        assert_eq!(
            status(patch(&f, &id, good_headers(), serde_json::json!({})).await),
            400
        );
        assert_eq!(
            status(
                patch(
                    &f,
                    &id,
                    good_headers(),
                    serde_json::json!({"priority": "P9"})
                )
                .await
            ),
            400
        );
    }

    #[tokio::test]
    async fn the_list_and_the_item_carry_priority_and_sort_by_it() {
        let f = fixture();
        let first = new_draft(&f);
        let _second = new_draft(&f);
        patch(
            &f,
            &first,
            good_headers(),
            serde_json::json!({"priority": "P0"}),
        )
        .await
        .expect("set");

        let Json(list) = list_drafts(State(f.state.clone()), Query(ListParams::default()))
            .await
            .expect("list");
        let drafts = list["drafts"].as_array().expect("drafts");
        assert_eq!(drafts[0]["id"], first.as_str(), "P0 sorts first");
        assert_eq!(drafts[0]["priority"], "P0");
        assert_eq!(drafts[0]["prioritySource"], "operator");
        assert_eq!(drafts[1]["priority"], "P2");
        // The UI orders by created and flags items needing the operator.
        assert!(
            drafts[0]["createdAt"]
                .as_str()
                .is_some_and(|c| !c.is_empty())
        );
        assert_eq!(drafts[0]["flagged"], false);

        let Json(item) = get_draft(State(f.state.clone()), Path(first.clone()))
            .await
            .expect("get");
        assert_eq!(item.priority, Priority::P0);
    }

    // --- TS-32: the token in a worktree's hands (accepted T-01) --------------

    #[tokio::test]
    async fn a_worktree_caller_with_the_token_can_set_priority_and_is_marked() {
        let f = fixture();
        let id = new_draft(&f);
        // What a worktree agent could do with the token it holds: no Origin,
        // its own marker. Accepted residual risk, so this succeeds.
        let h = with(
            without(good_headers(), "origin"),
            "x-sebenza-caller",
            "worktree",
        );
        patch(&f, &id, h, serde_json::json!({"priority": "P0"}))
            .await
            .expect("accepted: succeeds");

        let records = f.audit.0.lock().unwrap().clone();
        assert_eq!(records[0].actor, AuthorKind::Operator);
        assert_eq!(records[0].caller.as_deref(), Some("worktree"));
        let events = f.state.inbox.events(&id).expect("events");
        assert_eq!(events.last().unwrap().caller.as_deref(), Some("worktree"));
    }

    // --- TS-41: guard on every new mutating route ----------------------------

    #[tokio::test]
    async fn new_routes_refuse_a_missing_token_a_foreign_origin_and_a_bad_host() {
        let f = fixture();
        let id = new_draft(&f);
        let cases = [
            (without(good_headers(), "authorization"), 401),
            (with(good_headers(), "authorization", "Bearer wrong"), 401),
            (with(good_headers(), "origin", "http://evil.test"), 403),
            // DNS rebinding: Host and Origin agree, but neither is us.
            (
                with(
                    with(good_headers(), "host", "evil.test:5111"),
                    "origin",
                    "http://evil.test:5111",
                ),
                403,
            ),
            (without(good_headers(), "host"), 403),
        ];
        for (h, want) in cases {
            assert_eq!(
                status(patch(&f, &id, h.clone(), serde_json::json!({"priority": "P0"})).await),
                want,
                "PATCH priority {h:?}"
            );
            assert_eq!(
                status(comment(&f, &id, h.clone(), serde_json::json!({"body": "hi"})).await),
                want,
                "POST comments {h:?}"
            );
        }
        assert!(
            f.state.inbox.events(&id).expect("events").is_empty(),
            "nothing written"
        );
    }

    #[tokio::test]
    async fn the_token_route_refuses_a_rebinding_host() {
        let _f = fixture();
        let h = with(
            with(HeaderMap::new(), "host", "evil.test:5111"),
            "origin",
            "http://evil.test:5111",
        );
        assert_eq!(status(inbox_session(h).await), 403);
        let ok = with(HeaderMap::new(), "host", HOST);
        assert_eq!(status(inbox_session(ok).await), 200);
    }

    // --- comments -------------------------------------------------------------

    #[tokio::test]
    async fn an_operator_comment_round_trips_into_its_group() {
        let f = fixture();
        let id = converted(&f);
        comment(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"body": "overall"}),
        )
        .await
        .expect("overall");
        let v = comment(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"body": "here", "worktree": {"project": "/code/acme-demo", "branch": "feat-x"}}),
        )
        .await
        .expect("worktree");
        assert_eq!(v["comment"]["body"], "here");

        let Json(groups) = list_comments(State(f.state.clone()), Path(id.clone()))
            .await
            .expect("groups");
        assert_eq!(groups.overall.len(), 1);
        assert_eq!(groups.worktrees[0].comments[0].body, "here");

        let stray = comment(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"body": "x", "worktree": {"project": "/nope", "branch": "b"}}),
        )
        .await;
        assert_eq!(status(stray), 400);
    }

    #[tokio::test]
    async fn an_oversized_comment_is_a_413() {
        let f = fixture();
        let id = new_draft(&f);
        let huge = "x".repeat(crate::services::inbox_limits::MAX_BODY_BYTES + 1);
        assert_eq!(
            status(comment(&f, &id, good_headers(), serde_json::json!({"body": huge})).await),
            413
        );
    }

    #[tokio::test]
    async fn an_unknown_draft_is_a_404() {
        let f = fixture();
        let missing = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        assert_eq!(
            status(list_comments(State(f.state.clone()), Path(missing.into())).await),
            404
        );
        assert_eq!(
            status(
                list_requests(
                    State(f.state.clone()),
                    Path(missing.into()),
                    Query(Default::default())
                )
                .await
            ),
            404
        );
    }

    // --- TS-11 / TS-12 / TS-37 / TS-13: agentctl ingress ----------------------

    #[tokio::test]
    async fn an_agentctl_request_lands_open_in_its_worktree_group() {
        let f = fixture();
        let id = converted(&f);
        let v = runtime(
            &f,
            Some(TOKEN),
            request_payload(&id, "/wt/acme-demo/feat-x", "feat-x", "Which db?"),
        )
        .await
        .expect("accepted");
        assert_eq!(v["ok"], true);
        assert!(v["requestId"].is_string());

        let Json(list) = list_requests(
            State(f.state.clone()),
            Path(id.clone()),
            Query(Default::default()),
        )
        .await
        .expect("requests");
        let r = &list["requests"][0];
        assert_eq!(r["status"], "open");
        assert_eq!(r["worktree"]["project"], "/code/acme-demo");
        assert_eq!(r["worktree"]["branch"], "feat-x");

        let events = f.state.inbox.events(&id).expect("events");
        assert_eq!(events[0].author, AuthorKind::WorktreeAgent);
        assert!(matches!(
            events[0].kind,
            InboxEventKind::RequestOpened { .. }
        ));
    }

    // --- Graph route (graph/notes phase 5) ------------------------------------

    /// A converted worktree the project's runtime knows, with a Sebenza
    /// workspace holding one planned track.
    fn graph_worktree(f: &Fixture, project: &str, branch: &str) -> std::path::PathBuf {
        let wt = f.base.join(format!("wt-{branch}"));
        let ws = wt.join(".ai/sebenza");
        std::fs::create_dir_all(ws.join("tracks/t_20261105")).unwrap();
        std::fs::write(
            ws.join("tracks.json"),
            serde_json::json!({"tracks": [{"track_id": "t_20261105", "description": "T"}]})
                .to_string(),
        )
        .unwrap();
        std::fs::write(
            ws.join("tracks/t_20261105/plan.json"),
            serde_json::json!({"phases": [{"id": "phase-1", "name": "P", "status": "doing",
                "tasks": [{"id": "a", "name": "A", "status": "done"},
                          {"id": "b", "name": "B", "status": "doing", "depends_on": ["a"]}]}]})
            .to_string(),
        )
        .unwrap();
        let app = f.state.manager.get_by_path(project).expect("project");
        app.runtime.lock().unwrap().upsert_worktree(
            common::services::project_runtime::UpsertInput {
                worktree_id: format!("id-{branch}"),
                kind: Default::default(),
                branch: branch.into(),
                label: None,
                base_branch: None,
                path: wt.to_string_lossy().to_string(),
                profile: None,
                agent_name: Some("claude".into()),
                agent_terminal_stale: false,
                runtime: "host".into(),
                source: common::domain::model::WorktreeSource::Ui,
                oneshot: None,
                tabs: vec![],
                active_tab_id: None,
            },
        );
        wt.canonicalize().unwrap()
    }

    async fn get_graph_json(
        f: &Fixture,
        id: &str,
        headers: HeaderMap,
    ) -> Result<(StatusCode, serde_json::Value, Option<String>), ApiError> {
        let resp = get_graph(State(f.state.clone()), Path(id.to_string()), headers).await?;
        let status = resp.status();
        let etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = if bytes.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        Ok((status, body, etag))
    }

    fn host_only() -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert("host", HeaderValue::from_static(HOST));
        h
    }

    // TS-01 / TS-03 / TS-04 / TS-61 / TS-66 / TS-75: every converted worktree
    // is listed with its state, progress and agent; failures carry a code,
    // never the recorded error text or a worktree path.
    #[tokio::test]
    async fn the_graph_lists_every_worktree_with_state_and_progress() {
        let f = fixture();
        let project = project(&f, "acme", false);
        let id = f.state.inbox.create("Task graph").expect("create").id;
        let ok = graph_worktree(&f, &project, "feat-x");
        convert_into(&f, &id, &project, "feat-x", &ok.to_string_lossy());
        convert_into(
            &f,
            &id,
            &project,
            "gone",
            &f.base.join("nope").to_string_lossy(),
        );
        let target = crate::services::inbox_convert::ConversionTarget {
            project_path: project.clone(),
            branch: "boom".into(),
            ..Default::default()
        };
        let failed = ConversionOutcome::failed(
            &target,
            "boom at /secret/SYNTHETIC-PHI-MARKER".into(),
            "t".into(),
        );
        f.store
            .merge_frontmatter(
                &id,
                FrontmatterAuthor::Job,
                FrontmatterPatch {
                    conversions: Some(vec![serde_yaml::to_value(failed).unwrap()]),
                    ..Default::default()
                },
            )
            .unwrap();

        let (code, g, etag) = get_graph_json(&f, &id, host_only()).await.expect("graph");
        assert_eq!(code, StatusCode::OK);
        assert!(etag.is_some());
        let states: Vec<&str> = g["worktrees"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["state"].as_str().unwrap())
            .collect();
        assert_eq!(states, ["ok", "unavailable", "failed"]);
        assert_eq!(
            g["worktrees"][0]["progress"],
            serde_json::json!({"done": 1, "total": 2})
        );
        assert_eq!(g["worktrees"][0]["agent"]["agent"], "claude");
        assert_eq!(g["worktrees"][1]["errorCode"], "missing");
        assert_eq!(g["worktrees"][2]["errorCode"], "conversion_failed");
        let text = g.to_string();
        assert!(!text.contains("SYNTHETIC-PHI-MARKER"));
        assert!(
            !text.contains(&ok.to_string_lossy().to_string()),
            "no worktree paths"
        );
        assert!(
            !text.contains("nope"),
            "no recorded paths of missing worktrees"
        );
        assert!(
            g["edges"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "depends_on")
        );
    }

    // TS-41: a recorded path the project does not manage is not read.
    #[tokio::test]
    async fn an_unregistered_worktree_path_is_not_read() {
        let f = fixture();
        let project = project(&f, "acme", false);
        let id = f.state.inbox.create("T").expect("create").id;
        let stray = f.base.join("stray/.ai/sebenza");
        std::fs::create_dir_all(&stray).unwrap();
        std::fs::write(
            stray.join("tracks.json"),
            r#"{"tracks":[{"track_id":"leak_20261105"}]}"#,
        )
        .unwrap();
        convert_into(
            &f,
            &id,
            &project,
            "stray",
            &f.base.join("stray").to_string_lossy(),
        );
        let (_, g, _) = get_graph_json(&f, &id, host_only()).await.unwrap();
        assert_eq!(g["worktrees"][0]["errorCode"], "not_registered");
        assert!(!g.to_string().contains("leak"));
    }

    // TS-68 / TS-71: an unchanged graph is a 304 for its etag; a foreign Host
    // is refused.
    #[tokio::test]
    async fn the_graph_honours_etags_and_the_host_check() {
        let f = fixture();
        let project = project(&f, "acme", false);
        let id = f.state.inbox.create("T").expect("create").id;
        let wt = graph_worktree(&f, &project, "feat-x");
        convert_into(&f, &id, &project, "feat-x", &wt.to_string_lossy());
        let (_, _, etag) = get_graph_json(&f, &id, host_only()).await.unwrap();
        let mut h = host_only();
        h.insert(
            "if-none-match",
            HeaderValue::from_str(&etag.unwrap()).unwrap(),
        );
        let (code, body, _) = get_graph_json(&f, &id, h).await.unwrap();
        assert_eq!(code, StatusCode::NOT_MODIFIED);
        assert!(body.is_null());

        let mut evil = HeaderMap::new();
        evil.insert("host", HeaderValue::from_static("evil.example"));
        assert_eq!(
            status(get_graph(State(f.state.clone()), Path(id.clone()), evil).await),
            403
        );
    }

    // --- Notes API (graph/notes phase 2) -------------------------------------

    async fn notes_of(f: &Fixture, id: &str) -> serde_json::Value {
        let Json(v) = list_notes(State(f.state.clone()), Path(id.to_string()))
            .await
            .expect("notes");
        v
    }

    async fn add(
        f: &Fixture,
        id: &str,
        h: HeaderMap,
        body: serde_json::Value,
    ) -> Result<(StatusCode, serde_json::Value), ApiError> {
        let body: AddNoteBody = serde_json::from_value(body).expect("add body");
        add_note(
            State(f.state.clone()),
            Path(id.to_string()),
            h,
            NoteJson(body),
        )
        .await
        .map(|(code, Json(v))| (code, v))
    }

    async fn edit(
        f: &Fixture,
        id: &str,
        nid: &str,
        body: serde_json::Value,
    ) -> Result<(StatusCode, serde_json::Value), ApiError> {
        let body: UpdateNoteBody = serde_json::from_value(body).expect("edit body");
        update_note(
            State(f.state.clone()),
            Path((id.to_string(), nid.to_string())),
            good_headers(),
            NoteJson(body),
        )
        .await
        .map(|(code, Json(v))| (code, v))
    }

    // TS-17 / TS-18: a valid note is created (201) and listed in order; an
    // invalid one is a 400.
    #[tokio::test]
    async fn notes_are_added_listed_and_validated() {
        let f = fixture();
        let id = new_draft(&f);
        let before = notes_of(&f, &id).await;
        assert_eq!(before["notes"][0]["id"], "n1");
        let lh = before["listHash"].as_str().unwrap().to_string();
        let (code, v) = add(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"type": "acceptance_criteria", "title": "Acceptance Criteria",
                "body": "- graph tab", "expectedListHash": lh}),
        )
        .await
        .expect("added");
        assert_eq!(code, StatusCode::CREATED);
        assert_eq!(v["note"]["type"], "acceptance_criteria");
        assert!(v["note"]["hash"].is_string());
        let after = notes_of(&f, &id).await;
        assert_eq!(after["notes"].as_array().unwrap().len(), 2);
        assert_eq!(after["notes"][1]["title"], "Acceptance Criteria");
        assert_ne!(after["listHash"], lh.as_str());
        let Json(item) = get_draft(State(f.state.clone()), Path(id.clone()))
            .await
            .expect("get");
        let item = serde_json::to_value(item).unwrap();
        assert_eq!(
            item["notes"].as_array().unwrap().len(),
            2,
            "the item carries its notes"
        );

        let bad = add(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"type": "Not A Slug", "title": "x", "body": "",
                "expectedListHash": after["listHash"]}),
        )
        .await;
        assert_eq!(status(bad), 400);
    }

    // TS-58 / TS-20: edits to different notes both succeed; a stale hash on
    // the same note is a 409 carrying the current note.
    #[tokio::test]
    async fn note_edits_conflict_only_on_the_same_note() {
        let f = fixture();
        let id = new_draft(&f);
        let lh = notes_of(&f, &id).await["listHash"]
            .as_str()
            .unwrap()
            .to_string();
        add(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"type": "general", "title": "B",
            "body": "b", "expectedListHash": lh}),
        )
        .await
        .unwrap();
        let notes = notes_of(&f, &id).await;
        let (a, b) = (notes["notes"][0].clone(), notes["notes"][1].clone());
        let (code, _) = edit(
            &f,
            &id,
            "n1",
            serde_json::json!({"body": "A1", "expectedHash": a["hash"]}),
        )
        .await
        .unwrap();
        assert_eq!(code, StatusCode::OK);
        let (code, _) = edit(
            &f,
            &id,
            b["id"].as_str().unwrap(),
            serde_json::json!({"body": "B1", "expectedHash": b["hash"]}),
        )
        .await
        .unwrap();
        assert_eq!(
            code,
            StatusCode::OK,
            "another note's edit does not conflict"
        );
        let (code, v) = edit(
            &f,
            &id,
            "n1",
            serde_json::json!({"body": "A2", "expectedHash": a["hash"]}),
        )
        .await
        .unwrap();
        assert_eq!(code, StatusCode::CONFLICT);
        assert_eq!(v["current"]["body"], "A1");
        assert!(v["listHash"].is_string());
    }

    // TS-06 (software factory): on a v4 solution item, a note write with a
    // stale expected hash is a 409 carrying the current note; the stored note
    // keeps the first write and the item stays a v4 solution item.
    #[tokio::test]
    async fn a_stale_note_write_on_a_solution_item_is_a_409() {
        use common::domain::solution::DraftKind;
        let f = fixture();
        let id = f
            .store
            .create_kind("Solution", DraftKind::Solution)
            .expect("create")
            .id;
        let n1 = notes_of(&f, &id).await["notes"][0].clone();
        let (code, _) = edit(
            &f,
            &id,
            "n1",
            serde_json::json!({"body": "brief v1", "expectedHash": n1["hash"]}),
        )
        .await
        .unwrap();
        assert_eq!(code, StatusCode::OK);
        let (code, v) = edit(
            &f,
            &id,
            "n1",
            serde_json::json!({"body": "brief v2 (stale)", "expectedHash": n1["hash"]}),
        )
        .await
        .unwrap();
        assert_eq!(code, StatusCode::CONFLICT);
        assert_eq!(
            v["current"]["body"], "brief v1",
            "the 409 carries the stored version"
        );
        let stored = notes_of(&f, &id).await;
        assert_eq!(
            stored["notes"][0]["body"], "brief v1",
            "nothing was overwritten"
        );
        let common::domain::model::InboxDraftView::Parsed(d) = f.store.get(&id).unwrap() else {
            panic!("unparsed");
        };
        assert_eq!(d.frontmatter.schema_version, 4);
        assert_eq!(d.frontmatter.kind(), DraftKind::Solution);
    }

    // TS-02 (route half): a v3 draft from an older binary opens with its
    // notes, carries no v4 keys on the wire, stays v3 when written, and its
    // requests list as before.
    #[tokio::test]
    async fn a_v3_draft_opens_and_writes_as_before() {
        let f = fixture();
        let id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        std::fs::create_dir_all(f.store.dir()).unwrap();
        std::fs::write(
            f.store.dir().join(format!("{id}.md")),
            "---\nschema_version: 3\ntitle: Legacy\nstatus: Draft\ncreated_at: a\nupdated_at: a\nconversions: []\n---\nOld brief\n",
        )
        .unwrap();
        let Json(item) = get_draft(State(f.state.clone()), Path(id.to_string()))
            .await
            .expect("get");
        let item = serde_json::to_value(item).unwrap();
        assert_eq!(item["notes"][0]["body"], "Old brief\n");
        let wire = item.to_string();
        assert!(!wire.contains("\"kind\""), "no v4 key on a note: {wire}");
        assert!(!wire.contains("\"factory\""));

        let n1 = notes_of(&f, id).await["notes"][0].clone();
        let (code, _) = edit(
            &f,
            id,
            n1["id"].as_str().unwrap(),
            serde_json::json!({"body": "New brief", "expectedHash": n1["hash"]}),
        )
        .await
        .unwrap();
        assert_eq!(code, StatusCode::OK);
        let text = std::fs::read_to_string(f.store.dir().join(format!("{id}.md"))).unwrap();
        assert!(text.contains("schema_version: 3"), "still v3:\n{text}");

        let Json(list) = list_requests(
            State(f.state.clone()),
            Path(id.to_string()),
            Query(Default::default()),
        )
        .await
        .expect("requests");
        assert_eq!(list["requests"], serde_json::json!([]));
    }

    // TS-22 / TS-23 / TS-24 / TS-25 / TS-26 / TS-57: structural changes need
    // the current list hash; reorder needs a permutation; the last note is
    // cleared.
    #[tokio::test]
    async fn structural_note_changes_are_list_gated() {
        let f = fixture();
        let id = new_draft(&f);
        let lh0 = notes_of(&f, &id).await["listHash"]
            .as_str()
            .unwrap()
            .to_string();
        let (_, v) = add(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"type": "general",
            "title": "Two", "body": "2", "expectedListHash": lh0}),
        )
        .await
        .unwrap();
        let two = v["note"]["id"].as_str().unwrap().to_string();
        let lh = v["listHash"].as_str().unwrap().to_string();

        let (code, _) = add(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"type": "general",
            "title": "Stale", "body": "", "expectedListHash": lh0}),
        )
        .await
        .unwrap();
        assert_eq!(code, StatusCode::CONFLICT, "stale add");

        let reorder = |order: serde_json::Value, expected: String| {
            let body: ReorderNotesBody = serde_json::from_value(
                serde_json::json!({"order": order, "expectedListHash": expected}),
            )
            .unwrap();
            reorder_notes(
                State(f.state.clone()),
                Path(id.clone()),
                good_headers(),
                Json(body),
            )
        };
        assert_eq!(
            status(reorder(serde_json::json!(["n1"]), lh.clone()).await),
            400
        );
        let (code, _) = reorder(serde_json::json!([two, "n1"]), lh0.clone())
            .await
            .map(|(c, Json(v))| (c, v))
            .unwrap();
        assert_eq!(code, StatusCode::CONFLICT, "stale reorder");
        let (code, v) = reorder(serde_json::json!([two, "n1"]), lh.clone())
            .await
            .map(|(c, Json(v))| (c, v))
            .unwrap();
        assert_eq!(code, StatusCode::OK);
        assert_eq!(v["notes"][0]["id"], two.as_str());
        let lh = v["listHash"].as_str().unwrap().to_string();

        let del = |nid: String, expected: String| {
            delete_note(
                State(f.state.clone()),
                Path((id.clone(), nid)),
                Query(DeleteNoteParams {
                    expected_list_hash: expected,
                }),
                good_headers(),
            )
        };
        let (code, _) = del("n1".into(), lh0.clone())
            .await
            .map(|(c, Json(v))| (c, v))
            .unwrap();
        assert_eq!(code, StatusCode::CONFLICT, "stale delete");
        let (_, v) = del(two.clone(), lh)
            .await
            .map(|(c, Json(v))| (c, v))
            .unwrap();
        let lh = v["listHash"].as_str().unwrap().to_string();
        let (code, v) = del("n1".into(), lh)
            .await
            .map(|(c, Json(v))| (c, v))
            .unwrap();
        assert_eq!(code, StatusCode::OK);
        assert_eq!(
            v["notes"].as_array().unwrap().len(),
            1,
            "the last note is cleared"
        );
        assert_eq!(v["notes"][0]["body"], "");
        assert_eq!(
            status(del("zz99".into(), v["listHash"].as_str().unwrap().into()).await),
            404
        );
    }

    // TS-40: every note mutation needs the token, same origin and our Host.
    #[tokio::test]
    async fn note_mutations_refuse_a_missing_token_a_foreign_origin_and_a_bad_host() {
        let f = fixture();
        let id = new_draft(&f);
        let lh = notes_of(&f, &id).await["listHash"]
            .as_str()
            .unwrap()
            .to_string();
        let mut no_token = good_headers();
        no_token.remove("authorization");
        let mut foreign = good_headers();
        foreign.insert("origin", HeaderValue::from_static("http://evil.example"));
        let mut bad_host = good_headers();
        bad_host.insert("host", HeaderValue::from_static("evil.example"));
        for (h, want) in [(no_token, 401), (foreign, 403), (bad_host, 403)] {
            let body = serde_json::json!({"type": "general", "title": "T", "body": "",
                "expectedListHash": lh});
            assert_eq!(status(add(&f, &id, h.clone(), body).await), want);
            let up: UpdateNoteBody =
                serde_json::from_value(serde_json::json!({"body": "x", "expectedHash": "h"}))
                    .unwrap();
            assert_eq!(
                status(
                    update_note(
                        State(f.state.clone()),
                        Path((id.clone(), "n1".into())),
                        h.clone(),
                        NoteJson(up)
                    )
                    .await
                ),
                want
            );
            assert_eq!(
                status(
                    delete_note(
                        State(f.state.clone()),
                        Path((id.clone(), "n1".into())),
                        Query(DeleteNoteParams {
                            expected_list_hash: lh.clone()
                        }),
                        h.clone()
                    )
                    .await
                ),
                want
            );
            let ro: ReorderNotesBody = serde_json::from_value(
                serde_json::json!({"order": ["n1"], "expectedListHash": lh}),
            )
            .unwrap();
            assert_eq!(
                status(reorder_notes(State(f.state.clone()), Path(id.clone()), h, Json(ro)).await),
                want
            );
        }
    }

    // TS-47: a legacy whole-body PUT that would drop a note is a 409.
    #[tokio::test]
    async fn a_legacy_body_put_that_drops_notes_is_a_409() {
        let f = fixture();
        let id = new_draft(&f);
        let lh = notes_of(&f, &id).await["listHash"]
            .as_str()
            .unwrap()
            .to_string();
        add(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"type": "general", "title": "Two",
            "body": "2", "expectedListHash": lh}),
        )
        .await
        .unwrap();
        let Json(item) = get_draft(State(f.state.clone()), Path(id.clone()))
            .await
            .unwrap();
        let item = serde_json::to_value(item).unwrap();
        let body: SaveBodyBody = serde_json::from_value(serde_json::json!({
            "body": "flattened", "expectedHash": item["bodyHash"]}))
        .unwrap();
        let r = save_draft_body(
            State(f.state.clone()),
            Path(id.clone()),
            good_headers(),
            Json(body),
        )
        .await;
        assert_eq!(status(r), 409);
    }

    // Nervous-system bug TS-10 / TS-11: an operator's worktree-thread comment
    // is pasted into that worktree's pane unless they opt out; overall
    // comments never are.
    #[tokio::test]
    async fn operator_worktree_comments_reach_the_pane_unless_opted_out() {
        let f = fixture();
        let id = converted(&f);
        let wt = serde_json::json!({"project": "/code/acme-demo", "branch": "feat-x"});

        let v = comment(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"body": "Use Postgres.", "worktree": wt}),
        )
        .await
        .expect("delivered comment");
        assert_eq!(v["comment"]["delivery"], "delivered");
        let sent = f.pane.0.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].1.contains("Use Postgres."));

        let kept = comment(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"body": "Note only", "worktree": wt, "deliver": false}),
        )
        .await
        .expect("kept comment");
        assert!(kept["comment"]["delivery"].is_null());
        comment(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"body": "Everyone"}),
        )
        .await
        .expect("overall");
        assert_eq!(f.pane.0.lock().unwrap().len(), 1, "only the first was sent");
    }

    // Nervous-system bug TS-13: retrying a delivered or unsent comment is a
    // 400; the route needs the token.
    #[tokio::test]
    async fn redelivering_a_comment_is_guarded() {
        let f = fixture();
        let id = converted(&f);
        let v = comment(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"body": "Hi", "worktree": {"project": "/code/acme-demo", "branch": "feat-x"}}),
        )
        .await
        .expect("comment");
        let event_id = v["comment"]["eventId"].as_str().unwrap().to_string();
        let retry = |h: HeaderMap| {
            redeliver_comment(
                State(f.state.clone()),
                Path((id.clone(), event_id.clone())),
                h,
            )
        };
        let mut no_token = HeaderMap::new();
        no_token.insert("host", HeaderValue::from_static(HOST));
        assert_eq!(status(retry(no_token).await), 401);
        assert_eq!(
            status(retry(good_headers()).await),
            400,
            "already delivered"
        );
    }

    // Nervous-system bug TS-06 / TS-07: the list carries each item's open
    // request count, and the summary totals them for the nav badge.
    #[tokio::test]
    async fn the_list_and_summary_report_open_requests() {
        let f = fixture();
        let id = converted(&f);
        let Json(empty) = inbox_summary(State(f.state.clone()))
            .await
            .expect("summary");
        assert_eq!(empty["openRequests"], 0);

        runtime(
            &f,
            Some(TOKEN),
            request_payload(&id, "/wt/acme-demo/feat-x", "feat-x", "Which db?"),
        )
        .await
        .expect("accepted");

        let Json(list) = list_drafts(State(f.state.clone()), Query(ListParams::default()))
            .await
            .expect("list");
        assert_eq!(list["drafts"][0]["id"], id.as_str());
        assert_eq!(list["drafts"][0]["openRequestCount"], 1);
        let Json(summary) = inbox_summary(State(f.state.clone()))
            .await
            .expect("summary");
        assert_eq!(summary["openRequests"], 1);
    }

    // Nervous-system bug TS-09: opening a request records a notification on
    // the owning project, naming the item, branch and title but never the
    // body.
    #[tokio::test]
    async fn an_agent_request_notifies_the_operator_without_its_body() {
        let f = fixture();
        let project = project(&f, "acme", false);
        let id = f.state.inbox.create("Task graph").expect("create").id;
        convert_into(&f, &id, &project, "feat-x", "/wt/acme/feat-x");

        runtime(
            &f,
            Some(TOKEN),
            request_payload(&id, "/wt/acme/feat-x", "feat-x", "SYNTHETIC-PHI-MARKER-123"),
        )
        .await
        .expect("accepted");

        let app = f.state.manager.get_by_path(&project).expect("project");
        let notes = app.notifications.list();
        let n = notes
            .iter()
            .find(|n| n.r#type == "inbox_request")
            .expect("inbox_request notification");
        assert_eq!(n.branch, "feat-x");
        assert!(n.message.contains("Task graph"), "{}", n.message);
        assert!(n.message.contains("Need a decision"), "{}", n.message);
        assert!(!n.message.contains("SYNTHETIC-PHI-MARKER-123"));
        assert_eq!(n.url.as_deref(), Some(format!("/inbox?item={id}").as_str()));
    }

    #[tokio::test]
    async fn an_agentctl_comment_lands_in_its_worktree_group() {
        let f = fixture();
        let id = converted(&f);
        let raw = serde_json::json!({
            "type": "inbox.comment", "worktreeId": "wt-id-1", "branch": "feat-x",
            "draftId": id, "worktreePath": "/wt/acme-demo/feat-x", "body": "progress",
        });
        runtime(&f, Some(TOKEN), raw.to_string().into_bytes())
            .await
            .expect("accepted");
        let groups = f.state.inbox.list_comments(&id).expect("groups");
        assert_eq!(groups.worktrees[0].comments[0].body, "progress");
    }

    #[tokio::test]
    async fn ingress_without_the_token_is_a_401() {
        let f = fixture();
        let id = converted(&f);
        let r = runtime(
            &f,
            None,
            request_payload(&id, "/wt/acme-demo/feat-x", "feat-x", "b"),
        )
        .await;
        assert_eq!(status(r), 401);
        assert!(f.state.inbox.events(&id).expect("events").is_empty());
    }

    #[tokio::test]
    async fn a_request_from_a_worktree_not_in_conversions_is_refused() {
        let f = fixture();
        let id = converted(&f);
        let r = runtime(
            &f,
            Some(TOKEN),
            request_payload(&id, "/wt/rogue", "feat-x", "b"),
        )
        .await;
        assert_eq!(status(r), 403);
        assert!(f.state.inbox.events(&id).expect("events").is_empty());
    }

    #[tokio::test]
    async fn a_forged_origin_naming_another_item_is_refused() {
        let f = fixture();
        let _mine = converted(&f);
        let theirs = new_draft(&f);
        convert_into(&f, &theirs, "/code/beta", "feat-y", "/wt/beta/feat-y");
        let r = runtime(
            &f,
            Some(TOKEN),
            request_payload(&theirs, "/wt/acme-demo/feat-x", "feat-x", "b"),
        )
        .await;
        assert_eq!(status(r), 403);
        assert!(f.state.inbox.events(&theirs).expect("events").is_empty());
    }

    #[tokio::test]
    async fn a_flood_is_capped_by_size_rate_and_depth() {
        let f = fixture_with(InboxLimits {
            requests: RateLimit {
                max: 2,
                window: std::time::Duration::from_secs(60),
            },
            ..InboxLimits::default()
        });
        let id = converted(&f);
        let ok = || request_payload(&id, "/wt/acme-demo/feat-x", "feat-x", "b");

        let huge = "x".repeat(crate::services::inbox_limits::MAX_INGRESS_BYTES + 1);
        let r = runtime(
            &f,
            Some(TOKEN),
            request_payload(&id, "/wt/acme-demo/feat-x", "feat-x", &huge),
        )
        .await;
        assert_eq!(status(r), 413, "raw payload over the ingress cap");

        let body_over = "x".repeat(crate::services::inbox_limits::MAX_BODY_BYTES + 1);
        let r = runtime(
            &f,
            Some(TOKEN),
            request_payload(&id, "/wt/acme-demo/feat-x", "feat-x", &body_over),
        )
        .await;
        assert_eq!(status(r), 413, "body over the field cap");

        assert_eq!(status(runtime(&f, Some(TOKEN), ok()).await), 200);
        assert_eq!(status(runtime(&f, Some(TOKEN), ok()).await), 200);
        assert_eq!(status(runtime(&f, Some(TOKEN), ok()).await), 429);
        assert_eq!(f.state.inbox.list_requests(&id).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_malformed_inbox_event_is_a_400() {
        let f = fixture();
        let raw = serde_json::json!({"type": "inbox.request", "branch": "b"});
        assert_eq!(
            status(runtime(&f, Some(TOKEN), raw.to_string().into_bytes()).await),
            400
        );
    }

    // --- Decisions, retry, jobs and redaction (phase 4) -----------------------

    /// A converted item with one request from feat-x, proposed by triage.
    fn proposed(f: &Fixture, text: &str) -> (String, String, String) {
        let id = converted(f);
        let e = f
            .state
            .inbox
            .open_request(
                &id,
                crate::adapters::inbox_store::EventAuthor::worktree_agent(),
                crate::domain::inbox_events::WorktreeKey {
                    project: "/code/acme-demo".into(),
                    branch: "feat-x".into(),
                },
                "Need a decision",
                "Which loader?",
            )
            .expect("request");
        let rid = request_id_of(&e.kind).unwrap().to_string();
        f.state
            .inbox
            .record_proposal(&id, &rid, text, "r")
            .expect("proposal")
            .expect("open");
        let hash = f
            .state
            .inbox
            .request(&id, &rid)
            .unwrap()
            .proposal_hash
            .unwrap();
        (id, rid, hash)
    }

    fn ids(id: &str, rid: &str) -> Path<(String, String)> {
        Path((id.to_string(), rid.to_string()))
    }

    async fn confirm(
        f: &Fixture,
        id: &str,
        rid: &str,
        h: HeaderMap,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, ApiError> {
        let body: ConfirmBody = serde_json::from_value(body).expect("confirm body");
        confirm_request(State(f.state.clone()), ids(id, rid), h, Json(body))
            .await
            .map(|Json(v)| v)
    }

    async fn reject(
        f: &Fixture,
        id: &str,
        rid: &str,
        h: HeaderMap,
        reason: &str,
    ) -> Result<serde_json::Value, ApiError> {
        reject_request(
            State(f.state.clone()),
            ids(id, rid),
            h,
            Json(RejectBody {
                reason: reason.into(),
            }),
        )
        .await
        .map(|Json(v)| v)
    }

    // TS-25 over HTTP: confirm delivers once and returns the resolved request.
    #[tokio::test]
    async fn confirm_delivers_and_returns_the_request() {
        let f = fixture();
        let (id, rid, hash) = proposed(&f, "Use the loader.");
        let v = confirm(
            &f,
            &id,
            &rid,
            good_headers(),
            serde_json::json!({"contentHash": hash}),
        )
        .await
        .expect("confirm");
        assert_eq!(v["request"]["status"], "resolved");
        assert_eq!(v["request"]["attempts"], 1);
        assert_eq!(f.pane.0.lock().unwrap().len(), 1);
    }

    // TS-42 / TS-31 over HTTP: a stale or tampered hash is a 409; nothing sent.
    #[tokio::test]
    async fn confirm_with_the_wrong_hash_is_a_409() {
        let f = fixture();
        let (id, rid, _) = proposed(&f, "Use the loader.");
        let r = confirm(
            &f,
            &id,
            &rid,
            good_headers(),
            serde_json::json!({"contentHash": "deadbeef"}),
        )
        .await;
        assert_eq!(status(r), 409);
        assert!(f.pane.0.lock().unwrap().is_empty());
    }

    // TS-61 over HTTP: no proposal; the operator authors the resolution.
    #[tokio::test]
    async fn an_authored_resolution_is_confirmed_over_http() {
        let f = fixture();
        let (id, rid, hash) = proposed(&f, "Use the loader.");
        reject(&f, &id, &rid, good_headers(), "no")
            .await
            .expect("reject");
        let text = "Use tests/helpers/loader.rs";
        let v = confirm(
            &f,
            &id,
            &rid,
            good_headers(),
            serde_json::json!({
                "body": text,
                "contentHash": crate::domain::inbox_events::content_hash(text),
            }),
        )
        .await
        .expect("confirm");
        assert_eq!(v["request"]["status"], "resolved");
        assert_eq!(v["request"]["confirmedText"], text);
        let _ = hash;
    }

    // TS-32 (confirm half): a worktree caller with the token is accepted
    // (T-01) and audited as operator with its marker.
    #[tokio::test]
    async fn a_worktree_caller_with_the_token_can_confirm_and_is_marked() {
        let f = fixture();
        let (id, rid, hash) = proposed(&f, "Use the loader.");
        let h = with(good_headers(), "x-sebenza-caller", "worktree");
        confirm(&f, &id, &rid, h, serde_json::json!({"contentHash": hash}))
            .await
            .expect("accepted residual T-01");
        let audit = f.audit.0.lock().unwrap();
        let rec = audit
            .iter()
            .find(|r| r.action == "inbox.resolution.confirmed")
            .expect("audited");
        assert_eq!(rec.actor, AuthorKind::Operator);
        assert_eq!(rec.caller.as_deref(), Some("worktree"));
    }

    // TS-29 over HTTP.
    #[tokio::test]
    async fn reject_reopens_with_the_reason() {
        let f = fixture();
        let (id, rid, _) = proposed(&f, "Use the loader.");
        let v = reject(&f, &id, &rid, good_headers(), "Wrong loader")
            .await
            .expect("reject");
        assert_eq!(v["request"]["status"], "open");
        assert_eq!(v["request"]["lastReason"], "Wrong loader");
        assert_eq!(status(reject(&f, &id, &rid, good_headers(), "").await), 400);
        assert!(f.pane.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn redeliver_needs_a_failed_delivery_and_unknown_requests_are_404() {
        let f = fixture();
        let (id, rid, _) = proposed(&f, "Use the loader.");
        let r = redeliver_request(State(f.state.clone()), ids(&id, &rid), good_headers()).await;
        assert_eq!(status(r), 409);
        let r = redeliver_request(State(f.state.clone()), ids(&id, "ghost"), good_headers()).await;
        assert_eq!(status(r), 404);
        assert!(f.pane.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn retry_triage_with_the_agent_disabled_is_a_503() {
        let f = fixture();
        let (id, rid, _) = proposed(&f, "x");
        f.state.inbox.reject_request(&id, &rid, "no", None).unwrap();
        let r = retry_triage(State(f.state.clone()), ids(&id, &rid), good_headers()).await;
        assert_eq!(status(r), 503);
        let r = retry_triage(State(f.state.clone()), ids(&id, "ghost"), good_headers()).await;
        assert_eq!(status(r), 503, "the kill switch is checked first");
    }

    #[tokio::test]
    async fn an_unknown_agent_job_is_a_404_and_a_bad_host_a_403() {
        let f = fixture();
        let id = new_draft(&f);
        let r = get_agent_job(State(f.state.clone()), ids(&id, "01NOJOB"), good_headers()).await;
        assert_eq!(status(r), 404);
        let h = with(good_headers(), "host", "evil.test:5111");
        let r = get_agent_job(State(f.state.clone()), ids(&id, "01NOJOB"), h).await;
        assert_eq!(status(r), 403);
    }

    // TS-62 over HTTP: redaction masks the comment in the API.
    #[tokio::test]
    async fn redact_masks_the_comment() {
        let f = fixture();
        let id = new_draft(&f);
        let v = comment(
            &f,
            &id,
            good_headers(),
            serde_json::json!({"body": "oops sk-TEST-0000000000000000000000"}),
        )
        .await
        .expect("comment");
        assert_eq!(v["comment"]["warnings"][0], "OpenAI-style key");
        let event_id = v["comment"]["eventId"].as_str().unwrap().to_string();
        let r = redact_comment(State(f.state.clone()), ids(&id, &event_id), good_headers())
            .await
            .map(|Json(v)| v)
            .expect("redact");
        assert_eq!(r["targetEventId"], event_id);
        let groups = f.state.inbox.list_comments(&id).unwrap();
        assert_eq!(
            groups.overall[0].body,
            crate::domain::inbox_events::REDACTED_BODY
        );
        let r = redact_comment(State(f.state.clone()), ids(&id, "01GHOST"), good_headers()).await;
        assert_eq!(status(r), 404);
    }

    // TS-41: every new mutating route refuses a missing token, a foreign
    // origin and a bad host, and writes nothing.
    #[tokio::test]
    async fn decision_routes_refuse_a_missing_token_a_foreign_origin_and_a_bad_host() {
        let f = fixture();
        let (id, rid, hash) = proposed(&f, "Use the loader.");
        let before = f.store.read_events(&id).unwrap().len();
        let cases = [
            (without(good_headers(), "authorization"), 401),
            (with(good_headers(), "origin", "http://evil.test"), 403),
            (
                with(
                    with(good_headers(), "host", "evil.test:5111"),
                    "origin",
                    "http://evil.test:5111",
                ),
                403,
            ),
        ];
        for (h, want) in cases {
            let body = serde_json::json!({"contentHash": hash});
            assert_eq!(status(confirm(&f, &id, &rid, h.clone(), body).await), want);
            assert_eq!(status(reject(&f, &id, &rid, h.clone(), "no").await), want);
            let r = redeliver_request(State(f.state.clone()), ids(&id, &rid), h.clone()).await;
            assert_eq!(status(r), want);
            let r = retry_triage(State(f.state.clone()), ids(&id, &rid), h.clone()).await;
            assert_eq!(status(r), want);
            let r = redact_comment(State(f.state.clone()), ids(&id, &rid), h.clone()).await;
            assert_eq!(status(r), want);
        }
        assert_eq!(
            f.store.read_events(&id).unwrap().len(),
            before,
            "nothing written"
        );
        assert!(f.pane.0.lock().unwrap().is_empty());
    }

    /// TS-31: enumerate every inbox route the router mounts. Only the
    /// confirm and redeliver handlers call into delivery, and they are
    /// mounted only at the confirm and redeliver paths; nothing else in the
    /// server calls confirm or redeliver.
    #[test]
    fn only_confirm_and_redeliver_routes_reach_delivery() {
        let server = include_str!("route_table.rs");
        let mut routes: Vec<(String, Vec<String>)> = Vec::new();
        for chunk in server.split("\n        r(").skip(1) {
            let Some(start) = chunk.find('"') else {
                continue;
            };
            let path: String = chunk[start + 1..]
                .chars()
                .take_while(|c| *c != '"')
                .collect();
            if !path.starts_with("/api/inbox") {
                continue;
            }
            let handlers = chunk
                .match_indices("crate::inbox_routes::")
                .map(|(i, m)| {
                    chunk[i + m.len()..]
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect::<String>()
                })
                .collect();
            routes.push((path, handlers));
        }
        assert!(routes.len() >= 16, "found {} inbox routes", routes.len());

        let src = include_str!("inbox_routes.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        let delivering: Vec<String> = src
            .split("pub async fn ")
            .skip(1)
            .filter(|body| body.contains(".confirm_resolution(") || body.contains(".redeliver("))
            .map(|body| {
                body.chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect()
            })
            .collect();
        assert_eq!(delivering, ["confirm_request", "redeliver_request"]);
        for (path, handlers) in &routes {
            for h in handlers.iter().filter(|h| delivering.contains(h)) {
                assert!(
                    path.ends_with("/confirm") || path.ends_with("/redeliver"),
                    "{h} mounted at {path}"
                );
            }
        }
        for (name, other) in [
            ("route_table.rs", server),
            ("server.rs", include_str!("server.rs")),
            ("inbox_runner.rs", include_str!("inbox_runner.rs")),
            ("main.rs", include_str!("main.rs")),
            (
                "system_agent/mod.rs",
                include_str!("services/system_agent/mod.rs"),
            ),
            (
                "system_agent/apply.rs",
                include_str!("services/system_agent/apply.rs"),
            ),
            (
                "pane_delivery.rs",
                include_str!("services/pane_delivery.rs"),
            ),
        ] {
            for call in [".confirm_resolution(", ".redeliver("] {
                assert!(!other.contains(call), "{name} calls {call}");
            }
        }
    }

    // --- Draft help and conversion instructions ----------------------------

    use crate::services::system_agent::{JobRecord as AgentJob, JobStatus};

    async fn finish(f: &Fixture, job_id: &str) -> AgentJob {
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            f.state.system_agent.wait(job_id),
        )
        .await
        .expect("job finished in time")
        .expect("known job")
    }

    fn draft_bytes(f: &Fixture, id: &str) -> Vec<u8> {
        std::fs::read(f.base.join("inbox").join(format!("{id}.md"))).expect("draft file")
    }

    fn stub_prompts(f: &Fixture) -> Vec<String> {
        let log = f.stub_dir.as_ref().expect("stub").join("log");
        let mut out = vec![];
        for entry in std::fs::read_dir(log).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with("prompt.") {
                out.push(std::fs::read_to_string(entry.path()).unwrap());
            }
        }
        out
    }

    async fn body_hash(f: &Fixture, id: &str) -> String {
        get_draft(State(f.state.clone()), Path(id.to_string()))
            .await
            .expect("get")
            .0
            .body_hash
    }

    async fn save(
        f: &Fixture,
        id: &str,
        hash: &str,
        body: &str,
    ) -> Result<Json<DraftWire>, ApiError> {
        save_draft_body(
            State(f.state.clone()),
            Path(id.to_string()),
            good_headers(),
            Json(SaveBodyBody {
                expected_hash: hash.to_string(),
                body: body.to_string(),
                confirm_sensitive: false,
            }),
        )
        .await
    }

    async fn help(
        f: &Fixture,
        id: &str,
        instruction: Option<&str>,
        headers: HeaderMap,
    ) -> Result<Json<serde_json::Value>, ApiError> {
        draft_help(
            State(f.state.clone()),
            Path(id.to_string()),
            headers,
            Json(DraftHelpBody {
                instruction: instruction.map(str::to_string),
                note_id: None,
            }),
        )
        .await
    }

    async fn proposal_of(f: &Fixture, id: &str, job_id: &str) -> serde_json::Value {
        let job = finish(f, job_id).await;
        assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
        let got = get_agent_job(
            State(f.state.clone()),
            Path((id.to_string(), job_id.to_string())),
            good_headers(),
        )
        .await
        .expect("job route")
        .0;
        serde_json::to_value(&got).unwrap()["output"].clone()
    }

    // TS-01: draft-help returns a proposed body; the draft file is unchanged.
    #[tokio::test]
    async fn draft_help_returns_a_proposed_body_and_leaves_the_draft_untouched() {
        let f = agent_fixture("ok");
        let id = new_draft(&f);
        let hash = body_hash(&f, &id).await;
        let _ = save(&f, &id, &hash, "rough notes about an importer")
            .await
            .expect("save");
        let before = draft_bytes(&f, &id);

        let started = help(&f, &id, Some("make it a spec"), good_headers())
            .await
            .expect("queued")
            .0;
        let job_id = started["jobId"].as_str().expect("jobId").to_string();
        let output = proposal_of(&f, &id, &job_id).await;

        assert_eq!(output["jobKind"], "draft_help");
        assert!(
            output["proposed_body"]
                .as_str()
                .unwrap()
                .contains("Ship the importer"),
            "{output}"
        );
        assert!(!output["summary"].as_str().unwrap().is_empty());
        assert_eq!(
            draft_bytes(&f, &id),
            before,
            "draft-help never writes the draft"
        );
        let prompts = stub_prompts(&f);
        assert!(
            prompts.iter().any(
                |p| p.contains("make it a spec") && p.contains("rough notes about an importer")
            )
        );
    }

    // TS-03: the body changed after the proposal; applying it with the old
    // hash is a 409 and nothing is overwritten.
    #[tokio::test]
    async fn applying_a_proposal_over_a_changed_body_is_a_409_and_overwrites_nothing() {
        let f = agent_fixture("ok");
        let id = new_draft(&f);
        let shown = body_hash(&f, &id).await;
        let job_id = help(&f, &id, None, good_headers()).await.expect("queued").0["jobId"]
            .as_str()
            .unwrap()
            .to_string();
        let proposed = proposal_of(&f, &id, &job_id).await["proposed_body"]
            .as_str()
            .unwrap()
            .to_string();

        // The operator kept typing while the agent worked.
        let _ = save(&f, &id, &shown, "edited meanwhile")
            .await
            .expect("edit");
        let after_edit = draft_bytes(&f, &id);

        assert_eq!(status(save(&f, &id, &shown, &proposed).await), 409);
        assert_eq!(draft_bytes(&f, &id), after_edit, "nothing overwritten");

        // Once merged against the fresh hash, it applies.
        let fresh = body_hash(&f, &id).await;
        let saved = save(&f, &id, &fresh, &proposed)
            .await
            .expect("merged save")
            .0;
        assert_eq!(saved.body, proposed);
    }

    #[tokio::test]
    async fn draft_help_needs_the_agent_the_token_and_a_known_draft() {
        let off = fixture();
        let id = new_draft(&off);
        assert_eq!(status(help(&off, &id, None, good_headers()).await), 503);
        assert_eq!(
            status(help(&off, &id, None, without(good_headers(), "authorization")).await),
            401
        );
        assert_eq!(
            status(
                help(
                    &off,
                    &id,
                    None,
                    with(good_headers(), "origin", "http://evil.test")
                )
                .await
            ),
            403
        );
        let on = agent_fixture("ok");
        assert_eq!(
            status(help(&on, "01ARZ3NDEKTSV4RRFFQ69G5FAV", None, good_headers()).await),
            404
        );
    }

    /// A tempdir project registered with the server and the inbox, with a
    /// Sebenza workspace when `workspace`.
    fn project(f: &Fixture, name: &str, workspace: bool) -> String {
        let dir = f.base.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        if workspace {
            std::fs::create_dir_all(dir.join(".ai/sebenza")).unwrap();
            std::fs::write(dir.join(".ai/sebenza/index.md"), "# index").unwrap();
        }
        let app = f.state.manager.add_ephemeral(&dir.to_string_lossy());
        ProjectsRegistry::with_file(f.base.join("projects.json")).add(
            crate::adapters::projects_registry::ProjectEntry {
                path: app.path.clone(),
                name: name.to_string(),
                added_at: 0,
            },
        );
        app.path.clone()
    }

    async fn instructions(
        f: &Fixture,
        id: &str,
        targets: serde_json::Value,
        headers: HeaderMap,
    ) -> Result<Json<ConvertInstructionsResponse>, ApiError> {
        let body: ConvertInstructionsBody =
            serde_json::from_value(serde_json::json!({ "targets": targets })).unwrap();
        convert_instructions(
            State(f.state.clone()),
            Path(id.to_string()),
            headers,
            Json(body),
        )
        .await
    }

    // TS-44: an item with comments gets a system instruction per target.
    #[tokio::test]
    async fn convert_instructions_return_a_system_instruction_per_target() {
        let f = agent_fixture("fixture:convert_instructions");
        let path = project(&f, "acme-demo", true);
        let id = new_draft(&f);
        f.state
            .inbox
            .add_comment(
                &id,
                EventAuthor::operator(),
                Thread::Overall,
                "the parser must stream",
            )
            .unwrap();

        let resp = instructions(
            &f,
            &id,
            serde_json::json!([{ "project": path, "branch": "feat-x", "prompt": "Build the importer" }]),
            good_headers(),
        )
        .await
        .expect("instructions")
        .0;

        assert_eq!(resp.status, "succeeded", "{:?}", resp.error);
        assert!(!resp.fallback);
        let job_id = resp.job_id.clone().expect("job id");
        assert_eq!(resp.targets.len(), 1);
        let t = &resp.targets[0];
        assert_eq!(t.key, "acme-demo/feat-x");
        assert_eq!(t.project, path);
        assert!(t.sebenza_workspace);
        assert_eq!(
            t.system_instruction.as_deref(),
            Some("Architect the streaming parser only; the upload UI is another worktree.")
        );
        let prompt = stub_prompts(&f).pop().expect("prompt");
        assert!(prompt.contains("JOB-KIND: convert"));
        assert!(
            prompt.contains("the parser must stream"),
            "comments inform it"
        );
        assert!(prompt.contains("acme-demo/feat-x"));
        assert!(prompt.contains("Build the importer"));
        assert_eq!(
            f.state.system_agent.job(&job_id).unwrap().kind,
            crate::services::system_agent::JobKind::Convert
        );
    }

    /// Records each launch prompt; never touches git or tmux.
    #[derive(Default)]
    struct LaunchSpy(Mutex<Vec<String>>);
    impl crate::services::inbox_convert::ConversionRunner for LaunchSpy {
        fn create_worktree(&self, t: &ConversionTarget) -> Result<String, String> {
            Ok(format!("/wt/{}", t.branch))
        }
        fn write_note(&self, _p: &str, _b: &str) -> Result<(), String> {
            Ok(())
        }
        fn exclude_note(&self, _p: &str) -> Result<(), String> {
            Ok(())
        }
        fn record_origin(&self, _p: &str, _d: &str) -> Result<(), String> {
            Ok(())
        }
        fn send_prompt(&self, t: &ConversionTarget, _p: &str) -> Result<(), String> {
            self.0.lock().unwrap().push(t.prompt.clone());
            Ok(())
        }
        fn has_sebenza_workspace(&self, _t: &ConversionTarget) -> bool {
            true
        }
        fn now(&self) -> String {
            "t".into()
        }
    }

    /// Convert with what the dialog would submit after `resp`: the operator
    /// prompt, plus each target's instruction when there is one.
    fn convert_with(f: &Fixture, id: &str, resp: &ConvertInstructionsResponse) -> Vec<String> {
        let targets: Vec<ConversionTarget> = resp
            .targets
            .iter()
            .map(|t| ConversionTarget {
                project_path: t.project.clone(),
                branch: t.branch.clone(),
                prompt: "Build the importer".into(),
                system_instruction: t.system_instruction.clone(),
                ..Default::default()
            })
            .collect();
        let spy = LaunchSpy::default();
        f.state.inbox.convert(id, &targets, &spy).expect("convert");
        spy.0.into_inner().unwrap()
    }

    /// UC-07a: no system instruction, but the worktree is still briefed from
    /// the item note and still starts with the architect.
    fn assert_falls_back_with_context(sent: &[String]) {
        assert_eq!(sent.len(), 1);
        let p = &sent[0];
        assert!(p.contains("Build the importer"), "{p}");
        assert!(p.contains(".ai/sebenza/inbox-note.md"), "{p}");
        assert!(p.contains("sebenza-architect"), "{p}");
        assert!(!p.contains("System instruction:"), "{p}");
    }

    // TS-47: with the agent disabled the dialog falls back, and convert
    // launches with the item note and the operator prompt.
    #[tokio::test]
    async fn with_the_agent_disabled_instructions_fall_back_and_convert_uses_the_operator_prompt() {
        let f = fixture();
        let path = project(&f, "acme-demo", true);
        let id = new_draft(&f);
        let resp = instructions(
            &f,
            &id,
            serde_json::json!([{ "project": path, "branch": "feat-x", "prompt": "Build the importer" }]),
            good_headers(),
        )
        .await
        .expect("a fallback is not an error")
        .0;
        assert_eq!(resp.status, "unavailable");
        assert!(resp.fallback);
        assert_eq!(resp.job_id, None);
        assert_eq!(resp.targets[0].system_instruction, None);

        assert_falls_back_with_context(&convert_with(&f, &id, &resp));
        let history = f.state.inbox.conversion_history(&id).unwrap();
        assert_eq!(history[0].system_instruction, None);
        assert!(history[0].architect_first);
    }

    // TS-47: a failed instruction job falls back the same way.
    #[tokio::test]
    async fn a_failed_instruction_job_falls_back_to_the_operator_prompt() {
        let f = agent_fixture("exit");
        let path = project(&f, "acme-demo", true);
        let id = new_draft(&f);
        let resp = instructions(
            &f,
            &id,
            serde_json::json!([{ "project": path, "branch": "feat-x", "prompt": "Build the importer" }]),
            good_headers(),
        )
        .await
        .expect("a fallback is not an error")
        .0;
        assert_eq!(resp.status, "failed");
        assert!(resp.fallback);
        assert!(resp.error.is_some());
        assert_eq!(resp.targets[0].system_instruction, None);
        assert_falls_back_with_context(&convert_with(&f, &id, &resp));
    }

    // TS-57-adjacent: instructions that do arrive launch architect-first and
    // are recorded on conversions[].
    #[tokio::test]
    async fn returned_instructions_launch_architect_first_and_are_recorded() {
        let f = agent_fixture("fixture:convert_instructions");
        let path = project(&f, "acme-demo", true);
        let id = new_draft(&f);
        let resp = instructions(
            &f,
            &id,
            serde_json::json!([{ "project": path, "branch": "feat-x", "prompt": "Build the importer" }]),
            good_headers(),
        )
        .await
        .unwrap()
        .0;
        let sent = convert_with(&f, &id, &resp);
        assert!(sent[0].contains("sebenza-architect"));
        assert!(sent[0].contains("Architect the streaming parser only"));
        let history = f.state.inbox.conversion_history(&id).unwrap();
        assert!(history[0].architect_first);
        assert!(history[0].system_instruction.is_some());
    }

    // UC-07: a plain "Create" with no reviewed instruction asks the agent
    // itself; a reviewed instruction is kept; an unavailable agent leaves the
    // targets unchanged.
    #[tokio::test]
    async fn convert_fills_missing_instructions_and_keeps_reviewed_ones() {
        let f = agent_fixture("fixture:convert_instructions");
        let path = project(&f, "acme-demo", true);
        let id = new_draft(&f);
        let plain = ConversionTarget {
            project_path: path.clone(),
            branch: "feat-x".into(),
            prompt: "Build the importer".into(),
            ..Default::default()
        };
        let filled =
            fill_missing_instructions(&f.state, &id, vec![plain.clone()], &good_headers()).await;
        assert!(
            filled[0]
                .system_instruction
                .as_deref()
                .is_some_and(|s| s.contains("Architect the streaming parser only")),
            "{filled:?}"
        );

        let reviewed = ConversionTarget {
            system_instruction: Some("Operator-edited".into()),
            ..plain.clone()
        };
        let kept = fill_missing_instructions(&f.state, &id, vec![reviewed], &good_headers()).await;
        assert_eq!(
            kept[0].system_instruction.as_deref(),
            Some("Operator-edited")
        );

        let off = fixture();
        let path = project(&off, "acme-demo", true);
        let id = new_draft(&off);
        let plain = ConversionTarget {
            project_path: path,
            ..plain
        };
        let unchanged =
            fill_missing_instructions(&off.state, &id, vec![plain], &good_headers()).await;
        assert_eq!(unchanged[0].system_instruction, None);
    }

    // TS-49 (route): comments are scanned too, and targets are validated.
    #[tokio::test]
    async fn instructions_validate_targets_guard_the_route_and_scan_comments() {
        let f = fixture();
        let path = project(&f, "acme-demo", false);
        let id = new_draft(&f);
        f.state
            .inbox
            .add_comment(
                &id,
                EventAuthor::operator(),
                Thread::Overall,
                "use sk-TEST-0000000000000000",
            )
            .unwrap();
        let ok = serde_json::json!([{ "project": path, "branch": "feat-x" }]);

        let resp = instructions(&f, &id, ok.clone(), good_headers())
            .await
            .expect("ok")
            .0;
        assert!(!resp.targets[0].sebenza_workspace);
        assert!(
            resp.advisories
                .iter()
                .any(|a| a.kind == "secret" && a.message.contains("comment")),
            "{:?}",
            resp.advisories
        );

        let unknown = serde_json::json!([{ "project": "/code/not-registered", "branch": "x" }]);
        assert_eq!(
            status(instructions(&f, &id, unknown, good_headers()).await),
            400
        );
        assert_eq!(
            status(
                instructions(
                    &f,
                    &id,
                    ok.clone(),
                    without(good_headers(), "authorization")
                )
                .await
            ),
            401
        );
        assert_eq!(
            status(
                instructions(
                    &f,
                    &id,
                    ok.clone(),
                    with(good_headers(), "host", "evil.test")
                )
                .await
            ),
            403
        );
        assert_eq!(
            status(instructions(&f, "01ARZ3NDEKTSV4RRFFQ69G5FAV", ok, good_headers()).await),
            404
        );
    }

    // The real runner launches architect-first only where the project has
    // a Sebenza workspace.
    #[tokio::test]
    async fn the_server_runner_detects_a_sebenza_workspace() {
        use crate::services::inbox_convert::ConversionRunner;
        let f = fixture();
        let with = project(&f, "with-workspace", true);
        let without = project(&f, "without-workspace", false);
        let runner = ServerConversionRunner::new(f.state.clone());
        let target = |p: &str| ConversionTarget {
            project_path: p.to_string(),
            ..Default::default()
        };
        assert!(runner.has_sebenza_workspace(&target(&with)));
        assert!(!runner.has_sebenza_workspace(&target(&without)));
    }

    // Step 4's refusals have documented statuses and codes, never a 500:
    // over a budget or the prompt byte limit is 422 `item_budget_exceeded`;
    // briefs that cannot be rendered, or a service built without a brief
    // context, are 503 `brief_unavailable` / `no_brief_context`.
    #[test]
    fn admission_errors_map_to_documented_codes() {
        use common::services::brief::{BudgetExceeded, PromptTooLarge};
        let cases = [
            (
                InboxServiceError::BudgetExceeded(BudgetExceeded {
                    role: "system-analyst".into(),
                    tokens: 10,
                    max_output: 5,
                    context_window: 12,
                }),
                422,
                "item_budget_exceeded",
            ),
            (
                InboxServiceError::PromptTooLarge(PromptTooLarge {
                    role: "solution-reviewer".into(),
                    bytes: 140_000,
                    limit: 131_071,
                }),
                422,
                "item_budget_exceeded",
            ),
            (
                InboxServiceError::BriefUnavailable("docs unreadable".into()),
                503,
                "brief_unavailable",
            ),
            (InboxServiceError::NoBriefContext, 503, "no_brief_context"),
        ];
        for (err, status, code) in cases {
            let what = err.to_string();
            let api = ApiError::from(err);
            assert_eq!(
                (api.status.as_u16(), api.code),
                (status, Some(code)),
                "{what}"
            );
        }
    }
}

#[cfg(test)]
pub(crate) mod diagram_tests {
    //! Loopback tests for diagram notes, the note-route body limit, the
    //! dry-run route and the Q7 sensitive-content gate (track
    //! `bpmn_diagram_notes_20261210`: TS-01..TS-11, TS-21..TS-23, TS-36,
    //! TS-37, TS-67).
    //!
    //! Every test takes `PIPELINE`: the validator's counters are process-wide,
    //! so tests that assert "libxml2 never ran" must not overlap.

    use crate::operator_e2e_tests::{Daemon, TOKEN};
    use common::bpmn::{BpmnValidator, ScanMode, ValidatorStats};
    use serde_json::{Value, json};
    use std::path::Path;
    use std::sync::{Arc, Mutex, OnceLock};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const MINIMAL: &str = include_str!("../../common/tests/fixtures/bpmn/minimal.bpmn");
    const FR02: &str = include_str!("../../common/tests/fixtures/bpmn/fr02_complete.bpmn");
    const MAX: usize = common::bpmn::MAX_DIAGRAM_BYTES;
    /// `2 × MAX_DIAGRAM_BYTES + 8 KiB`, the note-route body limit.
    const LIMIT: usize = 2 * MAX + 8 * 1024;

    static PIPELINE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn stats() -> ValidatorStats {
        BpmnValidator::shared().expect("validator").stats()
    }

    fn fake_ssn() -> String {
        format!("{}-{}-{}", "000", "00", "0000")
    }

    fn fake_token() -> String {
        format!("ghp_{}", "TEST".repeat(10))
    }

    fn item(d: &Daemon) -> String {
        d.state.inbox.create("Diagram item").unwrap().id
    }

    /// Every file of the store, by name, with its bytes: "state byte-equal".
    fn snapshot(d: &Daemon) -> Vec<(String, Vec<u8>)> {
        fn walk(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push((p.display().to_string(), std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&d.base.join("inbox"), &mut out);
        out.sort();
        out
    }

    async fn call(d: &Daemon, method: &str, path: &str, bearer: &str, body: Value) -> (u16, Value) {
        let mut c = d.spa(method, path, bearer);
        c.body = Some(body);
        d.send(c).await
    }

    async fn notes(d: &Daemon, id: &str) -> Value {
        let (code, v) = d
            .send(d.spa("GET", &format!("/api/inbox/{id}/notes"), TOKEN))
            .await;
        assert_eq!(code, 200, "{v}");
        v
    }

    async fn add(d: &Daemon, id: &str, note_type: &str, title: &str, body: &str) -> (u16, Value) {
        add_with(
            d,
            id,
            TOKEN,
            json!({"type": note_type, "title": title, "body": body}),
        )
        .await
    }

    /// POST a note with `extra` merged into the body and the current list hash.
    async fn add_with(d: &Daemon, id: &str, bearer: &str, mut extra: Value) -> (u16, Value) {
        let lh = notes(d, id).await["listHash"].clone();
        extra["expectedListHash"] = lh;
        call(d, "POST", &format!("/api/inbox/{id}/notes"), bearer, extra).await
    }

    async fn dry_run(d: &Daemon, id: &str, body: Value) -> (u16, Value) {
        call(
            d,
            "POST",
            &format!("/api/inbox/{id}/notes/diagram/validate"),
            TOKEN,
            body,
        )
        .await
    }

    fn in_plane(xml: &str, extra: &str) -> String {
        xml.replacen(
            "</bpmndi:BPMNPlane>",
            &format!("{extra}</bpmndi:BPMNPlane>"),
            1,
        )
    }

    fn padded_to(n: usize, filler: &str) -> String {
        let open = "<bpmn:documentation>";
        let close = "</bpmn:documentation>";
        let tag = "<bpmn:startEvent id=\"Start_1\" name=\"Request received\">";
        let base = MINIMAL.replacen(tag, &format!("{tag}{open}{close}"), 1);
        let mut fill = String::new();
        while base.len() + fill.len() + filler.len() <= n {
            fill.push_str(filler);
        }
        while base.len() + fill.len() < n {
            fill.push('x');
        }
        let out = base.replacen(
            &format!("{open}{close}"),
            &format!("{open}{fill}{close}"),
            1,
        );
        assert_eq!(out.len(), n);
        out
    }

    /// Sends `head` and then `body` in 16 KiB chunks (chunked encoding when
    /// `chunked`), stopping as soon as a response arrives. Returns the
    /// status, the response body and how many body bytes were written.
    async fn stream_send(
        d: &Daemon,
        head: String,
        body: Vec<u8>,
        chunked: bool,
    ) -> (u16, Value, usize) {
        let stream = tokio::net::TcpStream::connect(format!("127.0.0.1:{}", d.port))
            .await
            .unwrap();
        let (mut rd, mut wr) = stream.into_split();
        let got = Arc::new(Mutex::new(Vec::<u8>::new()));
        let sink = got.clone();
        let reader = tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            loop {
                match rd.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => sink.lock().unwrap().extend_from_slice(&buf[..n]),
                }
            }
        });
        let mut sent = 0;
        if wr.write_all(head.as_bytes()).await.is_ok() {
            for chunk in body.chunks(16 * 1024) {
                if !got.lock().unwrap().is_empty() {
                    break;
                }
                let framed = if chunked {
                    let mut f = format!("{:x}\r\n", chunk.len()).into_bytes();
                    f.extend_from_slice(chunk);
                    f.extend_from_slice(b"\r\n");
                    f
                } else {
                    chunk.to_vec()
                };
                if wr.write_all(&framed).await.is_err() {
                    break;
                }
                sent += chunk.len();
                tokio::time::sleep(std::time::Duration::from_millis(3)).await;
            }
            if chunked && got.lock().unwrap().is_empty() {
                let _ = wr.write_all(b"0\r\n\r\n").await;
            }
        }
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), reader).await;
        let raw = String::from_utf8_lossy(&got.lock().unwrap()).to_string();
        let (head, rest) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
        let status: u16 = head
            .split_whitespace()
            .nth(1)
            .unwrap_or("0")
            .parse()
            .unwrap_or(0);
        let text = if head
            .to_ascii_lowercase()
            .contains("transfer-encoding: chunked")
        {
            rest.split_once("\r\n")
                .map(|(_, t)| t.to_string())
                .unwrap_or_default()
        } else {
            rest.to_string()
        };
        let text = text.split("\r\n").next().unwrap_or("").to_string();
        let json = serde_json::from_str(&text).unwrap_or(Value::String(text));
        (status, json, sent)
    }

    fn post_head(d: &Daemon, path: &str, framing: &str) -> String {
        format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAuthorization: Bearer {TOKEN}\r\nOrigin: http://127.0.0.1:{port}\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\n{framing}\r\n",
            port = d.port
        )
    }

    /// A process-wide log capture, so lines written on blocking threads are
    /// caught too. Installed once; tests read it under `PIPELINE`.
    pub(crate) fn logs() -> Arc<Mutex<Vec<u8>>> {
        static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
        LOGS.get_or_init(|| {
            #[derive(Clone)]
            struct Buf(Arc<Mutex<Vec<u8>>>);
            impl std::io::Write for Buf {
                fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                    self.0.lock().unwrap().extend_from_slice(b);
                    Ok(b.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            let buf = Arc::new(Mutex::new(Vec::new()));
            let sink = Buf(buf.clone());
            let subscriber = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_ansi(false)
                .with_writer(move || sink.clone())
                .finish();
            let _ = tracing::subscriber::set_global_default(subscriber);
            buf
        })
        .clone()
    }

    // TS-01: a valid diagram is stored as a `diagram` note, and the stored
    // body re-validates.
    #[tokio::test]
    async fn ts01_a_valid_diagram_is_stored_and_revalidates() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        for (title, xml) in [("Minimal", MINIMAL), ("Claims flow", FR02)] {
            let (code, v) = add(&d, &id, "diagram", title, xml).await;
            assert_eq!(code, 201, "{title}: {v}");
            assert_eq!(v["note"]["type"], "diagram");
            assert_eq!(v["note"]["body"], xml);
        }
        let listed = notes(&d, &id).await;
        let stored: Vec<&Value> = listed["notes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["type"] == "diagram")
            .collect();
        assert_eq!(stored.len(), 2);
        for n in stored {
            let body = n["body"].as_str().unwrap();
            BpmnValidator::shared()
                .unwrap()
                .validate(body, ScanMode::Refuse)
                .expect("stored body re-validates");
            let (code, v) = dry_run(&d, &id, json!({"xml": body})).await;
            assert_eq!(code, 200, "{v}");
        }
    }

    // TS-02 / TS-03 / TS-06..TS-10: each step's rejection is a 422 with one
    // code, and the store is byte-equal afterwards, on add and on replace.
    #[tokio::test]
    async fn ts02_to_ts10_rejections_leave_the_store_byte_equal() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let (code, v) = add(&d, &id, "diagram", "Flow", MINIMAL).await;
        assert_eq!(code, 201, "{v}");
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        let hash = v["note"]["hash"].as_str().unwrap().to_string();
        let body = MINIMAL.trim_start_matches("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        let cases = [
            ("too_large", padded_to(MAX + 1, "x")),
            (
                "dtd_forbidden",
                format!("<!DOCTYPE bpmn:definitions>\n{body}"),
            ),
            ("not_xml", MINIMAL.replacen("</bpmn:definitions>", "", 1)),
            (
                "schema_invalid",
                MINIMAL.replacen(
                    "</bpmn:process>",
                    "<bpmn:frobnicate id=\"X\"/></bpmn:process>",
                    1,
                ),
            ),
            (
                "di_wrong_type",
                in_plane(
                    MINIMAL,
                    "<bpmndi:BPMNShape id=\"Bad_di\" bpmnElement=\"Flow_1\"><dc:Bounds x=\"1\" y=\"1\" width=\"1\" height=\"1\" /></bpmndi:BPMNShape>",
                ),
            ),
            (
                "di_unsupported_plane",
                FR02.replacen("bpmnElement=\"Collab_1\"", "bpmnElement=\"Process_1\"", 1),
            ),
            (
                "di_missing",
                MINIMAL.replacen("bpmnElement=\"Flow_2\"", "bpmnElement=\"Flow_1\"", 1),
            ),
            (
                "di_dangling",
                MINIMAL.replacen("bpmnElement=\"Task_1\"", "bpmnElement=\"Nope_1\"", 1),
            ),
        ];
        for (want, xml) in &cases {
            let before = snapshot(&d);
            let (code, v) = add(&d, &id, "diagram", "Bad", xml).await;
            assert_eq!((code, v["code"].as_str()), (422, Some(*want)), "add: {v}");
            assert!(v["error"].is_string(), "{v}");
            let (code, v) = call(
                &d,
                "PUT",
                &format!("/api/inbox/{id}/notes/{nid}"),
                TOKEN,
                json!({"body": xml, "expectedHash": hash}),
            )
            .await;
            assert_eq!(
                (code, v["code"].as_str()),
                (422, Some(*want)),
                "replace: {v}"
            );
            let (code, v) = dry_run(&d, &id, json!({"xml": xml})).await;
            assert_eq!(
                (code, v["code"].as_str()),
                (422, Some(*want)),
                "dry-run: {v}"
            );
            assert_eq!(snapshot(&d), before, "{want}: store unchanged");
        }
        // schema_invalid names line and namespace in `reasons`.
        let (_, v) = add(&d, &id, "diagram", "Bad", &cases[3].1).await;
        let reasons = v["reasons"].as_array().expect("reasons");
        assert!(
            reasons
                .iter()
                .any(|r| r.as_str().unwrap().contains("line")
                    && r.as_str().unwrap().contains("model")),
            "{v}"
        );
        // A text note turned into a diagram is validated too.
        let (code, t) = add(&d, &id, "general", "Text", "plain").await;
        assert_eq!(code, 201);
        let (code, v) = call(
            &d,
            "PUT",
            &format!(
                "/api/inbox/{id}/notes/{}",
                t["note"]["id"].as_str().unwrap()
            ),
            TOKEN,
            json!({"type": "diagram", "expectedHash": t["note"]["hash"]}),
        )
        .await;
        assert_eq!((code, v["code"].as_str()), (422, Some("not_xml")), "{v}");
    }

    // TS-02 / TS-21a: one decoded byte over is too_large before the parser
    // runs; exactly the cap (escape-heavy or multibyte) passes the pipeline.
    #[tokio::test]
    async fn ts02_ts21a_size_cap_counts_decoded_bytes() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let escaped = padded_to(MAX, "\"\\");
        let multibyte = padded_to(MAX, "é€😀");
        for (name, xml) in [("escape-heavy", &escaped), ("multibyte", &multibyte)] {
            let wire = serde_json::to_string(&json!({"xml": xml})).unwrap();
            assert!(
                wire.len() > MAX && wire.len() <= LIMIT,
                "{name}: {}",
                wire.len()
            );
            let (code, v) = dry_run(&d, &id, json!({"xml": xml})).await;
            assert_eq!(code, 200, "{name}: {v}");
        }
        let before = stats();
        let snap = snapshot(&d);
        let over = padded_to(MAX + 1, "x");
        let (code, v) = add(&d, &id, "diagram", "Big", &over).await;
        assert_eq!((code, v["code"].as_str()), (422, Some("too_large")), "{v}");
        let (code, v) = dry_run(&d, &id, json!({"xml": over})).await;
        assert_eq!((code, v["code"].as_str()), (422, Some("too_large")), "{v}");
        assert_eq!(
            stats().prepass_runs,
            before.prepass_runs,
            "parser never ran"
        );
        assert_eq!(stats().libxml2_runs, before.libxml2_runs);
        assert_eq!(snapshot(&d), snap);
    }

    // TS-21a (save half): a diagram of exactly MAX_DIAGRAM_BYTES is stored.
    #[tokio::test]
    async fn ts21a_a_diagram_at_the_cap_is_stored() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        for xml in [padded_to(MAX, "\"\\"), padded_to(MAX, "é€😀")] {
            let (code, v) = add(&d, &id, "diagram", "Big", &xml).await;
            assert_eq!(code, 201, "{v}");
        }
    }

    // TS-21b: a request over the note-route limit is refused while it
    // streams, in the existing error shape, without reading it all.
    #[tokio::test]
    async fn ts21b_oversize_requests_are_refused_while_streaming() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let total = 4 * 1024 * 1024;
        let mut body = br#"{"type":"diagram","title":"x","expectedListHash":"x","body":""#.to_vec();
        body.resize(total, b'a');
        for path in [
            format!("/api/inbox/{id}/notes"),
            format!("/api/inbox/{id}/notes/diagram/validate"),
        ] {
            let (code, v, sent) = stream_send(
                &d,
                post_head(&d, &path, "Transfer-Encoding: chunked\r\n"),
                body.clone(),
                true,
            )
            .await;
            assert_eq!(code, 413, "{path}: {v}");
            assert_eq!(v["code"], "too_large", "{path}: {v}");
            assert!(v["error"].is_string());
            assert!(sent < LIMIT + 256 * 1024, "{path}: read on to {sent} bytes");
            assert!(sent < total);

            let (code, v, _) = stream_send(
                &d,
                post_head(&d, &path, &format!("Content-Length: {}\r\n", LIMIT + 1)),
                vec![b'a'; LIMIT + 1],
                false,
            )
            .await;
            assert_eq!(
                (code, v["code"].as_str()),
                (413, Some("too_large")),
                "{path}: {v}"
            );
        }
        // PUT on a note is limited the same way.
        let path = format!("/api/inbox/{id}/notes/n1");
        let head =
            post_head(&d, &path, "Transfer-Encoding: chunked\r\n").replacen("POST", "PUT", 1);
        let (code, v, _) = stream_send(&d, head, body.clone(), true).await;
        assert_eq!((code, v["code"].as_str()), (413, Some("too_large")), "{v}");
    }

    // TS-21: existing text-note requests (one with an `encoding` field) and
    // neighbouring routes keep their shapes, limits and 4xx.
    #[tokio::test]
    async fn ts21_text_notes_and_neighbouring_routes_are_unchanged() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let (code, v) = add_with(
            &d,
            &id,
            TOKEN,
            json!({"type": "general", "title": "Plain", "body": "hello\r\nworld", "encoding": "base64"}),
        )
        .await;
        assert_eq!(code, 201, "{v}");
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&v), ["listHash", "note", "notes"]);
        assert_eq!(keys(&v["note"]), ["body", "hash", "id", "title", "type"]);
        assert_eq!(
            v["note"]["body"], "hello\nworld",
            "encoding ignored, CRLF folded as before"
        );

        let (code, v) = call(
            &d,
            "POST",
            &format!("/api/inbox/{id}/notes"),
            TOKEN,
            json!({"type": "general", "title": "T", "body": "x", "expectedListHash": "stale"}),
        )
        .await;
        assert_eq!(code, 409);
        assert_eq!(keys(&v), ["current", "error", "listHash"]);
        assert_eq!(v["error"], "the note changed since you read it");

        let (code, v) = add(&d, &id, "general", "Big", &"x".repeat(16 * 1024 + 1)).await;
        assert_eq!(code, 413, "{v}");
        assert_eq!(
            keys(&v),
            ["error"],
            "the text-note cap keeps its shape: {v}"
        );

        let (code, v) = call(
            &d,
            "POST",
            &format!("/api/inbox/{id}/notes"),
            TOKEN,
            json!({"title": "no type"}),
        )
        .await;
        assert_eq!(code, 422);
        assert!(
            v.as_str()
                .unwrap()
                .starts_with("Failed to deserialize the JSON body"),
            "{v}"
        );

        // The reorder route keeps axum's 2 MiB default, well above the note limit.
        let order: Vec<String> = (0..40_000).map(|i| format!("id{i:05}")).collect();
        let (code, v) = call(
            &d,
            "POST",
            &format!("/api/inbox/{id}/notes/reorder"),
            TOKEN,
            json!({"order": order, "expectedListHash": "stale"}),
        )
        .await;
        assert_ne!(code, 413, "{v}");
        assert_eq!(code, 409, "{v}");
    }

    // TS-21c: the dry-run body is exactly {xml, replaces_note_id?}; its
    // path, /notes/reorder and a legacy note called `diagram` stay apart.
    #[tokio::test]
    async fn ts21c_the_dry_run_body_is_exact_and_routes_stay_apart() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let (code, v) = dry_run(&d, &id, json!({"xml": MINIMAL})).await;
        assert_eq!((code, &v), (200, &json!({"ok": true})));
        let (code, v) = dry_run(&d, &id, json!({"xml": MINIMAL, "replaces_note_id": "n1"})).await;
        assert_eq!(code, 200, "{v}");
        let (code, v) = dry_run(&d, &id, json!({"xml": MINIMAL, "replaces_note_id": "zz99"})).await;
        assert_eq!(code, 404, "{v}");
        for extra in [
            json!({"xml": MINIMAL, "title": "x"}),
            json!({"xml": MINIMAL, "encoding": "base64"}),
            json!({"xml": MINIMAL, "replacesNoteId": "n1"}),
            json!({"replaces_note_id": "n1"}),
        ] {
            let (code, v) = dry_run(&d, &id, extra.clone()).await;
            assert_eq!(code, 422, "{extra}: {v}");
        }
        let (code, _) = d
            .send(d.spa(
                "GET",
                &format!("/api/inbox/{id}/notes/diagram/validate"),
                TOKEN,
            ))
            .await;
        assert_eq!(code, 405);
        let (code, _) = d
            .send(d.spa("POST", "/api/inbox/nope/notes/diagram/validate", TOKEN))
            .await;
        assert_ne!(code, 200);

        // A legacy note whose id is `diagram` is still reached by {nid}.
        d.store
            .force_write_body(
                &id,
                "<!-- sebenza:note id=diagram type=general title=\"Legacy\" -->\nold\n\
<!-- sebenza:note id=aa11 type=general title=\"Other\" -->\nother\n",
            )
            .unwrap();
        let listed = notes(&d, &id).await;
        let legacy = &listed["notes"][0];
        assert_eq!(legacy["id"], "diagram");
        let (code, v) = call(
            &d,
            "PUT",
            &format!("/api/inbox/{id}/notes/diagram"),
            TOKEN,
            json!({"body": "new", "expectedHash": legacy["hash"]}),
        )
        .await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["note"]["body"], "new");
        let (code, v) = call(
            &d,
            "POST",
            &format!("/api/inbox/{id}/notes/reorder"),
            TOKEN,
            json!({"order": ["aa11", "diagram"], "expectedListHash": v["listHash"]}),
        )
        .await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["notes"][0]["id"], "aa11");

        // `/deleted-notes` sits outside `/notes/{nid}`.
        let (code, v) = deleted_notes(&d, &id).await;
        assert_eq!(code, 200, "{v}");
        assert!(v.is_array(), "{v}");
        let (code, _) = d
            .send(d.spa("POST", &format!("/api/inbox/{id}/deleted-notes"), TOKEN))
            .await;
        assert_eq!(code, 405, "only GET");
    }

    // TS-22: CRLF and lone CR are stored as LF with trailing whitespace kept;
    // the stored hash is the next write's expected hash and `hash_before`.
    #[tokio::test]
    async fn ts22_line_endings_are_stored_as_lf() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        // The first three line ends CRLF, the rest lone CR.
        let mut sent = String::new();
        for (i, line) in MINIMAL.split_inclusive('\n').enumerate() {
            sent.push_str(line.trim_end_matches('\n'));
            if line.ends_with('\n') {
                sent.push_str(if i < 3 { "\r\n" } else { "\r" });
            }
        }
        sent.push_str("  \t");
        let want = format!("{MINIMAL}  \t");
        let (code, v) = add(&d, &id, "diagram", "Flow", &sent).await;
        assert_eq!(code, 201, "{v}");
        assert_eq!(v["note"]["body"], want.as_str());
        let listed = notes(&d, &id).await;
        let stored = listed["notes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["type"] == "diagram")
            .unwrap()
            .clone();
        assert_eq!(stored["body"], want.as_str());
        assert_eq!(stored["hash"], v["note"]["hash"]);
        let nid = stored["id"].as_str().unwrap();
        let (code, again) = call(
            &d,
            "PUT",
            &format!("/api/inbox/{id}/notes/{nid}"),
            TOKEN,
            json!({"body": sent, "expectedHash": stored["hash"]}),
        )
        .await;
        assert_eq!(code, 200, "{again}");
        assert_eq!(
            again["note"]["hash"], stored["hash"],
            "same bytes, same hash"
        );
        let updated = d.audit.with("inbox.note.updated");
        assert_eq!(
            updated.last().unwrap().hash_before.as_deref(),
            stored["hash"].as_str()
        );
    }

    // TS-23: the dry-run stores nothing, with or without replaces_note_id,
    // and a save re-runs the whole pipeline.
    #[tokio::test]
    async fn ts23_the_dry_run_stores_nothing_and_saves_revalidate() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let (_, v) = add(&d, &id, "diagram", "Flow", MINIMAL).await;
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        let before = snapshot(&d);
        for body in [
            json!({"xml": FR02}),
            json!({"xml": FR02, "replaces_note_id": nid}),
        ] {
            let (code, v) = dry_run(&d, &id, body).await;
            assert_eq!(code, 200, "{v}");
            assert_eq!(snapshot(&d), before, "nothing stored");
        }
        let after_dry_run = stats().libxml2_runs;
        let (code, v) = add(&d, &id, "diagram", "Claims", FR02).await;
        assert_eq!(code, 201, "{v}");
        assert!(
            stats().libxml2_runs > after_dry_run,
            "the save validated again"
        );
    }

    // TS-11: three concurrent hostile saves are refused by the pre-pass; at
    // most two validations run at once and other routes still answer.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ts11_concurrent_hostile_saves_are_bounded() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let deep = MINIMAL.replacen(
            "<bpmn:process id=\"Process_1\" isExecutable=\"false\">",
            &format!(
                "<bpmn:process id=\"Process_1\" isExecutable=\"false\"><bpmn:extensionElements><x:a xmlns:x=\"urn:x\">{}{}</x:a></bpmn:extensionElements>",
                "<x:a>".repeat(9_000),
                "</x:a>".repeat(9_000)
            ),
            1,
        );
        let lh = notes(&d, &id).await["listHash"].clone();
        let before = stats();
        let path = format!("/api/inbox/{id}/notes");
        let save = || {
            call(
                &d,
                "POST",
                &path,
                TOKEN,
                json!({"type": "diagram", "title": "Bomb", "body": deep, "expectedListHash": lh}),
            )
        };
        let (a, b, c, other) = tokio::join!(
            save(),
            save(),
            save(),
            d.send(d.spa("GET", &format!("/api/inbox/{id}"), TOKEN))
        );
        for (code, v) in [a, b, c] {
            assert_eq!((code, v["code"].as_str()), (422, Some("too_large")), "{v}");
        }
        assert_eq!(other.0, 200, "other routes answer");
        let after = stats();
        assert!(after.peak_concurrency <= 2, "{after:?}");
        assert_eq!(after.libxml2_runs, before.libxml2_runs, "libxml2 never ran");
    }

    // TS-36: a synthetic SSN or token in a text note, a diagram, a title, a
    // replace or a whole-body save is refused with category and location
    // (never the text); the control token cannot confirm; the operator can.
    #[tokio::test]
    async fn ts36_sensitive_writes_need_the_operator_to_confirm() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let op = d.operator_token().await;
        let id = item(&d);
        let ssn = fake_ssn();
        let token = fake_token();
        let diagram = MINIMAL.replacen("Review request", &format!("Use {token}"), 1);
        let diagram_line = diagram.lines().position(|l| l.contains(&token)).unwrap() + 1;
        let cases = [
            (
                json!({"type": "general", "title": "Note", "body": format!("first\npatient {ssn}")}),
                "likely_phi",
                "body line 2".to_string(),
                &ssn,
            ),
            (
                json!({"type": "general", "title": format!("About {ssn}"), "body": "clean"}),
                "likely_phi",
                "title line 1".to_string(),
                &ssn,
            ),
            (
                json!({"type": "diagram", "title": "Flow", "body": diagram}),
                "secret",
                format!("body line {diagram_line}"),
                &token,
            ),
        ];
        for (body, category, location, probe) in &cases {
            let before = snapshot(&d);
            let (code, v) = add_with(&d, &id, TOKEN, body.clone()).await;
            assert_eq!(
                (code, v["code"].as_str()),
                (422, Some("sensitive_content")),
                "{v}"
            );
            assert_eq!(v["category"], *category, "{v}");
            assert_eq!(v["location"], location.as_str(), "{v}");
            assert!(!v.to_string().contains(probe.as_str()), "{v}");

            let mut confirmed = body.clone();
            confirmed["confirm_sensitive"] = json!(true);
            let (code, v) = add_with(&d, &id, TOKEN, confirmed.clone()).await;
            assert_eq!(
                (code, v["code"].as_str()),
                (403, Some("operator_required")),
                "{v}"
            );
            assert_eq!(snapshot(&d), before, "nothing stored until confirmed");

            let (code, v) = add_with(&d, &id, &op, confirmed).await;
            assert_eq!(code, 201, "the operator confirms: {v}");
        }

        // Replace.
        let (_, v) = add(&d, &id, "general", "Clean", "clean").await;
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        let replace = json!({"body": format!("now {ssn}"), "expectedHash": v["note"]["hash"]});
        let path = format!("/api/inbox/{id}/notes/{nid}");
        let (code, v) = call(&d, "PUT", &path, TOKEN, replace.clone()).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (422, Some("sensitive_content")),
            "{v}"
        );
        assert!(!v.to_string().contains(&ssn));
        let mut confirmed = replace.clone();
        confirmed["confirm_sensitive"] = json!(true);
        let (code, v) = call(&d, "PUT", &path, TOKEN, confirmed.clone()).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (403, Some("operator_required")),
            "{v}"
        );
        let (code, v) = call(&d, "PUT", &path, &op, confirmed).await;
        assert_eq!(code, 200, "{v}");

        // Whole-body save: only changed notes are scanned.
        let draft = d.state.inbox.get(&id).unwrap().0;
        let crate::domain::model::InboxDraftView::Parsed(draft) = draft else {
            panic!("parsed")
        };
        let hash = common::domain::model::FileRevision::of_body(&draft.body).body_hash;
        let grown = format!(
            "{}<!-- sebenza:note id=zz11 type=general title=\"New\" -->\nnew {ssn}\n",
            draft.body
        );
        let save = json!({"expectedHash": hash, "body": grown});
        let path = format!("/api/inbox/{id}/body");
        let before = snapshot(&d);
        let (code, v) = call(&d, "PUT", &path, TOKEN, save.clone()).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (422, Some("sensitive_content")),
            "{v}"
        );
        assert_eq!(v["location"], "body line 1", "{v}");
        assert!(!v.to_string().contains(&ssn));
        let mut confirmed = save.clone();
        confirmed["confirm_sensitive"] = json!(true);
        let (code, v) = call(&d, "PUT", &path, TOKEN, confirmed.clone()).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (403, Some("operator_required")),
            "{v}"
        );
        assert_eq!(snapshot(&d), before);
        let (code, v) = call(&d, "PUT", &path, &op, confirmed).await;
        assert_eq!(code, 200, "{v}");
        // Unchanged notes holding confirmed content do not block a later save.
        let hash = v["bodyHash"].clone();
        let body = v["body"].as_str().unwrap().to_string();
        let (code, v) = call(
            &d,
            "PUT",
            &path,
            TOKEN,
            json!({"expectedHash": hash, "body": body}),
        )
        .await;
        assert_eq!(code, 200, "{v}");
    }

    // TS-37: successful and failed saves write no body text to the logs; a
    // confirmation is logged with item, note and category only.
    #[tokio::test]
    async fn ts37_no_body_text_reaches_the_logs() {
        let _g = PIPELINE.lock().await;
        let logs = logs();
        let d = Daemon::start().await;
        let op = d.operator_token().await;
        let id = item(&d);
        let marker = format!("MARKER{}x{}", std::process::id(), id.len() * 7919);
        let ssn = fake_ssn();
        let good = MINIMAL.replacen("Review request", &marker, 1);
        let (code, v) = add(&d, &id, "diagram", "Flow", &good).await;
        assert_eq!(code, 201, "{v}");
        let bad = good.replacen("</bpmn:process>", "<bpmn:frobnicate/></bpmn:process>", 1);
        assert_eq!(add(&d, &id, "diagram", "Flow", &bad).await.0, 422);
        assert_eq!(
            add(&d, &id, "general", &marker, &format!("{marker} {ssn}"))
                .await
                .0,
            422
        );
        let (code, v) = add_with(
            &d,
            &id,
            &op,
            json!({"type": "general", "title": "T", "body": format!("{marker} {ssn}"), "confirm_sensitive": true}),
        )
        .await;
        assert_eq!(code, 201, "{v}");
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        let text = String::from_utf8_lossy(&logs.lock().unwrap()).to_string();
        assert!(!text.contains(&marker), "body text in logs");
        assert!(!text.contains(&ssn), "matched text in logs");
        let confirmation = text
            .lines()
            .find(|l| l.contains("sensitive") && l.contains(&id) && l.contains(&nid))
            .unwrap_or_else(|| panic!("no confirmation line for {id}/{nid}"));
        assert!(confirmation.contains("likely_phi"), "{confirmation}");
    }

    // TS-67: after diagram writes, the draft and events.jsonl are mode 0600.
    #[tokio::test]
    async fn ts67_store_files_stay_private() {
        use std::os::unix::fs::PermissionsExt;
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let (code, v) = add(&d, &id, "diagram", "Flow", MINIMAL).await;
        assert_eq!(code, 201, "{v}");
        let (code, v) = call(
            &d,
            "PUT",
            &format!(
                "/api/inbox/{id}/notes/{}",
                v["note"]["id"].as_str().unwrap()
            ),
            TOKEN,
            json!({"body": FR02, "expectedHash": v["note"]["hash"]}),
        )
        .await;
        assert_eq!(code, 200, "{v}");
        let (code, v) = call(
            &d,
            "POST",
            &format!("/api/inbox/{id}/comments"),
            TOKEN,
            json!({"body": "looks right"}),
        )
        .await;
        assert!(code < 300, "{v}");
        let log = std::fs::read_to_string(d.base.join("inbox").join(format!("{id}.events.jsonl")))
            .unwrap();
        assert!(
            log.contains("\"note_version\""),
            "the replace wrote history"
        );
        for suffix in ["md", "events.jsonl"] {
            let p = d.base.join("inbox").join(format!("{id}.{suffix}"));
            let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{suffix}");
        }
    }

    // --- Phase 5: note history routes (TS-15..TS-77) ---------------------

    fn events_text(d: &Daemon, id: &str) -> String {
        std::fs::read_to_string(d.base.join("inbox").join(format!("{id}.events.jsonl")))
            .unwrap_or_default()
    }

    fn version_events(d: &Daemon, id: &str) -> Vec<Value> {
        events_text(d, id)
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v["type"] == "note_version")
            .collect()
    }

    fn draft_bytes(d: &Daemon, id: &str) -> Vec<u8> {
        std::fs::read(d.base.join("inbox").join(format!("{id}.md"))).unwrap()
    }

    /// PUT one note's body as `caller` (no marker when `None`).
    async fn put_as(
        d: &Daemon,
        id: &str,
        nid: &str,
        bearer: &str,
        caller: Option<&str>,
        body: Value,
    ) -> (u16, Value) {
        let mut c = d.spa("PUT", &format!("/api/inbox/{id}/notes/{nid}"), bearer);
        if let Some(caller) = caller {
            c.extra.push(("x-sebenza-caller", caller.to_string()));
        }
        c.body = Some(body);
        d.send(c).await
    }

    /// Replace a note's body with the control token, reading its hash first.
    async fn replace(d: &Daemon, id: &str, nid: &str, body: &str) -> (u16, Value) {
        let hash = note_hash(d, id, nid).await;
        put_as(
            d,
            id,
            nid,
            TOKEN,
            None,
            json!({"body": body, "expectedHash": hash}),
        )
        .await
    }

    async fn note_hash(d: &Daemon, id: &str, nid: &str) -> Value {
        notes(d, id).await["notes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == nid)
            .unwrap_or_else(|| panic!("no note {nid}"))["hash"]
            .clone()
    }

    async fn delete_note(d: &Daemon, id: &str, nid: &str) -> (u16, Value) {
        let lh = notes(d, id).await["listHash"].as_str().unwrap().to_string();
        d.send(d.spa(
            "DELETE",
            &format!("/api/inbox/{id}/notes/{nid}?expectedListHash={lh}"),
            TOKEN,
        ))
        .await
    }

    async fn get(d: &Daemon, path: &str, bearer: &str) -> (u16, Value) {
        d.send(d.spa("GET", path, bearer)).await
    }

    /// The version list, read with the operator token.
    async fn versions(d: &Daemon, id: &str, nid: &str, query: &str) -> (u16, Value) {
        let op = d.operator_token().await;
        get(
            d,
            &format!("/api/inbox/{id}/notes/{nid}/versions{query}"),
            &op,
        )
        .await
    }

    /// The deleted-notes list, read with the operator token.
    async fn deleted_notes(d: &Daemon, id: &str) -> (u16, Value) {
        let op = d.operator_token().await;
        get(d, &format!("/api/inbox/{id}/deleted-notes"), &op).await
    }

    async fn version(d: &Daemon, id: &str, nid: &str, n: u32, bearer: &str) -> (u16, Value) {
        get(
            d,
            &format!("/api/inbox/{id}/notes/{nid}/versions/{n}"),
            bearer,
        )
        .await
    }

    // TS-15: a replace with a stale hash is the existing 409 and changes
    // nothing; a retry with the fresh hash succeeds and versions the note.
    #[tokio::test]
    async fn ts15_a_stale_replace_conflicts_and_a_fresh_retry_succeeds() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let (_, v) = add(&d, &id, "diagram", "Flow", MINIMAL).await;
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        let first = v["note"]["hash"].clone();
        assert_eq!(replace(&d, &id, &nid, FR02).await.0, 200);
        let before = snapshot(&d);
        let (code, v) = put_as(
            &d,
            &id,
            &nid,
            TOKEN,
            None,
            json!({"body": MINIMAL, "expectedHash": first}),
        )
        .await;
        assert_eq!(code, 409, "{v}");
        assert_eq!(v["current"]["body"], FR02, "the existing conflict body");
        assert_eq!(snapshot(&d), before, "state unchanged");
        let (code, v) = replace(&d, &id, &nid, MINIMAL).await;
        assert_eq!(code, 200, "{v}");
        let (code, listed) = versions(&d, &id, &nid, "").await;
        assert_eq!(code, 200, "{listed}");
        assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
    }

    // TS-17: a diagram and a text note, each replaced twice through the UI,
    // API and CLI paths: versions 1 and 2 hold the prior bodies and the
    // actor; the version's SHA-1 is the audit's `hash_before`.
    #[tokio::test]
    async fn ts17_versions_hold_prior_bodies_and_the_actor() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let op = d.operator_token().await;
        let id = item(&d);
        let renamed = |s: &str| MINIMAL.replacen("Review request", s, 1);
        let cases = [
            (
                "diagram",
                [MINIMAL.to_string(), renamed("Check"), renamed("Approve")],
                [Some("ui"), Some("cli")],
            ),
            (
                "general",
                ["one".to_string(), "two".to_string(), "three".to_string()],
                [None, Some("cli")],
            ),
        ];
        for (note_type, bodies, callers) in cases {
            let (code, v) = add(&d, &id, note_type, "Flow", &bodies[0]).await;
            assert_eq!(code, 201, "{v}");
            let nid = v["note"]["id"].as_str().unwrap().to_string();
            let mut prior = vec![v["note"]["hash"].clone()];
            for (i, caller) in callers.iter().enumerate() {
                let hash = prior.last().unwrap().clone();
                let (code, v) = put_as(
                    &d,
                    &id,
                    &nid,
                    TOKEN,
                    *caller,
                    json!({"body": bodies[i + 1], "expectedHash": hash}),
                )
                .await;
                assert_eq!(code, 200, "{v}");
                prior.push(v["note"]["hash"].clone());
            }
            let (code, listed) = versions(&d, &id, &nid, "").await;
            assert_eq!(code, 200, "{listed}");
            let listed = listed.as_array().unwrap().clone();
            assert_eq!(listed.len(), 2, "{note_type}: {listed:?}");
            let audits: Vec<_> = d
                .audit
                .with("inbox.note.updated")
                .into_iter()
                .filter(|r| r.note_id.as_deref() == Some(nid.as_str()))
                .collect();
            for (i, caller) in callers.iter().enumerate() {
                let v = &listed[i];
                assert_eq!(v["version"], i as u64 + 1);
                assert_eq!(v["kind"], "replaced");
                assert_eq!(v["caller"].as_str(), *caller, "{v}");
                assert_eq!(v["note_hash"], prior[i]);
                assert_eq!(v["note_hash"].as_str(), audits[i].hash_before.as_deref());
                assert_eq!(v["bytes"], bodies[i].len() as u64);
                let (code, fetched) = version(&d, &id, &nid, i as u32 + 1, &op).await;
                assert_eq!(code, 200, "{fetched}");
                assert_eq!(fetched["body"], bodies[i].as_str(), "fetched bytes equal");
                assert_eq!(fetched["sha256"], v["sha256"]);
            }
        }
    }

    // TS-18: versions 1..3: the list is metadata only, a fetch is one body,
    // an unknown version is 404 and the latest note is unchanged.
    #[tokio::test]
    async fn ts18_the_list_is_metadata_and_a_fetch_is_one_body() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let op = d.operator_token().await;
        let id = item(&d);
        let (_, v) = add(&d, &id, "general", "T", "v0").await;
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        for b in ["v1", "v2", "v3"] {
            assert_eq!(replace(&d, &id, &nid, b).await.0, 200);
        }
        let latest = notes(&d, &id).await;
        let (code, listed) = versions(&d, &id, &nid, "").await;
        assert_eq!(code, 200, "{listed}");
        let rows = listed.as_array().unwrap();
        assert_eq!(
            rows.iter()
                .map(|r| r["version"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
        let mut keys: Vec<&String> = rows[0].as_object().unwrap().keys().collect();
        keys.sort();
        for want in [
            "at",
            "bytes",
            "caller",
            "duplicate",
            "kind",
            "note_hash",
            "sha256",
            "version",
        ] {
            assert!(keys.iter().any(|k| *k == want), "{want} missing: {keys:?}");
        }
        assert!(!listed.to_string().contains("\"body\""), "metadata only");
        let (code, v) = version(&d, &id, &nid, 2, &op).await;
        assert_eq!((code, v["body"].as_str()), (200, Some("v1")), "{v}");
        let (code, v) = version(&d, &id, &nid, 9, &op).await;
        assert_eq!(code, 404, "{v}");
        let (code, v) = versions(&d, &id, "zz99", "").await;
        assert_eq!(code, 404, "{v}");
        assert_eq!(notes(&d, &id).await, latest, "latest unchanged");
    }

    // TS-18b: a deleted note keeps its versions and a final `deleted` one;
    // "Deleted notes" lists it; deleting the item removes the history.
    #[tokio::test]
    async fn ts18b_a_deleted_note_is_listed_until_the_item_goes() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let op = d.operator_token().await;
        let id = item(&d);
        let (_, v) = add(&d, &id, "general", "Gone", "v0").await;
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        assert_eq!(replace(&d, &id, &nid, "v1").await.0, 200);
        assert_eq!(replace(&d, &id, &nid, "v2").await.0, 200);
        let (code, v) = delete_note(&d, &id, &nid).await;
        assert_eq!(code, 200, "{v}");
        let (code, listed) = versions(&d, &id, &nid, "").await;
        assert_eq!(code, 200, "{listed}");
        let kinds: Vec<&str> = listed
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["replaced", "replaced", "deleted"]);
        let (code, v) = version(&d, &id, &nid, 3, &op).await;
        assert_eq!((code, v["body"].as_str()), (200, Some("v2")), "{v}");
        let (code, deleted) = deleted_notes(&d, &id).await;
        assert_eq!(code, 200, "{deleted}");
        let row = &deleted[0];
        assert_eq!(row["note_id"], nid.as_str());
        assert_eq!(row["generation"], 1);
        assert_eq!(row["title"], "Gone");
        assert!(row["deleted_at"].is_string(), "{row}");

        let (code, v) = d
            .send(d.spa("DELETE", &format!("/api/inbox/{id}"), TOKEN))
            .await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(versions(&d, &id, &nid, "").await.0, 404);
        assert_eq!(version(&d, &id, &nid, 1, &op).await.0, 404);
        assert_eq!(deleted_notes(&d, &id).await.0, 404);
        assert!(
            !d.base
                .join("inbox")
                .join(format!("{id}.events.jsonl"))
                .exists(),
            "events.jsonl absent from disk"
        );
    }

    // TS-18a / TS-22 / TS-77 (route side): a refused replace and a
    // same-content PUT write no event and leave the draft as it was.
    #[tokio::test]
    async fn ts18a_ts22_ts77_refusals_and_identical_resaves_write_nothing() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let (_, v) = add(&d, &id, "diagram", "Flow", MINIMAL).await;
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        let hash = v["note"]["hash"].clone();
        let (draft, log) = (draft_bytes(&d, &id), events_text(&d, &id));
        let crlf = MINIMAL.replace('\n', "\r\n");
        let (code, v) = put_as(
            &d,
            &id,
            &nid,
            TOKEN,
            None,
            json!({"body": crlf, "expectedHash": hash}),
        )
        .await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["note"]["hash"], hash);
        let bad = MINIMAL.replacen("</bpmn:process>", "<bpmn:frobnicate/></bpmn:process>", 1);
        let (code, v) = put_as(
            &d,
            &id,
            &nid,
            TOKEN,
            None,
            json!({"body": bad, "expectedHash": hash}),
        )
        .await;
        assert_eq!(
            (code, v["code"].as_str()),
            (422, Some("schema_invalid")),
            "{v}"
        );
        let (code, _) = put_as(
            &d,
            &id,
            &nid,
            TOKEN,
            None,
            json!({"body": FR02, "expectedHash": "0000"}),
        )
        .await;
        assert_eq!(code, 409);
        assert_eq!(draft_bytes(&d, &id), draft, "no draft write");
        assert_eq!(events_text(&d, &id), log, "no event");
        assert!(version_events(&d, &id).is_empty());
    }

    // TS-65: a whole-body save versions each changed note (one write id), an
    // invalid diagram refuses the whole save, and an unchanged legacy note
    // that would hit the scan does not block.
    #[tokio::test]
    async fn ts65_a_whole_body_save_versions_each_changed_note() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let id = item(&d);
        let ssn = fake_ssn();
        d.store
            .force_write_body(
                &id,
                &format!(
                    "<!-- sebenza:note id=tt11 type=general title=\"Text\" -->\ntext\n\
<!-- sebenza:note id=dd11 type=diagram title=\"Flow\" -->\n{MINIMAL}\
<!-- sebenza:note id=ll11 type=general title=\"Legacy\" -->\nold {ssn}\n"
                ),
            )
            .unwrap();
        let before = version_events(&d, &id).len();
        let save = |text: &str, xml: &str| {
            format!(
                "<!-- sebenza:note id=tt11 type=general title=\"Text\" -->\n{text}\n\
<!-- sebenza:note id=dd11 type=diagram title=\"Flow\" -->\n{xml}\
<!-- sebenza:note id=ll11 type=general title=\"Legacy\" -->\nold {ssn}\n"
            )
        };
        let draft = d.state.inbox.get(&id).unwrap().0;
        let crate::domain::model::InboxDraftView::Parsed(draft) = draft else {
            panic!("parsed")
        };
        let hash = common::domain::model::FileRevision::of_body(&draft.body).body_hash;
        let path = format!("/api/inbox/{id}/body");
        let bad = MINIMAL.replacen("</bpmn:process>", "<bpmn:frobnicate/></bpmn:process>", 1);
        let snap = snapshot(&d);
        let (code, v) = call(
            &d,
            "PUT",
            &path,
            TOKEN,
            json!({"expectedHash": hash, "body": save("text 2", &bad)}),
        )
        .await;
        assert_eq!(
            (code, v["code"].as_str()),
            (422, Some("schema_invalid")),
            "{v}"
        );
        assert_eq!(v["noteId"], "dd11", "{v}");
        assert_eq!(snapshot(&d), snap, "draft byte-equal on refusal");

        let good = MINIMAL.replacen("Review request", "Check", 1);
        let (code, v) = call(
            &d,
            "PUT",
            &path,
            TOKEN,
            json!({"expectedHash": hash, "body": save("text 2", &good)}),
        )
        .await;
        assert_eq!(code, 200, "the unchanged legacy note does not block: {v}");
        let lines = version_events(&d, &id);
        let new: Vec<&Value> = lines[before..].iter().collect();
        assert_eq!(new.len(), 2, "{new:?}");
        assert_eq!(new[0]["write_id"], new[1]["write_id"], "one write");
        let mut ids: Vec<&str> = new.iter().map(|l| l["note_id"].as_str().unwrap()).collect();
        ids.sort();
        assert_eq!(ids, ["dd11", "tt11"]);
        for nid in ["dd11", "tt11"] {
            let (code, listed) = versions(&d, &id, nid, "").await;
            assert_eq!(
                (code, listed.as_array().map(Vec::len)),
                (200, Some(1)),
                "{listed}"
            );
        }
    }

    // TS-71: a version body, the version list and /deleted-notes need the
    // operator token; the control token gets 403 `operator_required` and no
    // metadata.
    #[tokio::test]
    async fn ts71_version_bodies_and_lists_need_the_operator() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let op = d.operator_token().await;
        let id = item(&d);
        let marker = format!("BODY{}", id.len() * 31);
        let (_, v) = add(&d, &id, "general", "T", &marker).await;
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        assert_eq!(replace(&d, &id, &nid, "next").await.0, 200);
        for path in [
            format!("/api/inbox/{id}/notes/{nid}/versions/1"),
            format!("/api/inbox/{id}/notes/{nid}/versions"),
            format!("/api/inbox/{id}/deleted-notes"),
        ] {
            let (code, v) = get(&d, &path, TOKEN).await;
            assert_eq!(
                (code, v["code"].as_str()),
                (403, Some("operator_required")),
                "{path}: {v}"
            );
            assert!(!v.to_string().contains(&marker), "{path}: no body leaked");
            assert!(!v.to_string().contains("note_hash"), "{path}: no metadata");
            let (code, v) = get(&d, &path, &op).await;
            assert_eq!(code, 200, "{path}: {v}");
        }
        let (_, v) = version(&d, &id, &nid, 1, &op).await;
        assert_eq!(v["body"].as_str(), Some(marker.as_str()), "{v}");
        // Cross-origin, the list is refused even with the operator token.
        let mut c = d.spa("GET", &format!("/api/inbox/{id}/notes/{nid}/versions"), &op);
        c.origin = Some("http://evil.example".into());
        c.sec_fetch_site = Some("cross-site");
        assert_eq!(d.send(c).await.0, 403);
    }

    // TS-72: legacy notes holding a secret are replaced and deleted, their
    // history is withheld (hashes, no body), and the raw log lacks the
    // secret; an operator-confirmed write records `sensitive_confirmed`.
    #[tokio::test]
    async fn ts72_withheld_and_confirmed_versions() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let op = d.operator_token().await;
        let id = item(&d);
        let secret = fake_token();
        d.store
            .force_write_body(
                &id,
                &format!(
                    "<!-- sebenza:note id=ll11 type=general title=\"Legacy\" -->\nkey {secret}\n\
<!-- sebenza:note id=ll22 type=general title=\"Legacy 2\" -->\nalso {secret}\n\
<!-- sebenza:note id=cc11 type=general title=\"Clean\" -->\nclean\n"
                ),
            )
            .unwrap();
        let (code, v) = replace(&d, &id, "ll11", "clean now").await;
        assert_eq!(code, 200, "cleanup is never blocked: {v}");
        let (code, v) = delete_note(&d, &id, "ll22").await;
        assert_eq!(code, 200, "{v}");
        for nid in ["ll11", "ll22"] {
            let (code, listed) = versions(&d, &id, nid, "").await;
            assert_eq!(code, 200, "{listed}");
            assert_eq!(listed[0]["withheld"], true, "{nid}: {listed}");
            let (code, v) = version(&d, &id, nid, 1, &op).await;
            assert_eq!(code, 200, "{v}");
            assert!(v["body"].is_null(), "{nid}: no body: {v}");
            assert!(v["note_hash"].is_string() && v["sha256"].is_string(), "{v}");
        }
        assert!(
            !events_text(&d, &id).contains(&secret),
            "raw log lacks the secret"
        );

        let ssn = fake_ssn();
        let hash = note_hash(&d, &id, "cc11").await;
        let (code, v) = put_as(
            &d,
            &id,
            "cc11",
            &op,
            None,
            json!({"body": format!("patient {ssn}"), "expectedHash": hash, "confirm_sensitive": true}),
        )
        .await;
        assert_eq!(code, 200, "{v}");
        let event = version_events(&d, &id)
            .into_iter()
            .rfind(|e| e["note_id"] == "cc11")
            .expect("the confirmed write's event");
        assert_eq!(event["sensitive_confirmed"], true, "{event}");
        assert_eq!(
            event["sensitive_categories"],
            json!(["likely_phi"]),
            "{event}"
        );
        assert!(!event.to_string().contains(&ssn), "{event}");
    }

    // TS-78 / TS-80 over HTTP: an operator-confirmed add is kept, byte for
    // byte, when it is replaced, and is never listed as a version itself;
    // an unconfirmed hit is listed withheld and its fetch says so, with no
    // body.
    #[tokio::test]
    async fn ts78_ts80_confirmed_adds_are_kept_and_withheld_versions_say_so() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let op = d.operator_token().await;
        let id = item(&d);
        let body = format!("patient {}\n  kept   as is", fake_ssn());
        let (code, v) = add_with(
            &d,
            &id,
            &op,
            json!({"type": "general", "title": "Intake", "body": body, "confirm_sensitive": true}),
        )
        .await;
        assert_eq!(code, 201, "the operator confirms: {v}");
        let nid = v["note"]["id"].as_str().unwrap().to_string();
        let (code, listed) = versions(&d, &id, &nid, "").await;
        assert_eq!(
            (code, listed.clone()),
            (200, json!([])),
            "a marker is not a version"
        );
        assert_eq!(replace(&d, &id, &nid, "clean").await.0, 200);
        let (code, v) = version(&d, &id, &nid, 1, &op).await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(
            v["body"].as_str(),
            Some(body.as_str()),
            "identical bytes: {v}"
        );
        assert_eq!(v["status"], "kept", "{v}");

        let secret = fake_token();
        let mut seeded = d.state.inbox.notes(&id).unwrap().0;
        seeded.push(common::domain::note_codec::InboxNote {
            id: "ll11".to_string(),
            note_type: "general".to_string(),
            title: "Legacy".to_string(),
            body: format!("key {secret}"),
        });
        let text = common::domain::note_codec::render_notes(&seeded);
        d.store.force_write_body(&id, &text).unwrap();
        assert_eq!(replace(&d, &id, "ll11", "clean now").await.0, 200);
        assert_eq!(replace(&d, &id, "ll11", "clean again").await.0, 200);
        let (code, listed) = versions(&d, &id, "ll11", "").await;
        assert_eq!(code, 200, "{listed}");
        let numbers: Vec<u64> = listed
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["version"].as_u64())
            .collect();
        assert_eq!(numbers, [1, 2], "contiguous: {listed}");
        assert_eq!(listed[0]["withheld"], true, "{listed}");
        assert_eq!(
            listed[0]["withheld_reason"], "sensitive_content",
            "{listed}"
        );
        assert_eq!(listed[1]["withheld"], false, "{listed}");
        let (code, v) = version(&d, &id, "ll11", 1, &op).await;
        assert_eq!(code, 200, "{v}");
        assert!(v["body"].is_null(), "no body: {v}");
        assert_eq!(v["status"], "withheld", "{v}");
        assert_eq!(v["withheld_reason"], "sensitive_content", "{v}");
        assert!(
            !events_text(&d, &id).contains(&secret),
            "raw log lacks the secret"
        );
    }

    // TS-73: deleting the last default note `n1` ends its generation and the
    // recreated `n1` versions separately; legacy notes called `deleted` and
    // `diagram` version normally and the neighbouring routes still work.
    #[tokio::test]
    async fn ts73_generations_keep_reused_ids_apart() {
        let _g = PIPELINE.lock().await;
        let d = Daemon::start().await;
        let op = d.operator_token().await;
        let id = item(&d);
        assert_eq!(replace(&d, &id, "n1", "first").await.0, 200);
        let (code, v) = delete_note(&d, &id, "n1").await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["notes"][0]["id"], "n1", "n1 is recreated");
        assert_eq!(replace(&d, &id, "n1", "second").await.0, 200);
        let (_, current) = versions(&d, &id, "n1", "").await;
        assert_eq!(current.as_array().unwrap().len(), 1, "{current}");
        assert_eq!(current[0]["generation"], 2, "{current}");
        let (_, first) = versions(&d, &id, "n1", "?generation=1").await;
        let kinds: Vec<&str> = first
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["replaced", "deleted"], "{first}");
        let (code, v) = get(
            &d,
            &format!("/api/inbox/{id}/notes/n1/versions/2?generation=1"),
            &op,
        )
        .await;
        assert_eq!((code, v["body"].as_str()), (200, Some("first")), "{v}");
        let (_, deleted) = deleted_notes(&d, &id).await;
        assert_eq!(deleted.as_array().unwrap().len(), 1, "{deleted}");

        let mut seeded = d.state.inbox.notes(&id).unwrap().0;
        for nid in ["deleted", "diagram"] {
            seeded.push(common::domain::note_codec::InboxNote {
                id: nid.to_string(),
                note_type: "general".to_string(),
                title: "Old".to_string(),
                body: format!("{nid} 0"),
            });
        }
        let body = common::domain::note_codec::render_notes(&seeded);
        d.store.force_write_body(&id, &body).unwrap();
        for nid in ["deleted", "diagram"] {
            let (code, v) = replace(&d, &id, nid, &format!("{nid} 1")).await;
            assert_eq!(code, 200, "{nid}: {v}");
            let (code, listed) = versions(&d, &id, nid, "").await;
            assert_eq!(
                (code, listed.as_array().map(Vec::len)),
                (200, Some(1)),
                "{listed}"
            );
        }
        let (code, deleted) = deleted_notes(&d, &id).await;
        assert_eq!(code, 200);
        assert_eq!(
            deleted.as_array().unwrap().len(),
            1,
            "a note called deleted is not one"
        );
        let (code, v) = dry_run(
            &d,
            &id,
            json!({"xml": MINIMAL, "replaces_note_id": "diagram"}),
        )
        .await;
        assert_eq!(code, 200, "{v}");
    }
}
