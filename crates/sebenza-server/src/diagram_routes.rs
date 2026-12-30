//! The shared diagram routes (track `shared_diagram_space_20261223`, FR-03):
//! `/api/diagrams`, `/api/diagrams/{id}` and `/api/diagrams/validate`.
//!
//! Reads need no token but refuse a foreign `Host` or `Origin`. Writes are
//! operator-only and audited, through the component library's [`Write`]
//! guard, by id, revision and credential class: never by content. The BPMN
//! check stores nothing, so it asks only for the control token, as the
//! notes' dry run does.

use crate::inbox_routes::{
    NOTE_BODY_LIMIT, NoteJson, check, check_read, rejection_error, sensitive_refusal,
    validate_blocking,
};
use crate::library_routes::{Write, missing_revision};
use crate::server::{ApiError, AppState};
use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use common::adapters::diagram_space_store::{DiagramListing, DiagramSummary};
use common::adapters::json_dir_store::Unreadable;
use common::bpmn::ScanMode;
use common::domain::shared_diagram::{DiagramFields, SharedDiagram};
use common::services::diagram_space::{DiagramSpaceError, DiagramSpaceService, Saved};
use serde::{Deserialize, Serialize};

/// A diagram as the list sends it: no body, and no revision, which would
/// mean hashing every body.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryWire {
    id: String,
    #[serde(rename = "type")]
    diagram_type: String,
    title: String,
    description: String,
    tags: Vec<String>,
    created_at: String,
    updated_at: String,
}

impl From<DiagramSummary> for SummaryWire {
    fn from(d: DiagramSummary) -> Self {
        SummaryWire {
            id: d.id,
            diagram_type: d.diagram_type,
            title: d.title,
            description: d.description,
            tags: d.tags,
            created_at: d.created_at,
            updated_at: d.updated_at,
        }
    }
}

/// A whole diagram.
#[derive(Debug, Serialize)]
pub struct DiagramWire {
    #[serde(flatten)]
    summary: SummaryWire,
    body: String,
    revision: String,
}

impl From<SharedDiagram> for DiagramWire {
    fn from(d: SharedDiagram) -> Self {
        DiagramWire {
            revision: d.revision(),
            body: d.fields.body.clone(),
            summary: DiagramSummary::from(d).into(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UnreadableWire {
    id: String,
    reason: String,
}

impl From<Unreadable> for UnreadableWire {
    fn from(Unreadable { id, reason }: Unreadable) -> Self {
        UnreadableWire { id, reason }
    }
}

/// `GET /api/diagrams`.
#[derive(Debug, Serialize)]
pub struct ListWire {
    entries: Vec<SummaryWire>,
    unreadable: Vec<UnreadableWire>,
}

impl From<DiagramListing> for ListWire {
    fn from(listing: DiagramListing) -> Self {
        ListWire {
            entries: listing.entries.into_iter().map(Into::into).collect(),
            unreadable: listing.unreadable.into_iter().map(Into::into).collect(),
        }
    }
}

/// `POST /api/diagrams`: exactly these fields.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateBody {
    #[serde(rename = "type")]
    diagram_type: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    body: String,
    #[serde(default)]
    confirm_sensitive: bool,
}

impl CreateBody {
    /// The diagram, and whether sensitive text in it is confirmed.
    pub(crate) fn into_fields(self) -> (DiagramFields, bool) {
        let fields = DiagramFields {
            diagram_type: self.diagram_type,
            title: self.title,
            description: self.description,
            tags: self.tags,
            body: self.body,
        };
        (fields, self.confirm_sensitive)
    }
}

/// `PUT /api/diagrams/{id}`: the whole diagram, and the revision it was
/// read at.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateBody {
    expected_revision: String,
    #[serde(rename = "type")]
    diagram_type: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    body: String,
    #[serde(default)]
    confirm_sensitive: bool,
}

impl UpdateBody {
    /// The revision it was read at, the diagram, and whether sensitive text
    /// in it is confirmed.
    pub(crate) fn into_fields(self) -> (String, DiagramFields, bool) {
        let fields = DiagramFields {
            diagram_type: self.diagram_type,
            title: self.title,
            description: self.description,
            tags: self.tags,
            body: self.body,
        };
        (self.expected_revision, fields, self.confirm_sensitive)
    }
}

/// `DELETE /api/diagrams/{id}`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteParams {
    pub(crate) expected_revision: String,
}

/// `POST /api/diagrams/validate`: exactly this field.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateBody {
    xml: String,
}

/// `GET /api/diagrams` — every diagram without its body, and every file
/// that cannot be used.
pub async fn list_diagrams(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ListWire>, ApiError> {
    check_read(&headers)?;
    let listing = blocking(&state, |space| space.list()).await??;
    Ok(Json(listing.into()))
}

/// `GET /api/diagrams/{id}` — one diagram with its body.
pub async fn get_diagram(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<DiagramWire>, ApiError> {
    check_read(&headers)?;
    let found = blocking(&state, move |space| space.get(&id)).await??;
    Ok(Json(found.into()))
}

/// `POST /api/diagrams` — save a new diagram (operator).
pub async fn create_diagram(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<CreateBody>, JsonRejection>,
) -> Result<(StatusCode, Json<DiagramWire>), ApiError> {
    let write = Write::authorise(&state, &headers, "shared_diagram.create", None)?;
    let (fields, confirmed) = write.request(body.map_err(body_error))?.into_fields();
    let saved = blocking(&state, move |space| space.create(fields, confirmed));
    let diagram = stored(&write, saved.await?)?;
    Ok((StatusCode::CREATED, Json(diagram)))
}

/// `PUT /api/diagrams/{id}` — replace a diagram (operator).
pub async fn update_diagram(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Result<Json<UpdateBody>, JsonRejection>,
) -> Result<Json<DiagramWire>, ApiError> {
    let write = Write::authorise(&state, &headers, "shared_diagram.update", Some(&id))?;
    let (revision, fields, confirmed) = write.request(body.map_err(body_error))?.into_fields();
    let saved = blocking(&state, move |space| {
        space.update(&id, &revision, fields, confirmed)
    });
    Ok(Json(stored(&write, saved.await?)?))
}

/// `DELETE /api/diagrams/{id}?expectedRevision=` (operator). Imported copies
/// stay.
pub async fn delete_diagram(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    params: Result<Query<DeleteParams>, QueryRejection>,
) -> Result<StatusCode, ApiError> {
    let write = Write::authorise(&state, &headers, "shared_diagram.delete", Some(&id))?;
    let Query(params) = params.map_err(|_| write.refused(missing_revision()))?;
    let revision = params.expected_revision.clone();
    let deleted = blocking(&state, move |space| {
        space.delete(&id, &params.expected_revision)
    });
    write.outcome(deleted.await?)?;
    // It matched the diagram's own revision, so it is safe to record.
    write.audit(write.id.as_deref(), Some(&revision), None);
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/diagrams/validate` — the notes' BPMN dry run without an item,
/// so without an item's size budget. It stores nothing.
pub async fn validate_diagram(
    headers: HeaderMap,
    NoteJson(body): NoteJson<ValidateBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "POST")?;
    validate_blocking(body.xml, ScanMode::Refuse).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The saved diagram, audited, with any sensitive text the operator kept
/// logged by field and category only; or its audited refusal.
fn stored(
    write: &Write<'_>,
    result: Result<Saved, DiagramSpaceError>,
) -> Result<DiagramWire, ApiError> {
    let Saved { diagram, confirmed } = write.outcome(result)?;
    for (field, finding) in &confirmed {
        tracing::warn!(
            diagram = %diagram.id,
            category = finding.category.as_str(),
            field = *field,
            "operator confirmed sensitive shared diagram content"
        );
    }
    write.audit(Some(&diagram.id), Some(&diagram.revision()), None);
    Ok(diagram.into())
}

/// Run a call off the async runtime. The outer error is a panic.
async fn blocking<T: Send + 'static>(
    state: &AppState,
    call: impl FnOnce(&DiagramSpaceService) -> Result<T, DiagramSpaceError> + Send + 'static,
) -> Result<Result<T, DiagramSpaceError>, ApiError> {
    let space = state.diagrams.clone();
    tokio::task::spawn_blocking(move || call(&space))
        .await
        .map_err(|_| ApiError::new(500, "task panicked".to_string()))
}

pub(crate) fn body_error(rejection: JsonRejection) -> ApiError {
    match rejection {
        r if r.status() == StatusCode::PAYLOAD_TOO_LARGE => ApiError::coded(
            413,
            "too_large",
            format!("the request is over the {NOTE_BODY_LIMIT}-byte limit for a diagram"),
        ),
        JsonRejection::JsonDataError(e) => ApiError::coded(422, "invalid_diagram", e.body_text()),
        other => ApiError::coded(400, "bad_request", other.body_text()),
    }
}

impl From<DiagramSpaceError> for ApiError {
    fn from(e: DiagramSpaceError) -> Self {
        let message = e.to_string();
        match e {
            DiagramSpaceError::InvalidId => ApiError::coded(400, "bad_request", message),
            DiagramSpaceError::NotFound | DiagramSpaceError::Unreadable(_) => {
                ApiError::coded(404, "diagram_not_found", message)
            }
            DiagramSpaceError::TooLarge => ApiError::coded(413, "too_large", message),
            DiagramSpaceError::Invalid(e) => {
                ApiError::coded(422, "invalid_diagram", message).with_detail("field", e.field)
            }
            DiagramSpaceError::Rejected(rejection) => rejection_error(rejection),
            DiagramSpaceError::Sensitive(findings) => sensitive_refusal("diagram", &findings),
            DiagramSpaceError::StaleRevision(current) => {
                ApiError::coded(409, "stale_revision", message)
                    .with_detail("current", serde_json::json!(DiagramWire::from(*current)))
            }
            DiagramSpaceError::Full => ApiError::coded(409, "space_full", message),
            DiagramSpaceError::Io(_) => {
                tracing::error!("shared diagrams: {message}");
                ApiError::coded(500, "diagrams_unavailable", message)
            }
        }
    }
}
