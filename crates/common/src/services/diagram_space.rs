//! The shared diagram space: whole UML and BPMN diagrams that any inbox item
//! can import a copy of (track `shared_diagram_space_20261223`).
//!
//! A save passes the checks a note does, through the same shared functions:
//! the body cap, BPMN validation and the sensitive-text scan. They run before
//! the folder is locked; the revision and the size of the space are checked
//! under the lock, so two writers cannot both pass.

use crate::adapters::diagram_space_store::{DiagramListing, DiagramStore, MAX_DIAGRAMS};
use crate::adapters::json_dir_store::ReadError;
use crate::bpmn::{BpmnValidator, Rejection, ScanMode};
use crate::domain::diagram_component::FieldError;
use crate::domain::note_codec::is_diagram;
use crate::domain::shared_diagram::{DiagramFields, MAX_BODY_BYTES, SharedDiagram};
use crate::services::content_scan::{ScanFinding, note_scan_findings};
use crate::util::id::{is_ulid, random_ulid};
use std::io;

/// Scan hits, each with the field it is in.
pub type FieldFindings = Vec<(&'static str, ScanFinding)>;

/// Why a call was refused. No variant's message quotes a diagram.
#[derive(Debug, thiserror::Error)]
pub enum DiagramSpaceError {
    #[error("not a diagram id")]
    InvalidId,
    #[error("no such diagram")]
    NotFound,
    /// The diagram's file exists but cannot be used, so it can be neither
    /// shown nor changed here.
    #[error("the diagram's file cannot be used: it {0}")]
    Unreadable(String),
    #[error("the diagram is over the {MAX_BODY_BYTES}-byte limit")]
    TooLarge,
    #[error(transparent)]
    Invalid(#[from] FieldError),
    /// The body is not a BPMN diagram that can be kept.
    #[error("{0}")]
    Rejected(Rejection),
    /// Text that looks sensitive, by field; the operator may confirm it.
    #[error("the diagram looks like it contains sensitive content")]
    Sensitive(FieldFindings),
    /// The diagram, given here as it is now, changed since it was read.
    #[error("the diagram changed since you read it")]
    StaleRevision(Box<SharedDiagram>),
    #[error("the space holds its most diagrams, {MAX_DIAGRAMS}")]
    Full,
    #[error("the diagrams cannot be read or written: {0}")]
    Io(#[from] io::Error),
}

impl From<ReadError> for DiagramSpaceError {
    fn from(e: ReadError) -> Self {
        match e {
            ReadError::Missing => DiagramSpaceError::NotFound,
            ReadError::Unusable(reason) => DiagramSpaceError::Unreadable(reason),
            ReadError::Io(e) => DiagramSpaceError::Io(e),
        }
    }
}

/// A stored diagram, and the sensitive text the operator kept in it.
#[derive(Debug)]
pub struct Saved {
    pub diagram: SharedDiagram,
    pub confirmed: FieldFindings,
}

/// Reads and changes the shared diagrams.
#[derive(Default)]
pub struct DiagramSpaceService {
    store: DiagramStore,
}

impl DiagramSpaceService {
    /// A service over `store`.
    pub fn new(store: DiagramStore) -> Self {
        Self { store }
    }

    /// Every diagram without its body, and every file that cannot be used.
    pub fn list(&self) -> Result<DiagramListing, DiagramSpaceError> {
        let listing = self.store.list()?;
        for file in &listing.unreadable {
            // A misnamed file's name is text someone typed, so it stays out.
            let id = if is_ulid(&file.id) { &file.id } else { "" };
            tracing::warn!(id, reason = %file.reason, "unusable shared diagram file");
        }
        Ok(listing)
    }

    /// One diagram with its body.
    pub fn get(&self, id: &str) -> Result<SharedDiagram, DiagramSpaceError> {
        if !is_ulid(id) {
            return Err(DiagramSpaceError::InvalidId);
        }
        Ok(self.store.read(id)?)
    }

    /// The id of every diagram file, usable or not, reading none.
    pub fn ids(&self) -> Result<Vec<String>, DiagramSpaceError> {
        Ok(self.store.ids()?)
    }

    /// Save a new diagram. `confirmed` keeps text the scan would refuse.
    pub fn create(
        &self,
        fields: DiagramFields,
        confirmed: bool,
    ) -> Result<Saved, DiagramSpaceError> {
        self.create_with_id(&random_ulid(), fields, confirmed)
    }

    /// [`create`](Self::create) under an id chosen earlier, so a caller that
    /// was interrupted can tell whether it saved. An id in use is stale.
    pub fn create_with_id(
        &self,
        id: &str,
        fields: DiagramFields,
        confirmed: bool,
    ) -> Result<Saved, DiagramSpaceError> {
        let (fields, findings) = screened(fields, confirmed)?;
        self.store.locked(|space| {
            if self.store.count()? >= MAX_DIAGRAMS {
                return Err(DiagramSpaceError::Full);
            }
            match self.get(id) {
                Err(DiagramSpaceError::NotFound) => {}
                Ok(taken) => return Err(DiagramSpaceError::StaleRevision(Box::new(taken))),
                Err(e) => return Err(e),
            }
            let now = now();
            let diagram = SharedDiagram {
                id: id.to_string(),
                fields,
                created_at: now.clone(),
                updated_at: now,
            };
            space.put(&diagram)?;
            Ok(Saved {
                diagram,
                confirmed: findings,
            })
        })
    }

    /// Replace every field of diagram `id`, which must still be at
    /// `expected_revision`. Its type cannot change, since its body and its
    /// editor depend on it.
    pub fn update(
        &self,
        id: &str,
        expected_revision: &str,
        fields: DiagramFields,
        confirmed: bool,
    ) -> Result<Saved, DiagramSpaceError> {
        let diagram_type = fields.diagram_type.clone();
        let replaceable = || {
            let current = self.at_revision(id, expected_revision)?;
            match current.fields.diagram_type == diagram_type {
                true => Ok(current),
                false => Err(DiagramSpaceError::Invalid(FieldError {
                    field: "type",
                    message: "cannot change once the diagram is saved",
                })),
            }
        };
        // Asked first so a stale or retyped save says so, whatever its body.
        replaceable()?;
        let (fields, findings) = screened(fields, confirmed)?;
        self.store.locked(|space| {
            let diagram = SharedDiagram {
                fields,
                updated_at: now(),
                ..replaceable()?
            };
            space.put(&diagram)?;
            Ok(Saved {
                diagram,
                confirmed: findings,
            })
        })
    }

    /// The sensitive-looking text a save of `fields` has the operator confirm;
    /// none for fields a save refuses.
    pub fn sensitive_in(&self, fields: &DiagramFields) -> FieldFindings {
        screened(fields.clone(), true)
            .map(|(_, findings)| findings)
            .unwrap_or_default()
    }

    /// Delete diagram `id`, which must still be at `expected_revision`.
    /// Imported copies stay.
    pub fn delete(&self, id: &str, expected_revision: &str) -> Result<(), DiagramSpaceError> {
        self.at_revision(id, expected_revision)?;
        self.store.locked(|space| {
            self.at_revision(id, expected_revision)?;
            Ok(space.delete(id)?)
        })
    }

    fn at_revision(&self, id: &str, expected: &str) -> Result<SharedDiagram, DiagramSpaceError> {
        let current = self.get(id)?;
        match current.revision() == expected {
            true => Ok(current),
            false => Err(DiagramSpaceError::StaleRevision(Box::new(current))),
        }
    }
}

/// `fields` cleaned and checked, with the sensitive text `confirmed` kept.
/// Every field is scanned before refusing, so the operator sees all hits.
fn screened(
    fields: DiagramFields,
    confirmed: bool,
) -> Result<(DiagramFields, FieldFindings), DiagramSpaceError> {
    let mut fields = fields.cleaned();
    if fields.body.len() > MAX_BODY_BYTES {
        return Err(DiagramSpaceError::TooLarge);
    }
    fields.validate()?;
    let in_body = match is_diagram(&fields.diagram_type) {
        true => {
            let validated = BpmnValidator::shared()
                .and_then(|v| v.validate(&fields.body, ScanMode::Report))
                .map_err(DiagramSpaceError::Rejected)?;
            fields.body = validated.xml;
            validated.findings
        }
        false => note_scan_findings(&fields.body),
    };
    let mut findings: FieldFindings = in_body.into_iter().map(|f| ("body", f)).collect();
    let tags = fields.tags.join("\n");
    for (field, text) in [
        ("title", &fields.title),
        ("description", &fields.description),
        ("tags", &tags),
    ] {
        findings.extend(note_scan_findings(text).into_iter().map(|f| (field, f)));
    }
    match findings.is_empty() || confirmed {
        true => Ok((fields, findings)),
        false => Err(DiagramSpaceError::Sensitive(findings)),
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
