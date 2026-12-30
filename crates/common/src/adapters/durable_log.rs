//! Append-only, fsynced JSON-lines files: what the review log and the
//! force-unlock journal share.
//!
//! An append is one `write` of the whole line, then a data sync, which is the
//! commit point. When either fails the line is cut off again before the error
//! is returned. A crash mid-write leaves a torn final line; it never held a
//! committed record, so it is cut off before the next read or append.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// The file opened for read and append under an exclusive lock that lasts
/// until it is dropped. With `create`, its folder is made owner-only and the
/// file is created when missing; without, a missing file is `None`.
pub fn open_locked(path: &Path, create: bool) -> io::Result<Option<File>> {
    if create {
        ensure_private_dir(path)?;
    }
    let existed = path.exists();
    let opened = OpenOptions::new()
        .read(true)
        .append(true)
        .create(create)
        .mode(0o600)
        .open(path);
    let file = match opened {
        Ok(f) => f,
        Err(e) if !create && e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    file.lock()?;
    if !existed {
        sync_parent(path)?;
    }
    Ok(Some(file))
}

fn ensure_private_dir(path: &Path) -> io::Result<()> {
    let Some(dir) = path.parent() else {
        return Ok(());
    };
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Append `line`, which must hold no newline: one write, then a data sync.
pub fn append_line(file: &mut File, line: &str) -> io::Result<()> {
    if line.contains('\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a log record is one line",
        ));
    }
    let before = file.metadata()?.len();
    match file
        .write_all(format!("{line}\n").as_bytes())
        .and_then(|()| sync_data(file))
    {
        Ok(()) => Ok(()),
        Err(e) => Err(roll_back(file, before, e)),
    }
}

/// Cut the file back to `len` after a failed append and return `failed`.
/// A whole line whose sync failed would otherwise read as committed to
/// every later fold in this process, though it may never reach the disk.
fn roll_back(file: &File, len: u64, failed: io::Error) -> io::Error {
    match file.set_len(len).and_then(|()| file.sync_data()) {
        Ok(()) => failed,
        Err(e) => io::Error::other(format!("{failed}; rolling the line back failed: {e}")),
    }
}

fn sync_data(file: &File) -> io::Result<()> {
    #[cfg(test)]
    hooks::injected_sync_failure()?;
    file.sync_data()
}

/// Test-only fault injection for the append's data sync.
#[cfg(test)]
pub(crate) mod hooks {
    use std::cell::Cell;

    thread_local! {
        static FAIL_NEXT_SYNC: Cell<bool> = const { Cell::new(false) };
    }

    /// Make the next append's data sync on this thread fail.
    pub(crate) fn fail_next_sync() {
        FAIL_NEXT_SYNC.with(|f| f.set(true));
    }

    pub(super) fn injected_sync_failure() -> std::io::Result<()> {
        if FAIL_NEXT_SYNC.with(|f| f.replace(false)) {
            return Err(std::io::Error::other("injected sync failure"));
        }
        Ok(())
    }
}

/// A new log's directory entry must survive a crash too.
fn sync_parent(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(dir) => File::open(dir)?.sync_all(),
        None => Ok(()),
    }
}

/// The whole file as text, first cut after its last newline so a torn tail
/// can never merge with the next append.
pub fn read_repaired(file: &mut File) -> io::Result<String> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut bytes)?;
    let keep = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    if keep < bytes.len() {
        file.set_len(keep as u64)?;
        file.sync_data()?;
        bytes.truncate(keep);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::id::random_ulid;
    use std::path::PathBuf;

    fn temp_path() -> PathBuf {
        std::env::temp_dir()
            .join(format!("sebenza-durable-log-{}", random_ulid()))
            .join("log.jsonl")
    }

    #[test]
    fn appended_lines_are_read_back_from_an_owner_only_file() {
        let path = temp_path();
        let mut file = open_locked(&path, true).unwrap().unwrap();
        append_line(&mut file, "one").unwrap();
        append_line(&mut file, "two").unwrap();
        assert_eq!(read_repaired(&mut file).unwrap(), "one\ntwo\n");
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }

    #[test]
    fn a_missing_file_is_none_and_is_not_created() {
        let path = temp_path();
        assert!(open_locked(&path, false).unwrap().is_none());
        assert!(!path.exists());
    }

    #[test]
    fn a_failed_sync_leaves_no_line_behind() {
        let path = temp_path();
        let mut file = open_locked(&path, true).unwrap().unwrap();
        append_line(&mut file, "kept").unwrap();
        hooks::fail_next_sync();
        assert!(append_line(&mut file, "lost").is_err());
        assert_eq!(read_repaired(&mut file).unwrap(), "kept\n");
    }

    #[test]
    fn a_torn_tail_is_cut_before_the_next_append() {
        let path = temp_path();
        let mut file = open_locked(&path, true).unwrap().unwrap();
        file.write_all(b"whole\n{\"torn").unwrap();
        assert_eq!(read_repaired(&mut file).unwrap(), "whole\n");
        append_line(&mut file, "next").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "whole\nnext\n");
    }

    #[test]
    fn a_record_holding_a_newline_is_refused() {
        let mut file = open_locked(&temp_path(), true).unwrap().unwrap();
        assert!(append_line(&mut file, "a\nb").is_err());
        assert_eq!(read_repaired(&mut file).unwrap(), "");
    }
}
