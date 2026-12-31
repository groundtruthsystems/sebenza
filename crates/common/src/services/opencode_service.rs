//! What Sebenza needs from OpenCode's background service, and nothing more.
//!
//! OpenCode 2.7 keeps every session in one service per user. The tab lifecycle lives in
//! this crate, so the interface does too; `sebenza-server` implements it over HTTP. Every
//! method blocks: call from `spawn_blocking`.

use std::collections::HashMap;

/// Why the service could not do something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpencodeError {
    /// Not running, unreachable, or its password is missing or refused.
    Unavailable(String),
    /// The CLI or the running service is too old, or its version is unreadable.
    Unsupported(String),
}

impl OpencodeError {
    pub fn message(&self) -> &str {
        match self {
            OpencodeError::Unavailable(m) | OpencodeError::Unsupported(m) => m,
        }
    }

    /// The HTTP status a route answers with.
    pub fn status(&self) -> u16 {
        match self {
            OpencodeError::Unavailable(_) => 503,
            OpencodeError::Unsupported(_) => 409,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpencodeSession {
    pub id: String,
    pub directory: String,
    /// Set for a subagent's session.
    pub parent_id: Option<String>,
    pub created_ms: i64,
    pub updated_ms: i64,
}

/// Whether a session is running a turn, as the service reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionActivity {
    Inactive,
    Running,
    AwaitingPermission,
}

pub trait OpencodeService: Send + Sync {
    /// Refuse an installed CLI Sebenza cannot use.
    fn check_cli(&self) -> Result<(), OpencodeError>;
    /// Reach the service without starting it.
    fn check(&self) -> Result<(), OpencodeError>;
    /// Reach the service, starting it once if it is not running.
    fn ensure_running(&self) -> Result<(), OpencodeError>;
    fn session(&self, id: &str) -> Result<Option<OpencodeSession>, OpencodeError>;
    /// Top-level sessions of exactly this directory.
    fn sessions_in(&self, directory: &str) -> Result<Vec<OpencodeSession>, OpencodeError>;
    fn create(
        &self,
        id: &str,
        directory: &str,
        model: Option<&str>,
    ) -> Result<OpencodeSession, OpencodeError>;
    /// Copy a session with its messages. `None` when the service does not know it.
    fn fork(&self, id: &str) -> Result<Option<OpencodeSession>, OpencodeError>;
    fn has_messages(&self, id: &str) -> Result<bool, OpencodeError>;
    /// Stop the session's turn; `false` when nothing was running.
    fn interrupt(&self, id: &str) -> Result<bool, OpencodeError>;
    fn activity(&self, id: &str) -> Result<SessionActivity, OpencodeError>;
    /// The session as `opencode session export`, run in `directory`, prints it. The CLI
    /// starts a stopped service, so ask the service about the session first.
    fn export(&self, id: &str, directory: &str) -> Result<String, OpencodeError>;
}

/// The service of a process that was not given one: always unavailable.
pub struct NoOpencodeService;

fn none<T>() -> Result<T, OpencodeError> {
    Err(OpencodeError::Unavailable(
        "The OpenCode service is not available here".to_string(),
    ))
}

impl OpencodeService for NoOpencodeService {
    fn check_cli(&self) -> Result<(), OpencodeError> {
        none()
    }
    fn check(&self) -> Result<(), OpencodeError> {
        none()
    }
    fn ensure_running(&self) -> Result<(), OpencodeError> {
        none()
    }
    fn session(&self, _: &str) -> Result<Option<OpencodeSession>, OpencodeError> {
        none()
    }
    fn sessions_in(&self, _: &str) -> Result<Vec<OpencodeSession>, OpencodeError> {
        none()
    }
    fn create(&self, _: &str, _: &str, _: Option<&str>) -> Result<OpencodeSession, OpencodeError> {
        none()
    }
    fn fork(&self, _: &str) -> Result<Option<OpencodeSession>, OpencodeError> {
        none()
    }
    fn has_messages(&self, _: &str) -> Result<bool, OpencodeError> {
        none()
    }
    fn interrupt(&self, _: &str) -> Result<bool, OpencodeError> {
        none()
    }
    fn activity(&self, _: &str) -> Result<SessionActivity, OpencodeError> {
        none()
    }
    fn export(&self, _: &str, _: &str) -> Result<String, OpencodeError> {
        none()
    }
}

/// `ses_` and then only letters and digits, so an id is never a flag, a path or shell
/// syntax. The UUIDs older versions of Sebenza invented do not match.
pub fn is_session_id(id: &str) -> bool {
    id.strip_prefix("ses_").is_some_and(|rest| {
        !rest.is_empty() && rest.len() <= 64 && rest.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

pub fn new_session_id() -> String {
    format!("ses_{}", crate::util::id::random_ulid())
}

/// The session `id` names when it is usable here: well formed, known to the service, and
/// in `worktree_path`. The service is shared by every project, so the directory check is
/// what keeps one worktree's actions off another's session.
pub fn usable_session(
    service: &dyn OpencodeService,
    id: Option<&str>,
    worktree_path: &str,
) -> Result<Option<OpencodeSession>, OpencodeError> {
    let Some(id) = id.filter(|id| is_session_id(id)) else {
        return Ok(None);
    };
    Ok(service
        .session(id)?
        .filter(|s| s.id == id && same_directory(&s.directory, worktree_path)))
}

/// Exact, never a prefix match, after resolving symlinks on both sides.
pub fn same_directory(a: &str, b: &str) -> bool {
    a == b || crate::adapters::git::canonical_path(a) == crate::adapters::git::canonical_path(b)
}

/// Where OpenCode installs itself is not on every server's `PATH`.
pub fn opencode_binary() -> String {
    std::env::var_os("HOME")
        .map(|home| std::path::Path::new(&home).join(".opencode/bin/opencode"))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "opencode".to_string())
}

/// The environment every `opencode` process Sebenza starts begins from. In 2.7 an agent's
/// shell commands inherit the client's environment, so the server's own never goes in.
pub fn basic_env() -> HashMap<String, String> {
    basic_env_from(std::env::vars())
}

fn basic_env_from(vars: impl Iterator<Item = (String, String)>) -> HashMap<String, String> {
    vars.filter(|(k, _)| {
        matches!(k.as_str(), "PATH" | "HOME" | "LANG" | "LANGUAGE")
            || k.starts_with("LC_")
            || k.starts_with("XDG_")
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_session_ids_are_accepted() {
        assert!(is_session_id("ses_d35c65eaeffel88TXw9KEpGMEY"));
        assert!(is_session_id(&new_session_id()));
        for bad in [
            "",
            "ses_",
            "b1946ac9-2b0c-4c1e-9b1e-0f7a4c5d6e7f",
            "ses_a;touch x",
            "ses_$(id)",
            "ses_../x",
            "--auto",
        ] {
            assert!(!is_session_id(bad), "{bad}");
        }
    }

    // TS-19: nothing of the server's own environment is passed on.
    #[test]
    fn the_basic_environment_holds_no_sebenza_or_secret_values() {
        let env = basic_env_from(
            [
                "PATH",
                "HOME",
                "LC_ALL",
                "XDG_STATE_HOME",
                "SEBENZA_CONTROL_TOKEN",
                "SEBENZA_CONTROL_URL",
                "AWS_SECRET_ACCESS_KEY",
            ]
            .iter()
            .map(|k| (k.to_string(), "v".to_string())),
        );
        let mut keys: Vec<_> = env.into_keys().collect();
        keys.sort();
        assert_eq!(keys, ["HOME", "LC_ALL", "PATH", "XDG_STATE_HOME"]);
    }

    #[test]
    fn a_missing_service_is_a_503() {
        let e = NoOpencodeService.check().unwrap_err();
        assert_eq!(e.status(), 503);
        assert_eq!(OpencodeError::Unsupported("x".into()).status(), 409);
    }
}
