//! The lock tokens this machine holds, so that the next command can go on
//! under the same lock: one owner-only file per diagram.

use std::path::PathBuf;

use common::adapters::json_dir_store::{DirKind, JsonDirStore, ReadError};
use common::domain::remote_diagram::LockToken;
use serde::{Deserialize, Serialize};

const SCHEMA_VERSION: u32 = 1;
const KIND: DirKind = DirKind {
    folder: "lock token",
    record: "diagram",
    max_bytes: 4 * 1024,
};

/// A lock this machine took. It has no `Debug`, which could print the token.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedLock {
    schema_version: u32,
    pub diagram_id: String,
    pub lock_id: String,
    pub token: String,
    acquired_at: String,
}

impl SavedLock {
    pub fn new(diagram_id: &str, lock_id: &str, token: &str) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            diagram_id: diagram_id.into(),
            lock_id: lock_id.into(),
            token: token.into(),
            acquired_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// The bucket and prefix the lock was taken in, as `/status` names them.
    pub fn space(&self) -> &str {
        self.token.split('.').next().unwrap_or("")
    }
}

/// The folder of saved tokens.
pub struct LockTokens(JsonDirStore);

impl LockTokens {
    pub fn from_home() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
        Self::new(PathBuf::from(home).join(".ai/sebenza/remote-diagrams/tokens"))
    }

    pub fn new(dir: PathBuf) -> Self {
        Self(JsonDirStore::new(dir, KIND))
    }

    /// The saved lock of diagram `id`; the error never quotes the file.
    pub fn read(&self, id: &str) -> Result<Option<SavedLock>, String> {
        match self.0.read(id, decode) {
            Ok(saved) => Ok(Some(saved)),
            Err(ReadError::Missing) => Ok(None),
            Err(ReadError::Unusable(reason)) => Err(reason),
            Err(ReadError::Io(e)) => Err(e.to_string()),
        }
    }

    /// Keep `lock`, replacing any earlier one of the same diagram.
    pub fn save(&self, lock: &SavedLock) -> std::io::Result<()> {
        let text = serde_json::to_string(lock)?;
        self.0.locked(|dir| dir.put(&lock.diagram_id, &text))
    }

    /// Forget the lock of diagram `id`, if one is saved.
    pub fn remove(&self, id: &str) -> std::io::Result<()> {
        match self.0.locked(|dir| dir.delete(id)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

fn decode(id: &str, text: &str) -> Result<SavedLock, String> {
    let saved: SavedLock = serde_json::from_str(text).map_err(|_| "is not a saved lock")?;
    let usable = saved.schema_version == SCHEMA_VERSION
        && saved.diagram_id == id
        && saved.token.parse::<LockToken>().is_ok();
    match usable {
        true => Ok(saved),
        false => Err("is not a lock of this diagram".into()),
    }
}
