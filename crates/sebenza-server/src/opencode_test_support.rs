//! Shared set-up for the OpenCode end-to-end tests: a real git project with worktrees
//! whose metadata Sebenza would have written, and a tmux server of its own. No real CLI,
//! no network.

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

const PRIVATE: &str = "SEBENZA_TEST_PRIVATE_TMUX";

/// Run the calling test, named `test`, in a child process with its own tmux server, home
/// and `PATH`. Returns true in the parent, once the child has passed. The user's tmux
/// server is never contacted.
pub(crate) async fn in_private_tmux(test: &str) -> bool {
    if std::env::var_os(PRIVATE).is_some() {
        return false;
    }
    // Short: a socket path has little room.
    let home = PathBuf::from(format!("/tmp/oc-{}", common::util::id::random_hex(4)));
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let run = |program: &std::ffi::OsStr| {
        let mut c = tokio::process::Command::new(program);
        c.env(PRIVATE, &bin)
            .env("TMUX_TMPDIR", &home)
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .env("HOME", &home)
            .env("SHELL", "/bin/sh")
            .env("PATH", &path);
        c
    };
    let out = run(std::env::current_exe().unwrap().as_os_str())
        .args(["--exact", test, "--nocapture"])
        .output()
        .await
        .unwrap();
    let _ = run("tmux".as_ref()).arg("kill-server").output().await;
    let _ = std::fs::remove_dir_all(&home);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    true
}

/// A daemon and project whose panes run the stub CLI. Only inside [`in_private_tmux`].
pub(crate) struct Bench {
    pub(crate) stub: stub::Stub,
    pub(crate) d: Daemon,
    pub(crate) p: Project,
}

impl Bench {
    pub(crate) async fn new() -> Bench {
        Self::with(stub::Stub::start().await).await
    }

    pub(crate) async fn with(stub: stub::Stub) -> Bench {
        let bin = PathBuf::from(std::env::var_os(PRIVATE).expect("run inside in_private_tmux"));
        std::os::unix::fs::symlink(stub.dir.join("opencode"), bin.join("opencode")).unwrap();
        for other in ["claude", "codex", "grok"] {
            std::fs::write(bin.join(other), "#!/bin/sh\nexit 0\n").unwrap();
            stub::chmod(&bin.join(other), 0o755);
        }
        let d = Daemon::start_with(Default::default(), Some(stub.client())).await;
        let p = Project::new(&d);
        Bench { stub, d, p }
    }

    /// A project request with the server token.
    pub(crate) async fn call(
        &self,
        method: &'static str,
        rest: &str,
        body: Option<serde_json::Value>,
    ) -> (u16, serde_json::Value) {
        let path = self.p.path(rest);
        let mut c = self.d.spa(method, &path, crate::operator_e2e_tests::TOKEN);
        c.body = body;
        self.d.send(c).await
    }

    /// A worktree whose terminal is open on `session`.
    pub(crate) async fn opened(&self, branch: &str, session: &str) -> PathBuf {
        let wt = self.p.worktree(branch, "opencode", "host", Some(session));
        self.stub.add_session(session, &wt, CREATED_MS);
        let path = format!("worktrees/{branch}/open");
        let (code, v) = self.call("POST", &path, Some(serde_json::json!({}))).await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(self.saved(&wt, "root").as_deref(), Some(session));
        wt
    }

    pub(crate) async fn chat(&self, branch: &str, text: &str) -> (u16, serde_json::Value) {
        let path = format!("agents/worktrees/{branch}/messages");
        let body = serde_json::json!({"text": text});
        self.call("POST", &path, Some(body)).await
    }

    pub(crate) async fn interrupt(&self, branch: &str) -> (u16, serde_json::Value) {
        let path = format!("agents/worktrees/{branch}/interrupt");
        self.call("POST", &path, None).await
    }

    /// The `--session` ids of the OpenCode terminals started so far, once there are `n`.
    pub(crate) async fn launched(&self, n: usize) -> Vec<String> {
        let sessions = || -> Vec<String> {
            self.stub
                .cli_calls(&["--session"])
                .into_iter()
                .map(|c| c.args[1].clone())
                .collect()
        };
        stub::eventually("OpenCode terminals to open", || sessions().len() >= n).await;
        sessions()
    }

    /// The saved session of a tab.
    pub(crate) fn saved(&self, worktree: &Path, tab_id: &str) -> Option<String> {
        self.p
            .meta(worktree)
            .tabs?
            .into_iter()
            .find(|t| t.tab_id == tab_id)?
            .session_id
    }

    /// Everything printed in a tab's pane.
    pub(crate) fn pane_text(&self, pane: &str) -> String {
        let out = Command::new("tmux")
            .args(["capture-pane", "-p", "-J", "-t", pane])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).to_string()
    }
}

/// When [`Project::worktree`] worktrees were made, as text and as the service's time.
pub(crate) const CREATED_AT: &str = "2026-01-01T00:00:00Z";
pub(crate) const CREATED_MS: i64 = 1_767_225_600_000;

/// A project repository registered with the daemon.
pub(crate) struct Project {
    pub(crate) app: Arc<ProjectApp>,
    pub(crate) root: PathBuf,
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
            "createdAt": CREATED_AT, "profile": "default", "agent": agent,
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

    /// Change a worktree's saved metadata.
    pub(crate) fn edit_meta(&self, worktree: &Path, change: impl FnOnce(&mut WorktreeMeta)) {
        let mut meta = self.meta(worktree);
        change(&mut meta);
        write_worktree_meta(&self.git_dir(worktree), &meta).unwrap();
        self.reconcile();
    }

    pub(crate) fn path(&self, rest: &str) -> String {
        format!("/{}/api/{rest}", self.app.prefix)
    }
}
