//! A folder of small JSON files, one per record and named by its ULID, with
//! no index file. The component library and the shared diagrams use it.
//!
//! - **Writes** run in [`JsonDirStore::locked`]: an exclusive lock on
//!   `.lock`, shared with other processes, then a temporary file, a sync and
//!   a rename. Reads take no lock: a rename is atomic, so they see an old or
//!   a new file, never half of one.
//! - **A file that cannot be used** is listed with a reason and otherwise
//!   left alone.
//! - **Symlinks** are refused for the folder, the lock and every entry, so
//!   nothing outside the folder is read or written.

use crate::util::id::{is_ulid, random_ulid};
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const LOCK_FILE: &str = ".lock";
const TEMP_SUFFIX: &str = ".tmp";

/// What a folder holds, for its messages and its limit.
#[derive(Debug, Clone, Copy)]
pub struct DirKind {
    /// The folder, as in "the library folder".
    pub folder: &'static str,
    /// One record, as in "not a component id".
    pub record: &'static str,
    /// Largest file read or written, in bytes.
    pub max_bytes: usize,
}

/// A file in the folder that cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The file name without `.json`: the record's id, unless the file was
    /// misnamed by hand.
    pub id: String,
    /// Why, without quoting the file.
    pub reason: String,
}

/// Why one file gave no record.
#[derive(Debug)]
pub enum ReadError {
    Missing,
    Unusable(String),
    /// The folder itself cannot be used.
    Io(io::Error),
}

/// Every record of a folder and every unusable file, each sorted by id.
pub type Listing<T> = (Vec<T>, Vec<Unreadable>);

/// The folder. Any number of processes may share one.
pub struct JsonDirStore {
    dir: PathBuf,
    kind: DirKind,
}

impl JsonDirStore {
    pub fn new(dir: PathBuf, kind: DirKind) -> Self {
        Self { dir, kind }
    }

    /// The folder's path.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The name of every record file without its `.json`, sorted, without
    /// reading any. A missing folder is empty.
    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        if !self.folder_exists()? {
            return Ok(names);
        }
        for entry in fs::read_dir(&self.dir)? {
            let name = entry?.file_name();
            let name = name.to_string_lossy();
            if let Some(id) = name.strip_suffix(".json").filter(|n| !n.starts_with('.')) {
                names.push(id.to_string());
            }
        }
        names.sort();
        Ok(names)
    }

    /// Every record, read one file at a time through `decode`, which is
    /// given the id the file is named after and its text.
    pub fn list<T>(
        &self,
        decode: impl Fn(&str, &str) -> Result<T, String>,
    ) -> io::Result<Listing<T>> {
        let (mut records, mut unreadable) = (Vec::new(), Vec::new());
        for id in self.names()? {
            match self.read_file(&id, &decode) {
                Ok(record) => records.push(record),
                // Deleted since the folder was read.
                Err(ReadError::Missing) => {}
                Err(ReadError::Unusable(reason)) => unreadable.push(Unreadable { id, reason }),
                Err(ReadError::Io(e)) => return Err(e),
            }
        }
        Ok((records, unreadable))
    }

    /// The record `id`, reading only its file.
    pub fn read<T>(
        &self,
        id: &str,
        decode: impl Fn(&str, &str) -> Result<T, String>,
    ) -> Result<T, ReadError> {
        match self.folder_exists().map_err(ReadError::Io)? {
            true => self.read_file(id, &decode),
            false => Err(ReadError::Missing),
        }
    }

    fn read_file<T>(
        &self,
        id: &str,
        decode: &impl Fn(&str, &str) -> Result<T, String>,
    ) -> Result<T, ReadError> {
        let DirKind {
            record, max_bytes, ..
        } = self.kind;
        let unusable = |reason: &str| ReadError::Unusable(reason.to_string());
        if !is_ulid(id) {
            return Err(ReadError::Unusable(format!(
                "has a file name that is not a {record} id"
            )));
        }
        let path = self.dir.join(format!("{id}.json"));
        let file =
            open_regular(&path, OpenOptions::new().read(true)).map_err(|e| match e.kind() {
                ErrorKind::NotFound => ReadError::Missing,
                ErrorKind::InvalidInput => ReadError::Unusable(e.to_string()),
                _ => unusable("cannot be opened"),
            })?;
        let mut bytes = Vec::new();
        file.take(max_bytes as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unusable("cannot be read"))?;
        if bytes.len() > max_bytes {
            return Err(ReadError::Unusable(self.over_limit()));
        }
        let text = String::from_utf8(bytes).map_err(|_| unusable("is not UTF-8 text"))?;
        decode(id, &text).map_err(ReadError::Unusable)
    }

    fn over_limit(&self) -> String {
        format!("is over {} KiB", self.kind.max_bytes / 1024)
    }

    /// Run `change` holding the folder's lock, after removing what an
    /// interrupted write left behind. Creates the folder when it is missing.
    pub fn locked<T, E: From<io::Error>>(
        &self,
        change: impl FnOnce(&LockedDir<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.ensure_folder()?;
        let lock = self.open_lock(LOCK_FILE)?;
        lock.lock()?;
        self.remove_leftovers()?;
        change(&LockedDir { store: self })
    }

    /// Whether the folder exists; an error when it is not a real folder.
    fn folder_exists(&self) -> io::Result<bool> {
        match fs::symlink_metadata(&self.dir) {
            Ok(meta) if meta.is_dir() => Ok(true),
            Ok(_) => Err(refused(format!(
                "the {} folder is not a folder",
                self.kind.folder
            ))),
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

    /// Hold the lock file `name` until the returned lock is dropped, or
    /// `None` while anyone else holds it. For work too long for [`locked`].
    ///
    /// [`locked`]: Self::locked
    pub fn try_hold(&self, name: &str) -> io::Result<Option<HeldLock>> {
        self.ensure_folder()?;
        let file = self.open_lock(name)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(HeldLock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    /// A lock file, created when missing. `create_new` never follows a
    /// symlink, so a planted one is found by the check instead.
    fn open_lock(&self, name: &str) -> io::Result<File> {
        let path = self.dir.join(name);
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

/// A lock held for longer than one change. Dropping it unlocks at once:
/// closing the file alone would not while a child process that is just being
/// started still shares it.
#[derive(Debug)]
pub struct HeldLock(File);

impl Drop for HeldLock {
    fn drop(&mut self) {
        // Closing the file is the fallback.
        let _ = self.0.unlock();
    }
}

/// The folder while its lock is held: the only way to change it.
pub struct LockedDir<'a> {
    store: &'a JsonDirStore,
}

impl LockedDir<'_> {
    /// Write the file of record `id` whole, replacing any earlier one.
    pub fn put(&self, id: &str, text: &str) -> io::Result<()> {
        let path = self.path_for(id)?;
        if text.len() > self.store.kind.max_bytes {
            return Err(refused(format!(
                "the {} {}",
                self.store.kind.record,
                self.store.over_limit()
            )));
        }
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

    /// Remove the file of record `id`.
    pub fn delete(&self, id: &str) -> io::Result<()> {
        fs::remove_file(self.path_for(id)?)?;
        self.sync_folder()
    }

    fn path_for(&self, id: &str) -> io::Result<PathBuf> {
        match is_ulid(id) {
            true => Ok(self.store.dir.join(format!("{id}.json"))),
            false => Err(refused(format!("not a {} id", self.store.kind.record))),
        }
    }

    fn sync_folder(&self) -> io::Result<()> {
        File::open(&self.store.dir)?.sync_all()
    }
}

fn refused(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message.into())
}

/// Options for a new file that only its owner can read.
fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    options
}

/// How often a file may be replaced while it is being opened. A save replaces
/// it whole, so a read at that moment only has to start again.
const OPEN_ATTEMPTS: usize = 20;

/// Open an existing regular file, refusing a symlink.
fn open_regular(path: &Path, options: &OpenOptions) -> io::Result<File> {
    for _ in 0..OPEN_ATTEMPTS {
        if let Some(file) = open_checked(path, options)? {
            return Ok(file);
        }
    }
    Err(refused("changed while it was opened"))
}

/// Open a regular file and compare it with the one that was checked, or
/// `None` when the path changed in between.
fn open_checked(path: &Path, options: &OpenOptions) -> io::Result<Option<File>> {
    let checked = fs::symlink_metadata(path)?;
    if !checked.is_file() {
        return Err(refused("is not a regular file"));
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    let is_same = (opened.dev(), opened.ino()) == (checked.dev(), checked.ino());
    Ok(is_same.then_some(file))
}
