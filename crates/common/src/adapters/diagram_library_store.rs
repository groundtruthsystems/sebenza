//! The diagram library on disk: one JSON file per component under
//! `~/.ai/sebenza/diagram-library/` (track `uml_diagram_library_20261222`,
//! FR-15). [`JsonDirStore`] does the file handling.

pub use crate::adapters::json_dir_store::Unreadable;
use crate::adapters::json_dir_store::{DirKind, JsonDirStore, LockedDir};
use crate::domain::diagram_component::{Component, MAX_COMPONENT_BYTES, decode, encode};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// Most component files the library holds, unreadable ones included.
pub const MAX_COMPONENTS: usize = 2_000;

const KIND: DirKind = DirKind {
    folder: "library",
    record: "component",
    max_bytes: MAX_COMPONENT_BYTES,
};

/// Everything in the library folder, each part sorted by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryListing {
    pub components: Vec<Component>,
    pub unreadable: Vec<Unreadable>,
}

/// The library folder. Any number of processes may share one.
pub struct LibraryStore {
    files: JsonDirStore,
}

impl Default for LibraryStore {
    fn default() -> Self {
        Self::new()
    }
}

impl LibraryStore {
    /// The store at `~/.ai/sebenza/diagram-library/`.
    pub fn new() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
        Self::with_dir(PathBuf::from(home).join(".ai/sebenza/diagram-library"))
    }

    /// A store over an explicit directory. Used by tests.
    pub fn with_dir(dir: PathBuf) -> Self {
        Self {
            files: JsonDirStore::new(dir, KIND),
        }
    }

    /// The library folder.
    pub fn dir(&self) -> &Path {
        self.files.dir()
    }

    /// Every component and every unusable file. A missing folder is an
    /// empty library.
    pub fn list(&self) -> io::Result<LibraryListing> {
        let (mut components, unreadable) = self.files.list(decode)?;
        flag_duplicate_names(&mut components);
        Ok(LibraryListing {
            components,
            unreadable,
        })
    }

    /// Run `change` holding the library lock (see [`JsonDirStore::locked`]).
    pub fn locked<T, E: From<io::Error>>(
        &self,
        change: impl FnOnce(&LockedLibrary<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.files
            .locked(|files| change(&LockedLibrary { store: self, files }))
    }
}

/// The library while its lock is held: the only way to change it.
pub struct LockedLibrary<'a> {
    store: &'a LibraryStore,
    files: &'a LockedDir<'a>,
}

impl LockedLibrary<'_> {
    /// The library as it is now.
    pub fn list(&self) -> io::Result<LibraryListing> {
        self.store.list()
    }

    /// Write `component`'s file whole, replacing any earlier one.
    pub fn put(&self, component: &Component) -> io::Result<()> {
        self.files.put(&component.id, &encode(component)?)
    }

    /// Remove the file of component `id`.
    pub fn delete(&self, id: &str) -> io::Result<()> {
        self.files.delete(id)
    }
}

fn flag_duplicate_names(components: &mut [Component]) {
    let mut uses: HashMap<(String, String), usize> = HashMap::new();
    for c in components.iter() {
        *uses.entry(c.fields.unique_key()).or_default() += 1;
    }
    for c in components.iter_mut() {
        c.duplicate_name = uses[&c.fields.unique_key()] > 1;
    }
}
