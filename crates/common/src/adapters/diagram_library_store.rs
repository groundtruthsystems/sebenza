//! The diagram library on disk: one JSON file per component under
//! `~/.ai/sebenza/diagram-library/`, with no index file (track
//! `uml_diagram_library_20261222`, FR-15).
//!
//! - **Writes** run in [`LibraryStore::locked`]: an exclusive lock on
//!   `.lock`, shared with other processes, then a temporary file, a sync and
//!   a rename. Reads take no lock: a rename is atomic, so they see an old or
//!   a new file, never half of one.
//! - **A file that cannot be used** is listed with a reason and otherwise
//!   left alone.
//! - **Symlinks** are refused for the folder, the lock and every entry, so
//!   nothing outside the folder is read or written.

use crate::domain::diagram_component::{Component, MAX_COMPONENT_BYTES, decode, encode};
use crate::util::id::{is_ulid, random_ulid};
use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Most component files the library holds, unreadable ones included.
pub const MAX_COMPONENTS: usize = 2_000;

const LOCK_FILE: &str = ".lock";
const TEMP_SUFFIX: &str = ".tmp";

/// A file in the library folder that cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The file name without `.json`: the component id, unless the file was
    /// misnamed by hand.
    pub id: String,
    /// Why, without quoting the file.
    pub reason: String,
}

/// Everything in the library folder, each part sorted by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryListing {
    pub components: Vec<Component>,
    pub unreadable: Vec<Unreadable>,
}

/// The library folder. Any number of processes may share one.
pub struct LibraryStore {
    dir: PathBuf,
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
        Self { dir }
    }

    /// The library folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Every component and every unusable file. A missing folder is an
    /// empty library.
    pub fn list(&self) -> io::Result<LibraryListing> {
        let mut listing = LibraryListing::default();
        if !self.folder_exists()? {
            return Ok(listing);
        }
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let Some(id) = name.strip_suffix(".json").filter(|n| !n.starts_with('.')) else {
                continue;
            };
            match read_component(id, &path) {
                Ok(c) => listing.components.push(c),
                // Deleted since the folder was read.
                Err(ReadError::Gone) => {}
                Err(ReadError::Unusable(reason)) => listing.unreadable.push(Unreadable {
                    id: id.to_string(),
                    reason,
                }),
            }
        }
        listing.components.sort_by(|a, b| a.id.cmp(&b.id));
        listing.unreadable.sort_by(|a, b| a.id.cmp(&b.id));
        flag_duplicate_names(&mut listing.components);
        Ok(listing)
    }

    /// Run `change` holding the library lock, after removing what an
    /// interrupted write left behind. Creates the folder when it is missing.
    pub fn locked<T, E: From<io::Error>>(
        &self,
        change: impl FnOnce(&LockedLibrary<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.ensure_folder()?;
        let lock = self.open_lock()?;
        lock.lock()?;
        self.remove_leftovers()?;
        change(&LockedLibrary { store: self })
    }

    /// Whether the folder exists; an error when it is not a real folder.
    fn folder_exists(&self) -> io::Result<bool> {
        match fs::symlink_metadata(&self.dir) {
            Ok(meta) if meta.is_dir() => Ok(true),
            Ok(_) => Err(refused("the library folder is not a folder")),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn ensure_folder(&self) -> io::Result<()> {
        if !self.folder_exists()? {
            if let Some(parent) = self.dir.parent() {
                fs::create_dir_all(parent)?;
            }
            match DirBuilder::new().mode(0o700).create(&self.dir) {
                // Another process created it first.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                other => other?,
            }
            self.folder_exists()?;
        }
        fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700))
    }

    /// The lock file, created when missing. `create_new` never follows a
    /// symlink, so a planted one is found by the check instead.
    fn open_lock(&self) -> io::Result<File> {
        let path = self.dir.join(LOCK_FILE);
        match private_file().open(&path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                open_regular(&path, OpenOptions::new().write(true))
            }
            other => other,
        }
    }

    fn remove_leftovers(&self) -> io::Result<()> {
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') && name.ends_with(TEMP_SUFFIX) {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
}

/// The library while its lock is held: the only way to change it.
pub struct LockedLibrary<'a> {
    store: &'a LibraryStore,
}

impl LockedLibrary<'_> {
    /// The library as it is now.
    pub fn list(&self) -> io::Result<LibraryListing> {
        self.store.list()
    }

    /// Write `component`'s file whole, replacing any earlier one.
    pub fn put(&self, component: &Component) -> io::Result<()> {
        let path = self.path_for(&component.id)?;
        let text = encode(component)?;
        let temp = self
            .store
            .dir
            .join(format!(".{}{TEMP_SUFFIX}", random_ulid()));
        let mut file = private_file().open(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, &path)?;
        self.sync_folder()
    }

    /// Remove the file of component `id`.
    pub fn delete(&self, id: &str) -> io::Result<()> {
        fs::remove_file(self.path_for(id)?)?;
        self.sync_folder()
    }

    fn path_for(&self, id: &str) -> io::Result<PathBuf> {
        match is_ulid(id) {
            true => Ok(self.store.dir.join(format!("{id}.json"))),
            false => Err(refused("not a component id")),
        }
    }

    fn sync_folder(&self) -> io::Result<()> {
        File::open(&self.store.dir)?.sync_all()
    }
}

fn refused(message: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message)
}

/// Options for a new file that only its owner can read.
fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    options
}

/// Open an existing regular file, refusing a symlink. The opened file is
/// compared with the checked one, in case the path changed in between.
fn open_regular(path: &Path, options: &OpenOptions) -> io::Result<File> {
    let checked = fs::symlink_metadata(path)?;
    if !checked.is_file() {
        return Err(refused("is not a regular file"));
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    match (opened.dev(), opened.ino()) == (checked.dev(), checked.ino()) {
        true => Ok(file),
        false => Err(refused("changed while it was opened")),
    }
}

enum ReadError {
    Gone,
    Unusable(String),
}

fn read_component(id: &str, path: &Path) -> Result<Component, ReadError> {
    let unusable = |reason: &str| ReadError::Unusable(reason.to_string());
    if !is_ulid(id) {
        return Err(unusable("has a file name that is not a component id"));
    }
    let file = open_regular(path, OpenOptions::new().read(true)).map_err(|e| match e.kind() {
        ErrorKind::NotFound => ReadError::Gone,
        ErrorKind::InvalidInput => ReadError::Unusable(e.to_string()),
        _ => unusable("cannot be opened"),
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_COMPONENT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unusable("cannot be read"))?;
    if bytes.len() > MAX_COMPONENT_BYTES {
        return Err(unusable("is over 64 KiB"));
    }
    let text = String::from_utf8(bytes).map_err(|_| unusable("is not UTF-8 text"))?;
    decode(id, &text).map_err(ReadError::Unusable)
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
