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
        todo!()
    }

    /// The bucket and prefix the lock was taken in, as `/status` names them.
    pub fn space(&self) -> &str {
        todo!()
    }
}

/// The folder of saved tokens.
pub struct LockTokens(JsonDirStore);

impl LockTokens {
    pub fn from_home() -> Self {
        todo!()
    }

    pub fn new(dir: PathBuf) -> Self {
        todo!()
    }

    /// The saved lock of diagram `id`; the error never quotes the file.
    pub fn read(&self, id: &str) -> Result<Option<SavedLock>, String> {
        todo!()
    }

    /// Keep `lock`, replacing any earlier one of the same diagram.
    pub fn save(&self, lock: &SavedLock) -> std::io::Result<()> {
        todo!()
    }

    /// Forget the lock of diagram `id`, if one is saved.
    pub fn remove(&self, id: &str) -> std::io::Result<()> {
        todo!()
    }
}

fn decode(id: &str, text: &str) -> Result<SavedLock, String> {
    todo!()
}
