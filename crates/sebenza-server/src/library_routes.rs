//! The component library routes (track `uml_diagram_library_20261222`,
//! FR-17): `/api/diagram-library` and `/api/diagram-library/{id}`.
//!
//! Reads need no token, like the inbox reads, but refuse a foreign `Host` or
//! `Origin`. Writes are operator-only, and the credential is checked before
//! the body or the library is looked at, so a refused caller learns nothing.
//! Every write, and every write refused after the `Host` and `Origin` check,
//! is audited by id, revision and credential class; names, values and
//! malformed ids are never recorded.

use crate::inbox_routes::{check_read, sensitive_refusal};
use crate::operator_routes::require_operator;
use crate::server::{ApiError, AppState};
use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use common::adapters::diagram_library_store::{LibraryListing, Unreadable};
use common::domain::diagram_component::{Component, ComponentFields, MAX_COMPONENT_BYTES};
use common::domain::solution::CredentialClass;
use common::services::diagram_library::{DiagramLibraryService, LibraryError};
use common::util::id::is_ulid;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The body cap of the two routes that take one.
pub fn body_limit() -> DefaultBodyLimit {
    DefaultBodyLimit::max(MAX_COMPONENT_BYTES)
}

/// A component as the API sends it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentWire {
    id: String,
    uml_type: String,
    name: String,
    stereotype: String,
    description: String,
    tags: Vec<String>,
    properties: BTreeMap<String, String>,
    created_at: String,
    updated_at: String,
    revision: String,
    values_revision: String,
    /// Sent only when true: another component of the type has this name.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    duplicate_name: bool,
}

impl From<Component> for ComponentWire {
    fn from(c: Component) -> Self {
        ComponentWire {
            revision: c.revision(),
            values_revision: c.values_revision(),
            id: c.id,
            uml_type: c.fields.uml_type,
            name: c.fields.name,
            stereotype: c.fields.stereotype,
            description: c.fields.description,
            tags: c.fields.tags,
            properties: c.fields.properties,
            created_at: c.created_at,
            updated_at: c.updated_at,
            duplicate_name: c.duplicate_name,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UnreadableWire {
    id: String,
    reason: String,
}

/// `GET /api/diagram-library`.
#[derive(Debug, Serialize)]
pub struct LibraryWire {
    entries: Vec<ComponentWire>,
    unreadable: Vec<UnreadableWire>,
}

impl From<LibraryListing> for LibraryWire {
    fn from(listing: LibraryListing) -> Self {
        let unreadable = |Unreadable { id, reason }| UnreadableWire { id, reason };
        LibraryWire {
            entries: listing.components.into_iter().map(Into::into).collect(),
            unreadable: listing.unreadable.into_iter().map(unreadable).collect(),
        }
    }
}

/// `POST /api/diagram-library`: exactly these fields.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateBody {
    uml_type: String,
    name: String,
    #[serde(default)]
    stereotype: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    properties: BTreeMap<String, String>,
    #[serde(default)]
    confirm_sensitive: bool,
}

/// `PUT /api/diagram-library/{id}`: the whole component, and the revision
/// it was read at.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateBody {
    expected_revision: String,
    uml_type: String,
    name: String,
    #[serde(default)]
    stereotype: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    properties: BTreeMap<String, String>,
    #[serde(default)]
    confirm_sensitive: bool,
}

/// `DELETE /api/diagram-library/{id}`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteParams {
    expected_revision: String,
}

/// `GET /api/diagram-library` — every component and unusable file.
pub async fn list_components(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<LibraryWire>, ApiError> {
    check_read(&headers)?;
    let listing = blocking(&state, |library| library.list()).await??;
    Ok(Json(listing.into()))
}

/// `GET /api/diagram-library/{id}` — one component.
pub async fn get_component(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<ComponentWire>, ApiError> {
    check_read(&headers)?;
    let found = blocking(&state, move |library| library.get(&id)).await??;
    Ok(Json(found.into()))
}

/// `POST /api/diagram-library` — save a new component (operator).
pub async fn create_component(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<CreateBody>, JsonRejection>,
) -> Result<(StatusCode, Json<ComponentWire>), ApiError> {
    let write = Write::authorise(&state, &headers, "diagram_library.create", None)?;
    let b = write.request(body.map_err(body_error))?;
    let fields = ComponentFields {
        uml_type: b.uml_type,
        name: b.name,
        stereotype: b.stereotype,
        description: b.description,
        tags: b.tags,
        properties: b.properties,
    };
    let saved = blocking(&state, move |library| {
        library.create(fields, b.confirm_sensitive)
    });
    let saved = write.outcome(saved.await?)?;
    write.audit(Some(&saved.id), Some(&saved.revision()), None);
    Ok((StatusCode::CREATED, Json(saved.into())))
}

/// `PUT /api/diagram-library/{id}` — replace a component (operator).
pub async fn update_component(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Result<Json<UpdateBody>, JsonRejection>,
) -> Result<Json<ComponentWire>, ApiError> {
    let write = Write::authorise(&state, &headers, "diagram_library.update", Some(&id))?;
    let b = write.request(body.map_err(body_error))?;
    let fields = ComponentFields {
        uml_type: b.uml_type,
        name: b.name,
        stereotype: b.stereotype,
        description: b.description,
        tags: b.tags,
        properties: b.properties,
    };
    let saved = blocking(&state, move |library| {
        library.update(&id, &b.expected_revision, fields, b.confirm_sensitive)
    });
    let saved = write.outcome(saved.await?)?;
    write.audit(Some(&saved.id), Some(&saved.revision()), None);
    Ok(Json(saved.into()))
}

/// `DELETE /api/diagram-library/{id}?expectedRevision=` (operator).
pub async fn delete_component(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    params: Result<Query<DeleteParams>, QueryRejection>,
) -> Result<StatusCode, ApiError> {
    let write = Write::authorise(&state, &headers, "diagram_library.delete", Some(&id))?;
    let Query(params) = params.map_err(|_| write.refused(missing_revision()))?;
    let revision = params.expected_revision.clone();
    let deleted = blocking(&state, move |library| {
        library.delete(&id, &params.expected_revision)
    });
    write.outcome(deleted.await?)?;
    // It matched the component's own revision, so it is safe to record.
    write.audit(write.id.as_deref(), Some(&revision), None);
    Ok(StatusCode::NO_CONTENT)
}

/// One authorised operator write, which audits how it ended.
pub(crate) struct Write<'a> {
    state: &'a AppState,
    action: &'static str,
    /// The record id of the path, when it is one.
    pub(crate) id: Option<String>,
    pub(crate) class: CredentialClass,
}

impl<'a> Write<'a> {
    pub(crate) fn authorise(
        state: &'a AppState,
        headers: &HeaderMap,
        action: &'static str,
        id: Option<&str>,
    ) -> Result<Self, ApiError> {
        let id = id.filter(|id| is_ulid(id));
        let class = require_operator(state, headers, action, id)?;
        Ok(Write {
            state,
            action,
            id: id.map(str::to_string),
            class,
        })
    }

    pub(crate) fn audit(
        &self,
        id: Option<&str>,
        revision: Option<&str>,
        refusal: Option<&'static str>,
    ) {
        self.state
            .inbox
            .audit_operator(self.action, id, Some(self.class), revision, refusal);
    }

    /// `error`, audited as this write's refusal.
    pub(crate) fn refused(&self, error: ApiError) -> ApiError {
        let code = error.code.unwrap_or("failed");
        self.audit(self.id.as_deref(), None, Some(code));
        error
    }

    /// The request body, or its audited refusal.
    pub(crate) fn request<T>(&self, body: Result<Json<T>, ApiError>) -> Result<T, ApiError> {
        body.map(|Json(b)| b).map_err(|e| self.refused(e))
    }

    /// The service's answer, or its audited refusal.
    pub(crate) fn outcome<T, E: Into<ApiError>>(
        &self,
        result: Result<T, E>,
    ) -> Result<T, ApiError> {
        result.map_err(|e| self.refused(e.into()))
    }
}

/// Run a library call off the async runtime. The outer error is a panic.
async fn blocking<T: Send + 'static>(
    state: &AppState,
    call: impl FnOnce(&DiagramLibraryService) -> Result<T, LibraryError> + Send + 'static,
) -> Result<Result<T, LibraryError>, ApiError> {
    let library = state.library.clone();
    tokio::task::spawn_blocking(move || call(&library))
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))
}

pub(crate) fn missing_revision() -> ApiError {
    ApiError::coded(400, "bad_request", "expectedRevision is required".into())
}

fn body_error(rejection: JsonRejection) -> ApiError {
    match rejection {
        r if r.status() == StatusCode::PAYLOAD_TOO_LARGE => ApiError::coded(
            413,
            "too_large",
            format!("the request is over the {MAX_COMPONENT_BYTES}-byte limit for a component"),
        ),
        JsonRejection::JsonDataError(e) => ApiError::coded(422, "invalid_component", e.body_text()),
        other => ApiError::coded(400, "bad_request", other.body_text()),
    }
}

impl From<LibraryError> for ApiError {
    fn from(e: LibraryError) -> Self {
        let message = e.to_string();
        match e {
            LibraryError::InvalidId => ApiError::coded(400, "bad_request", message),
            LibraryError::NotFound | LibraryError::Unreadable(_) => {
                ApiError::coded(404, "component_not_found", message)
            }
            LibraryError::Invalid(e) => {
                ApiError::coded(422, "invalid_component", message).with_detail("field", e.field)
            }
            LibraryError::Sensitive(findings) => sensitive_refusal("component", &findings),
            LibraryError::NameTaken(c) => {
                with_component(ApiError::coded(409, "name_taken", message), "existing", *c)
            }
            LibraryError::StaleRevision(c) => with_component(
                ApiError::coded(409, "stale_revision", message),
                "current",
                *c,
            ),
            LibraryError::Full => ApiError::coded(409, "library_full", message),
            LibraryError::Io(_) => {
                tracing::error!("diagram library: {message}");
                ApiError::coded(500, "library_unavailable", message)
            }
        }
    }
}

fn with_component(error: ApiError, key: &str, component: Component) -> ApiError {
    error.with_detail(key, serde_json::json!(ComponentWire::from(component)))
}
