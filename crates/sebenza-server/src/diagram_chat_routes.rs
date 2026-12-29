//! The diagram helper's routes: `/api/diagram-chat` (track
//! `diagram_helper_20261225`).
//!
//! Every call needs an operator credential, reads included, since the
//! conversation can quote any diagram. A CLI login may read and send a plain
//! message; everything that gives consent or changes something else is for the
//! page. The service audits what was done, and these routes what was refused,
//! by id and code only.

use crate::inbox_routes::sensitive_refusal;
use crate::library_routes::Write;
use crate::server::{ApiError, AppState};
use crate::services::diagram_chat::store::{ChatStoreError, Grant, ItemKind};
use crate::services::diagram_chat::view::{ChatView, ProposalView};
use crate::services::diagram_chat::{
    ApplyError, ApplyRequest, ChatError, DiagramChatService, GrantRequest, Say,
};
use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode};
use common::bpmn::Positions;
use common::domain::solution::CredentialClass;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// The largest request: the positions of a whole diagram.
const MAX_REQUEST_BYTES: usize = 1024 * 1024;

/// The body cap of the routes that take one.
pub fn body_limit() -> DefaultBodyLimit {
    DefaultBodyLimit::max(MAX_REQUEST_BYTES)
}

/// `POST /api/diagram-chat/messages`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SayBody {
    text: String,
    selected_id: Option<String>,
    #[serde(default)]
    target_ids: Vec<String>,
    /// Page only.
    component_ids: Option<Vec<String>>,
    /// Page only.
    allow_changes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaidWire {
    message_id: String,
}

/// `POST /api/diagram-chat/grants`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GrantBody {
    kind: ItemKind,
    /// Left out for a message, whose `revision` is its SHA-256.
    id: Option<String>,
    revision: String,
    provider: String,
}

/// `POST /api/diagram-chat/proposals/{id}/apply`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyBody {
    body_hash: String,
    #[serde(default)]
    approved_change_ids: HashSet<String>,
    #[serde(default)]
    confirm_sensitive: bool,
    #[serde(default)]
    confirm_unrequested: bool,
    positions: Option<Positions>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedWire {
    diagram_id: String,
    revision: String,
}

/// `GET /api/diagram-chat` — the conversation.
pub async fn get_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ChatView>, ApiError> {
    let call = Write::authorise(&state, &headers, "diagram_chat.read", None)?;
    let view = blocking(&state, |chat| chat.view());
    Ok(Json(call.outcome(view.await?)?))
}

/// `POST /api/diagram-chat/messages` — send a message; the answer comes later.
pub async fn send_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<SayBody>, JsonRejection>,
) -> Result<(StatusCode, Json<SaidWire>), ApiError> {
    let call = Write::authorise(&state, &headers, "diagram_chat.message", None)?;
    let b = call.request(body.map_err(body_error))?;
    if b.component_ids.is_some() || b.allow_changes.is_some() {
        web_only(&call)?;
    }
    let say = Say {
        text: b.text,
        selected_id: b.selected_id,
        target_ids: b.target_ids,
        component_ids: b.component_ids.unwrap_or_default(),
        allow_changes: b.allow_changes,
    };
    let message_id = call.outcome(state.diagram_chat.say(say, call.class).await)?;
    Ok((StatusCode::ACCEPTED, Json(SaidWire { message_id })))
}

/// `DELETE /api/diagram-chat` — forget the conversation (page only).
pub async fn clear_chat(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let call = Write::authorise(&state, &headers, "diagram_chat.clear", None)?;
    web_only(&call)?;
    let class = call.class;
    let cleared = blocking(&state, move |chat| chat.clear(class));
    call.outcome(cleared.await?)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/diagram-chat/grants` — let one flagged item be sent (page only).
pub async fn allow_item(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<GrantBody>, JsonRejection>,
) -> Result<(StatusCode, Json<Grant>), ApiError> {
    let call = Write::authorise(&state, &headers, "diagram_chat.grant", None)?;
    web_only(&call)?;
    let b = call.request(body.map_err(body_error))?;
    let request = GrantRequest {
        kind: b.kind,
        id: b.id,
        revision: b.revision,
        provider: b.provider,
    };
    let class = call.class;
    let grant = blocking(&state, move |chat| chat.grant(request, class));
    Ok((StatusCode::CREATED, Json(call.outcome(grant.await?)?)))
}

/// `DELETE /api/diagram-chat/grants/{id}` — take a grant back (page only).
pub async fn revoke_grant(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let call = Write::authorise(&state, &headers, "diagram_chat.revoke", Some(&id))?;
    web_only(&call)?;
    let class = call.class;
    let revoked = blocking(&state, move |chat| chat.revoke(&id, class));
    call.outcome(revoked.await?)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/diagram-chat/proposals/{id}/apply` — save it (page only).
pub async fn apply_proposal(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Result<Json<ApplyBody>, JsonRejection>,
) -> Result<Json<AppliedWire>, ApiError> {
    let call = Write::authorise(&state, &headers, "diagram_chat.apply", Some(&id))?;
    web_only(&call)?;
    let b = call.request(body.map_err(body_error))?;
    let request = ApplyRequest {
        body_hash: b.body_hash,
        approved: b.approved_change_ids,
        confirm_sensitive: b.confirm_sensitive,
        confirm_unrequested: b.confirm_unrequested,
        positions: b.positions,
    };
    let class = call.class;
    let applied = blocking(&state, move |chat| chat.apply(&id, &request, class));
    let applied = call.outcome(applied.await?)?;
    Ok(Json(AppliedWire {
        diagram_id: applied.diagram_id,
        revision: applied.revision,
    }))
}

/// `POST /api/diagram-chat/proposals/{id}/ignore` — decide against it (page
/// only).
pub async fn ignore_proposal(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<ProposalView>, ApiError> {
    let call = Write::authorise(&state, &headers, "diagram_chat.ignore", Some(&id))?;
    web_only(&call)?;
    let class = call.class;
    let ignored = blocking(&state, move |chat| chat.ignore(&id, class));
    Ok(Json(call.outcome(ignored.await?)?))
}

/// Refuse a CLI login: consent is given where the diagrams can be seen.
fn web_only(call: &Write<'_>) -> Result<(), ApiError> {
    match call.class {
        CredentialClass::OperatorSession => Ok(()),
        _ => Err(call.refused(ApiError::coded(
            403,
            "web_only",
            "Only the Diagrams page can do this: open it to see what you would allow.".into(),
        ))),
    }
}

/// Run a chat call off the async runtime. The outer error is a panic.
async fn blocking<T: Send + 'static, E: Send + 'static>(
    state: &AppState,
    call: impl FnOnce(&DiagramChatService) -> Result<T, E> + Send + 'static,
) -> Result<Result<T, E>, ApiError> {
    let chat = state.diagram_chat.clone();
    tokio::task::spawn_blocking(move || call(&chat))
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))
}

/// A body that cannot be used. The parser's own message can quote it.
fn body_error(rejection: JsonRejection) -> ApiError {
    match rejection.status() {
        StatusCode::PAYLOAD_TOO_LARGE => ApiError::coded(
            413,
            "too_large",
            format!("the request is over the {MAX_REQUEST_BYTES}-byte limit"),
        ),
        _ => ApiError::coded(
            400,
            "bad_request",
            "the request body is not in the expected form".into(),
        ),
    }
}

fn status_of(code: &str) -> u16 {
    match code {
        "invalid" => 422,
        "too_large" => 413,
        "not_found" => 404,
        "storage_failed" | "unavailable" => 500,
        _ => 409,
    }
}

impl From<ChatStoreError> for ApiError {
    fn from(e: ChatStoreError) -> Self {
        ChatError::Store(e).into()
    }
}

impl From<ChatError> for ApiError {
    fn from(e: ChatError) -> Self {
        let code = e.code();
        if let ChatError::Store(cause) = &e {
            tracing::error!("diagram chat: {cause}");
        }
        let error = ApiError::coded(status_of(code), code, e.to_string());
        match e {
            ChatError::NeedsGrant(items) => error.with_detail("items", serde_json::json!(items)),
            _ => error,
        }
    }
}

impl From<ApplyError> for ApiError {
    fn from(e: ApplyError) -> Self {
        let code = e.code();
        let error = ApiError::coded(status_of(code), code, e.to_string());
        match e {
            ApplyError::Sensitive(findings) => sensitive_refusal("diagram", &findings),
            ApplyError::ApprovalRequired(ids) => error.with_detail("changeIds", ids),
            ApplyError::Store(cause) => {
                tracing::error!("diagram chat: {cause}");
                error
            }
            _ => error,
        }
    }
}
