//! The library of reusable diagram components, shared by every solution
//! (track `uml_diagram_library_20261222`, FR-15 to FR-17).
//!
//! A save is cleaned, checked against the limits and scanned before the
//! library is locked; the revision, the name and the size of the library are
//! checked under the lock, so two writers cannot both pass.

use crate::adapters::diagram_library_store::{
    LibraryListing, LibraryStore, LockedLibrary, MAX_COMPONENTS,
};
use crate::domain::diagram_component::{Component, ComponentFields, FieldError};
use crate::services::content_scan::ScanFinding;
use crate::util::id::{is_ulid, random_ulid};
use std::io;

/// Why a library call was refused. No variant's message quotes a component.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("not a component id")]
    InvalidId,
    #[error("no such component")]
    NotFound,
    /// The component's file exists but cannot be used, so it can be neither
    /// shown nor changed here.
    #[error("the component's file cannot be used: it {0}")]
    Unreadable(String),
    #[error(transparent)]
    Invalid(#[from] FieldError),
    /// Text that looks sensitive, by field; the operator may confirm it.
    #[error("the component looks like it contains sensitive content")]
    Sensitive(Vec<(&'static str, ScanFinding)>),
    /// Another component of the type, given here, has the name.
    #[error("a component of this type already has this name")]
    NameTaken(Box<Component>),
    /// The component, given here as it is now, changed since it was read.
    #[error("the component changed since you read it")]
    StaleRevision(Box<Component>),
    #[error("the library holds its most components, {MAX_COMPONENTS}")]
    Full,
    #[error("the library cannot be read or written: {0}")]
    Io(#[from] io::Error),
}

/// Reads and changes the component library.
#[derive(Default)]
pub struct DiagramLibraryService {
    store: LibraryStore,
}

impl DiagramLibraryService {
    /// A service over `store`.
    pub fn new(store: LibraryStore) -> Self {
        Self { store }
    }

    /// Every component, and every file that cannot be used.
    pub fn list(&self) -> Result<LibraryListing, LibraryError> {
        let listing = self.store.list()?;
        for file in &listing.unreadable {
            // A misnamed file's name is text someone typed, so it stays out.
            let id = if is_ulid(&file.id) { &file.id } else { "" };
            tracing::warn!(id, reason = %file.reason, "unreadable diagram library file");
        }
        Ok(listing)
    }

    /// One component.
    pub fn get(&self, id: &str) -> Result<Component, LibraryError> {
        find(&self.list()?, checked_id(id)?)
    }

    /// Run `then` on the library while no one can change it.
    pub fn held<T>(&self, then: impl FnOnce(&LibraryListing) -> T) -> Result<T, LibraryError> {
        self.store.locked(|library| Ok(then(&library.list()?)))
    }

    /// Save a new component. `confirmed` keeps text the scan would refuse.
    pub fn create(
        &self,
        fields: ComponentFields,
        confirmed: bool,
    ) -> Result<Component, LibraryError> {
        let fields = screened(fields, confirmed)?;
        self.store.locked(|library| {
            let listing = library.list()?;
            if listing.components.len() + listing.unreadable.len() >= MAX_COMPONENTS {
                return Err(LibraryError::Full);
            }
            let now = now();
            save(
                library,
                &listing,
                Component {
                    id: random_ulid(),
                    fields,
                    created_at: now.clone(),
                    updated_at: now,
                    duplicate_name: false,
                },
            )
        })
    }

    /// Replace every field of component `id`, which must still be at
    /// `expected_revision`. Its UML type cannot change.
    pub fn update(
        &self,
        id: &str,
        expected_revision: &str,
        fields: ComponentFields,
        confirmed: bool,
    ) -> Result<Component, LibraryError> {
        checked_id(id)?;
        let fields = screened(fields, confirmed)?;
        self.store.locked(|library| {
            let listing = library.list()?;
            let current = at_revision(&listing, id, expected_revision)?;
            if fields.uml_type != current.fields.uml_type {
                return Err(LibraryError::Invalid(FieldError {
                    field: "umlType",
                    message: "cannot change once the component is saved",
                }));
            }
            save(
                library,
                &listing,
                Component {
                    fields,
                    updated_at: now(),
                    duplicate_name: false,
                    ..current
                },
            )
        })
    }

    /// Delete component `id`, which must still be at `expected_revision`.
    /// Copies already placed in diagrams stay.
    pub fn delete(&self, id: &str, expected_revision: &str) -> Result<(), LibraryError> {
        checked_id(id)?;
        self.store.locked(|library| {
            at_revision(&library.list()?, id, expected_revision)?;
            Ok(library.delete(id)?)
        })
    }
}

/// `component` written, unless another of its type has its name.
fn save(
    library: &LockedLibrary<'_>,
    listing: &LibraryListing,
    component: Component,
) -> Result<Component, LibraryError> {
    let key = component.fields.unique_key();
    let taken = listing
        .components
        .iter()
        .find(|c| c.id != component.id && c.fields.unique_key() == key);
    if let Some(existing) = taken {
        return Err(LibraryError::NameTaken(Box::new(existing.clone())));
    }
    library.put(&component)?;
    Ok(component)
}

fn checked_id(id: &str) -> Result<&str, LibraryError> {
    match is_ulid(id) {
        true => Ok(id),
        false => Err(LibraryError::InvalidId),
    }
}

fn find(listing: &LibraryListing, id: &str) -> Result<Component, LibraryError> {
    if let Some(found) = listing.components.iter().find(|c| c.id == id) {
        return Ok(found.clone());
    }
    match listing.unreadable.iter().find(|u| u.id == id) {
        Some(file) => Err(LibraryError::Unreadable(file.reason.clone())),
        None => Err(LibraryError::NotFound),
    }
}

fn at_revision(
    listing: &LibraryListing,
    id: &str,
    expected: &str,
) -> Result<Component, LibraryError> {
    let current = find(listing, id)?;
    match current.revision() == expected {
        true => Ok(current),
        false => Err(LibraryError::StaleRevision(Box::new(current))),
    }
}

/// `fields` cleaned and within the limits, and either free of sensitive
/// text or confirmed.
fn screened(fields: ComponentFields, confirmed: bool) -> Result<ComponentFields, LibraryError> {
    let fields = fields.cleaned()?;
    fields.validate()?;
    let findings = fields.scan();
    match findings.is_empty() || confirmed {
        true => Ok(fields),
        false => Err(LibraryError::Sensitive(findings)),
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
