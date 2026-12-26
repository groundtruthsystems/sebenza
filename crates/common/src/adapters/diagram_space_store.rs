//! The shared diagrams on disk: one JSON file per diagram under
//! `~/.ai/sebenza/diagrams/`. [`JsonDirStore`] does the file handling.

use crate::adapters::json_dir_store::{DirKind, JsonDirStore, LockedDir, ReadError, Unreadable};
use crate::domain::shared_diagram::{MAX_FILE_BYTES, SharedDiagram, decode, encode};
use std::io;
use std::path::{Path, PathBuf};

/// Most diagram files the space holds, unusable ones included. It bounds
/// what a listing reads, since a listing opens every file.
pub const MAX_DIAGRAMS: usize = 500;

const KIND: DirKind = DirKind {
    folder: "diagrams",
    record: "diagram",
    max_bytes: MAX_FILE_BYTES,
};

/// A diagram without its body, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagramSummary {
    pub id: String,
    pub diagram_type: String,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<SharedDiagram> for DiagramSummary {
    fn from(d: SharedDiagram) -> Self {
        DiagramSummary {
            id: d.id,
            diagram_type: d.fields.diagram_type,
            title: d.fields.title,
            description: d.fields.description,
            tags: d.fields.tags,
            created_at: d.created_at,
            updated_at: d.updated_at,
        }
    }
}

/// Everything in the folder, each part sorted by id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagramListing {
    pub entries: Vec<DiagramSummary>,
    pub unreadable: Vec<Unreadable>,
}

/// The diagrams folder. Any number of processes may share one.
pub struct DiagramStore {
    files: JsonDirStore,
}

impl Default for DiagramStore {
    fn default() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
        Self::with_dir(PathBuf::from(home).join(".ai/sebenza/diagrams"))
    }
}

impl DiagramStore {
    /// A store over an explicit directory. Used by tests.
    pub fn with_dir(dir: PathBuf) -> Self {
        Self {
            files: JsonDirStore::new(dir, KIND),
        }
    }

    /// The diagrams folder.
    pub fn dir(&self) -> &Path {
        self.files.dir()
    }

    /// Every diagram and unusable file, keeping no body in memory.
    pub fn list(&self) -> io::Result<DiagramListing> {
        let summary = |id: &str, text: &str| decode(id, text).map(DiagramSummary::from);
        let (entries, unreadable) = self.files.list(summary)?;
        Ok(DiagramListing {
            entries,
            unreadable,
        })
    }

    /// The diagram `id`, reading only its file.
    pub fn read(&self, id: &str) -> Result<SharedDiagram, ReadError> {
        self.files.read(id, decode)
    }

    /// The id of every diagram file, usable or not, reading none.
    pub fn ids(&self) -> io::Result<Vec<String>> {
        self.files.names()
    }

    /// How many diagram files there are, usable or not, reading none.
    pub fn count(&self) -> io::Result<usize> {
        self.files.names().map(|names| names.len())
    }

    /// Run `change` holding the folder's lock (see [`JsonDirStore::locked`]).
    pub fn locked<T, E: From<io::Error>>(
        &self,
        change: impl FnOnce(&LockedDiagrams<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.files.locked(|files| change(&LockedDiagrams { files }))
    }
}

/// The folder while its lock is held: the only way to change it.
pub struct LockedDiagrams<'a> {
    files: &'a LockedDir<'a>,
}

impl LockedDiagrams<'_> {
    /// Write `diagram`'s file whole, replacing any earlier one.
    pub fn put(&self, diagram: &SharedDiagram) -> io::Result<()> {
        self.files.put(&diagram.id, &encode(diagram)?)
    }

    /// Remove the file of diagram `id`.
    pub fn delete(&self, id: &str) -> io::Result<()> {
        self.files.delete(id)
    }
}
