//! Keeping role jobs out of the inbox store (T-NEW-10).
//!
//! Note history holds every prior body, so a role CLI that can read
//! `~/.ai/` could read text the operator replaced or deleted. A CLI counts as
//! *store-isolated* only where a path deny that covers the store is enforced
//! and proven (TS-66). Once any item has history, dispatch refuses a CLI that
//! is not, unless the operator set `accept_unverified_history: true` for that
//! role (`cli_unverified`, TS-76).

/// (agent, store isolation verified, evidence).
pub const TABLE: [(&str, bool, &str); 3] = [
    (
        "claude",
        true,
        "Read(~/.ai/**) deny in the role settings; TS-66 conformance probe",
    ),
    (
        "codex",
        false,
        "read-only sandbox still allows reads anywhere, including ~/.ai",
    ),
    ("grok", false, "no path deny is available"),
];

/// Whether `agent` is proven unable to read the inbox store.
pub fn store_isolated(agent: &str) -> bool {
    TABLE
        .iter()
        .any(|(a, isolated, _)| *a == agent && *isolated)
}

/// Whether a role job on `agent` may be dispatched, given whether any item
/// has note history and the role's `accept_unverified_history` setting.
pub fn history_gate(
    agent: &str,
    history_exists: bool,
    accept_unverified_history: bool,
) -> Result<(), super::RoleRefusal> {
    if history_exists && !accept_unverified_history && !store_isolated(agent) {
        return Err(super::RoleRefusal::CliUnverified(agent.to_string()));
    }
    Ok(())
}

/// Whether any item under `inbox_dir` has note history: a `note_version`
/// event in one of its `<id>.events.jsonl` logs.
pub fn history_exists(inbox_dir: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(inbox_dir) else {
        return false;
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".events.jsonl"))
        .any(|e| log_has_note_version(&e.path()))
}

/// Whether the log holds a `note_version` event. Only each line's `type`
/// is read; bodies are skipped, and a malformed line is ignored.
fn log_has_note_version(path: &std::path::Path) -> bool {
    use std::io::BufRead;
    #[derive(serde::Deserialize)]
    struct Kind {
        #[serde(rename = "type")]
        kind: Option<String>,
    }
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    std::io::BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Kind>(&line).ok())
        .any(|k| k.kind.as_deref() == Some("note_version"))
}

/// The files the gate reads at dispatch.
#[derive(Debug, Clone)]
pub struct GatePaths {
    /// `~/.ai/sebenza.yaml`, holding the per-role settings.
    pub config: std::path::PathBuf,
    /// The inbox store, searched for note history.
    pub inbox: std::path::PathBuf,
}

impl GatePaths {
    /// The global files. Unit tests start with the gate off, so they never
    /// read the developer's own home directory; tests that exercise the gate
    /// set the paths explicitly.
    pub fn default_for_build() -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
        Some(Self {
            config: common::config::global_config_path(),
            inbox: home.join(".ai").join("sebenza").join("inbox"),
        })
    }

    /// Refuse `agent` for `role` when the history gate says so. An isolated
    /// CLI never needs the config or the store read.
    pub fn check(&self, role: super::Role, agent: &str) -> Result<(), super::RoleRefusal> {
        if store_isolated(agent) {
            return Ok(());
        }
        history_gate(agent, history_exists(&self.inbox), self.accepts(role))
    }

    /// The role's `accept_unverified_history`. An unreadable or invalid
    /// config gives the conservative `false` (Q8).
    fn accepts(&self, role: super::Role) -> bool {
        common::config::load_factory_config_from(&self.config)
            .map(|c| {
                c.role_settings(settings_key(role))
                    .accept_unverified_history
            })
            .unwrap_or(false)
    }
}

/// The `factory:` entry whose settings govern `role`.
pub fn settings_key(role: super::Role) -> &'static str {
    use super::Role;
    match role {
        Role::Coordinator => "solution.coordinator",
        Role::SystemAnalyst | Role::SolutionsArchitect => "solution.designer",
        Role::SolutionReviewer => "solution.reviewer",
        Role::ProjectReviewer => "project.reviewer",
        Role::DiagramHelper => "diagrams.helper",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::role_runner::RoleRefusal;

    // TS-66: only a CLI whose store deny is proven counts as isolated; the
    // others are flagged.
    #[test]
    fn only_proven_clis_are_store_isolated() {
        assert!(store_isolated("claude"));
        assert!(!store_isolated("codex"));
        assert!(!store_isolated("grok"));
        assert!(!store_isolated("unknown-cli"));
    }

    #[test]
    fn claudes_deny_covers_the_store() {
        assert!(super::super::CLAUDE_READ_DENY.contains(&"Read(~/.ai/**)"));
    }

    // TS-76: once history exists, an unverified CLI is refused unless the
    // operator accepted it for that role.
    #[test]
    fn the_history_gate_refuses_unverified_clis_once_history_exists() {
        assert_eq!(history_gate("codex", false, false), Ok(()));
        assert_eq!(
            history_gate("codex", true, false),
            Err(RoleRefusal::CliUnverified("codex".into()))
        );
        assert_eq!(history_gate("codex", true, true), Ok(()));
        assert_eq!(history_gate("claude", true, false), Ok(()));
        assert_eq!(
            history_gate("grok", true, false),
            Err(RoleRefusal::CliUnverified("grok".into()))
        );
    }

    #[test]
    fn the_refusal_has_a_stable_code() {
        let e = crate::services::role_runner::RoleJobError::Refused(RoleRefusal::CliUnverified(
            "codex".into(),
        ));
        assert_eq!(e.code(), "cli_unverified");
    }

    fn inbox(events: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sebenza-history-gate-{}-{}",
            std::process::id(),
            common::util::id::random_ulid()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, body) in events {
            std::fs::write(dir.join(name), body).unwrap();
        }
        dir
    }

    #[test]
    fn history_is_found_only_from_note_version_events() {
        assert!(!history_exists(&inbox(&[])));
        let text_only = inbox(&[(
            "01AAA.events.jsonl",
            "{\"type\":\"note_upserted\",\"body\":\"mentions note_version in text\"}\n",
        )]);
        assert!(!history_exists(&text_only));
        let with_history = inbox(&[
            ("01AAA.events.jsonl", "{\"type\":\"comment\"}\n"),
            (
                "01BBB.events.jsonl",
                "{\"type\":\"comment\"}\n{\"type\":\"note_version\"}\n",
            ),
        ]);
        assert!(history_exists(&with_history));
        assert!(!history_exists(std::path::Path::new(
            "/nonexistent/sebenza-inbox"
        )));
    }
}
