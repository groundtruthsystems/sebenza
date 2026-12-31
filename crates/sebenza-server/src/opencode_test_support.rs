//! Shared set-up for the OpenCode end-to-end tests: a real git project with worktrees
//! whose metadata Sebenza would have written. No tmux, no real CLI, no network.

pub(crate) mod stub;

use crate::operator_e2e_tests::Daemon;
use crate::services::project_manager::ProjectApp;
use common::adapters::fs::{read_worktree_meta, write_worktree_meta};
use common::domain::model::{ROOT_TAB_ID, WorktreeMeta};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

pub(crate) fn git(cwd: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A project repository registered with the daemon.
pub(crate) struct Project {
    pub(crate) app: Arc<ProjectApp>,
    root: PathBuf,
}

impl Project {
    pub(crate) fn new(d: &Daemon) -> Project {
        let root = d.base.join("proj");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        git(&root, &["commit", "-q", "--allow-empty", "-m", "init"]);
        let app = d.state.manager.add_ephemeral(&root.to_string_lossy());
        Project { app, root }
    }

    /// Add a worktree run by `agent` in `runtime`; the root tab saves `session`.
    pub(crate) fn worktree(
        &self,
        branch: &str,
        agent: &str,
        runtime: &str,
        session: Option<&str>,
    ) -> PathBuf {
        let path = self.root.with_file_name(format!("wt-{branch}"));
        git(
            &self.root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                branch,
                &path.to_string_lossy(),
            ],
        );
        let meta: WorktreeMeta = serde_json::from_value(serde_json::json!({
            "schemaVersion": 1, "worktreeId": format!("id-{branch}"), "branch": branch,
            "createdAt": "2026-01-01T00:00:00Z", "profile": "default", "agent": agent,
            "runtime": runtime, "startupEnvValues": {}, "allocatedPorts": {},
            "tabs": [{"tabId": ROOT_TAB_ID, "kind": "root", "label": "Work",
                "sessionId": session, "paneId": null, "createdAt": "2026-01-01T00:00:00Z"}],
            "activeTabId": ROOT_TAB_ID,
        }))
        .expect("meta");
        write_worktree_meta(&self.git_dir(&path), &meta).unwrap();
        self.reconcile();
        path
    }

    /// Reconcile now; request handlers skip it when the last one was recent.
    pub(crate) fn reconcile(&self) {
        self.app
            .reconciliation
            .reconcile(&self.app.path, &self.app.runtime, true);
    }

    pub(crate) fn git_dir(&self, worktree: &Path) -> String {
        self.app
            .git
            .resolve_worktree_git_dir(&worktree.to_string_lossy())
            .unwrap()
    }

    pub(crate) fn meta(&self, worktree: &Path) -> WorktreeMeta {
        read_worktree_meta(&self.git_dir(worktree)).unwrap()
    }

    pub(crate) fn path(&self, rest: &str) -> String {
        format!("/{}/api/{rest}", self.app.prefix)
    }
}
