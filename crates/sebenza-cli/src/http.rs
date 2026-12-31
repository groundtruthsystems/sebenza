//! HTTP client for `sebenza-server`. Every `sebenza-cli` command talks to a running server
//! over these endpoints (see `crates/backend/src/server.rs` for the routes).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use serde_json::{Value, json};

// ── Wire types (camelCase per the server's serde config) ────────────────────

#[derive(Debug, Clone, Deserialize)]
pub struct ProjectSummary {
    pub prefix: String,
    pub name: String,
    pub path: String,
    pub active: bool,
}

#[derive(Debug, Deserialize)]
struct ProjectsResponse {
    projects: Vec<ProjectSummary>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddProjectResponse {
    pub initializing: bool,
    pub path: String,
    pub project: Option<ProjectSummary>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInit {
    pub path: String,
    pub phase: String,
    pub prefix: Option<String>,
    pub name: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ProjectInitsResponse {
    inits: Vec<ProjectInit>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeTab {
    pub tab_id: String,
    pub label: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrEntry {
    pub number: i64,
    pub url: String,
    pub state: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeSnapshot {
    pub branch: String,
    /// `"main"` for the repository's own checkout, `"linked"` for a worktree.
    /// Defaults for older servers that don't send it.
    #[serde(default = "default_worktree_kind")]
    pub kind: String,
    pub label: Option<String>,
    #[serde(default)]
    pub base_branch: Option<String>,
    pub archived: bool,
    pub profile: Option<String>,
    pub agent_name: Option<String>,
    /// `mux` is the open flag: the tmux session exists.
    pub mux: bool,
    #[serde(default)]
    pub status: String,
    /// `"none"`, `"permission_request"` or `"user_question"`: whether the worktree is
    /// waiting on a human. A plain `String` (like `status` above) with a default, so an
    /// older server that omits it, or a newer one that adds a state this binary predates,
    /// still lists rather than failing to parse.
    #[serde(default)]
    pub feedback_state: String,
    #[serde(default)]
    pub prs: Vec<PrEntry>,
    #[serde(default)]
    pub oneshot: Option<serde_json::Value>,
    #[serde(default)]
    pub tabs: Vec<WorktreeTab>,
    pub active_tab_id: Option<String>,
}

/// One project's worktrees in the cross-project view (`GET /api/active-worktrees`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveWorktreeProject {
    pub prefix: String,
    pub name: String,
    #[serde(default)]
    pub worktrees: Vec<WorktreeSnapshot>,
}

#[derive(Debug, Deserialize)]
pub struct ActiveWorktreesResponse {
    #[serde(default)]
    pub projects: Vec<ActiveWorktreeProject>,
}

fn default_worktree_kind() -> String {
    "linked".to_string()
}

#[derive(Debug, Deserialize)]
struct WorktreeListResponse {
    worktrees: Vec<WorktreeSnapshot>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentsUiMessage {
    pub id: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub text: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i64>,
}

fn default_kind() -> String {
    "text".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConversationState {
    #[serde(default)]
    messages: Vec<AgentsUiMessage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConversationHistoryResponse {
    conversation: ConversationState,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub main_branch: String,
}

#[derive(Debug, Deserialize)]
pub struct ProjectSnapshot {
    pub project: ProjectInfo,
    pub worktrees: Vec<WorktreeSnapshot>,
}

#[derive(Debug, Deserialize)]
struct CreatedTab {
    tab: WorktreeTab,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateWorktreeResponse {
    primary_branch: String,
    branches: Vec<String>,
}

// ── Path helpers (canonical git-root resolution) ────────────────────────────

/// Resolve a directory to its canonical project (git) root — the shared root
/// even from a linked worktree. Returns None when the dir isn't a git work tree.
pub fn resolve_project_root(cwd: &str) -> Option<String> {
    let common = Command::new("git")
        .args(["rev-parse", "--git-common-dir"])
        .current_dir(cwd)
        .output()
        .ok()?;
    if common.status.success() {
        let common_dir = String::from_utf8_lossy(&common.stdout).trim().to_string();
        if !common_dir.is_empty() {
            let joined = Path::new(cwd).join(&common_dir);
            if let Some(parent) = joined.parent() {
                return Some(parent.to_string_lossy().to_string());
            }
        }
    }
    let top = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(cwd)
        .output()
        .ok()?;
    if top.status.success() {
        let root = String::from_utf8_lossy(&top.stdout).trim().to_string();
        if !root.is_empty() {
            return Some(root);
        }
    }
    None
}

/// Canonicalize a path for equality comparison (collapse symlinks / `.` / `..`),
/// falling back to a best-effort absolute path when the target is gone.
fn canonicalize_path(path: &str) -> String {
    std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| {
            let p = PathBuf::from(path);
            if p.is_absolute() {
                p.to_string_lossy().to_string()
            } else {
                std::env::current_dir()
                    .map(|c| c.join(&p).to_string_lossy().to_string())
                    .unwrap_or_else(|_| path.to_string())
            }
        })
}

fn friendly_connect_error(err: &reqwest::Error, port: u16) -> anyhow::Error {
    if err.is_connect() || err.is_timeout() {
        anyhow!("Could not connect to Sebenza server on port {port}. Is it running?")
    } else {
        anyhow!("{err}")
    }
}

// ── Client ──────────────────────────────────────────────────────────────────

pub struct Http {
    http: reqwest::Client,
    port: u16,
    hub: String,
}

impl Http {
    pub fn new(port: u16) -> Self {
        Http {
            http: reqwest::Client::new(),
            port,
            hub: format!("http://localhost:{port}"),
        }
    }

    /// Turn a response into a JSON value, mapping non-2xx into the server's
    /// `{ "error": ... }` message when present.
    async fn read_json(&self, resp: reqwest::Response) -> Result<Value> {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if status.is_success() {
            if body.is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_str(&body).context("invalid JSON from server");
        }
        let msg = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from))
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        Err(anyhow!(msg))
    }

    async fn get(&self, url: &str) -> Result<Value> {
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    async fn post(&self, url: &str, body: Value) -> Result<Value> {
        let resp = self
            .http
            .post(url)
            .json(&body)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    async fn put(&self, url: &str, body: Value) -> Result<Value> {
        let resp = self
            .http
            .put(url)
            .json(&body)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    async fn delete(&self, url: &str) -> Result<Value> {
        let resp = self
            .http
            .delete(url)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    // ── Hub-level (project registry) ─────────────────────────────────────────

    pub async fn fetch_projects(&self) -> Result<Vec<ProjectSummary>> {
        let v = self.get(&format!("{}/api/projects", self.hub)).await?;
        Ok(serde_json::from_value::<ProjectsResponse>(v)?.projects)
    }

    /// Every loaded project and its worktrees. Hub-level, so it spans projects rather
    /// than being scoped to the one the current directory resolves to.
    pub async fn fetch_active_worktrees(&self) -> Result<Vec<ActiveWorktreeProject>> {
        let v = self
            .get(&format!("{}/api/active-worktrees", self.hub))
            .await?;
        Ok(serde_json::from_value::<ActiveWorktreesResponse>(v)?.projects)
    }

    pub async fn add_project(&self, path: &str) -> Result<AddProjectResponse> {
        let v = self
            .post(
                &format!("{}/api/projects", self.hub),
                json!({ "path": path }),
            )
            .await?;
        Ok(serde_json::from_value(v)?)
    }

    pub async fn project_inits(&self) -> Result<Vec<ProjectInit>> {
        let v = self.get(&format!("{}/api/projects/init", self.hub)).await?;
        Ok(serde_json::from_value::<ProjectInitsResponse>(v)?.inits)
    }

    pub async fn remove_project(&self, prefix: &str) -> Result<()> {
        self.delete(&format!("{}/api/projects/{prefix}", self.hub))
            .await?;
        Ok(())
    }

    /// Register `paths` into this server. Returns (migrated, failed).
    pub async fn migrate_projects(
        &self,
        paths: Vec<String>,
    ) -> Result<(Vec<ProjectSummary>, Vec<(String, String)>)> {
        let v = self
            .post(
                &format!("{}/api/projects/migrate", self.hub),
                json!({ "paths": paths }),
            )
            .await?;
        let migrated = v
            .get("migrated")
            .and_then(|m| serde_json::from_value::<Vec<ProjectSummary>>(m.clone()).ok())
            .unwrap_or_default();
        let failed = v
            .get("failed")
            .and_then(|f| f.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| {
                        let path = e.get("path")?.as_str()?.to_string();
                        let error = e
                            .get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        Some((path, error))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok((migrated, failed))
    }

    /// Base URL for the project served at `project_dir`: `http://…/<prefix>`.
    /// Errors when the dir isn't a git repo or isn't a served project.
    pub async fn resolve_project_base(&self, project_dir: &str) -> Result<String> {
        let root = resolve_project_root(project_dir).ok_or_else(|| {
            anyhow!(
                "Not inside a git repository, so Sebenza can't tell which project this \
                 command targets. cd into a project it serves (`sebenza-cli project ls` lists them) \
                 and try again."
            )
        })?;
        let projects = self.fetch_projects().await?;
        let target = canonicalize_path(&root);
        let m = projects
            .into_iter()
            .find(|p| canonicalize_path(&p.path) == target)
            .ok_or_else(|| {
                anyhow!(
                    "This project ({root}) isn't served by Sebenza on port {}. Run \
                     `sebenza-cli project add` or start `sebenza-cli serve` in it first.",
                    self.port
                )
            })?;
        Ok(format!("{}/{}", self.hub, m.prefix))
    }

    // ── Project-scoped worktree operations ───────────────────────────────────

    pub async fn get_project(&self, base: &str) -> Result<ProjectSnapshot> {
        let v = self.get(&format!("{base}/api/project")).await?;
        Ok(serde_json::from_value(v)?)
    }

    /// Returns the list of created branches (primary first).
    pub async fn create_worktree(&self, base: &str, body: Value) -> Result<Vec<String>> {
        let v = self.post(&format!("{base}/api/worktrees"), body).await?;
        let parsed: CreateWorktreeResponse = serde_json::from_value(v)?;
        let mut branches = parsed.branches;
        if !branches.iter().any(|b| b == &parsed.primary_branch) {
            branches.insert(0, parsed.primary_branch);
        }
        Ok(branches)
    }

    pub async fn open_worktree(&self, base: &str, name: &str) -> Result<()> {
        self.open_worktree_body(base, name, json!({})).await
    }

    pub async fn open_worktree_body(&self, base: &str, name: &str, body: Value) -> Result<()> {
        self.post(&format!("{base}/api/worktrees/{name}/open"), body)
            .await?;
        Ok(())
    }

    /// Full worktree list (`GET /api/worktrees`), used by oneshot polling.
    pub async fn fetch_worktrees(&self, base: &str) -> Result<Vec<WorktreeSnapshot>> {
        let v = self.get(&format!("{base}/api/worktrees")).await?;
        Ok(serde_json::from_value::<WorktreeListResponse>(v)?.worktrees)
    }

    /// Create a worktree, returning the primary branch (first element).
    pub async fn create_worktree_primary(&self, base: &str, body: Value) -> Result<String> {
        let branches = self.create_worktree(base, body).await?;
        branches
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("server created no worktree"))
    }

    pub async fn sync_prs(&self, base: &str, name: &str) -> Result<()> {
        self.post(&format!("{base}/api/worktrees/{name}/sync-prs"), json!({}))
            .await?;
        Ok(())
    }

    /// Conversation history messages for a worktree agent.
    pub async fn history(&self, base: &str, name: &str) -> Result<Vec<AgentsUiMessage>> {
        let v = self
            .get(&format!("{base}/api/agents/worktrees/{name}/history"))
            .await?;
        Ok(serde_json::from_value::<ConversationHistoryResponse>(v)?
            .conversation
            .messages)
    }

    pub async fn close_worktree(&self, base: &str, name: &str) -> Result<()> {
        self.post(&format!("{base}/api/worktrees/{name}/close"), json!({}))
            .await?;
        Ok(())
    }

    pub async fn refresh_agent_terminal(&self, base: &str, name: &str) -> Result<()> {
        self.post(
            &format!("{base}/api/worktrees/{name}/agent-terminal/refresh"),
            json!({}),
        )
        .await?;
        Ok(())
    }

    pub async fn set_archived(&self, base: &str, name: &str, archived: bool) -> Result<()> {
        self.put(
            &format!("{base}/api/worktrees/{name}/archive"),
            json!({ "archived": archived }),
        )
        .await?;
        Ok(())
    }

    /// Returns the resulting label (None when cleared).
    pub async fn set_label(
        &self,
        base: &str,
        name: &str,
        label: Option<&str>,
    ) -> Result<Option<String>> {
        let v = self
            .put(
                &format!("{base}/api/worktrees/{name}/label"),
                json!({ "label": label }),
            )
            .await?;
        Ok(v.get("label").and_then(|l| l.as_str()).map(String::from))
    }

    pub async fn remove_worktree(&self, base: &str, name: &str) -> Result<()> {
        self.delete(&format!("{base}/api/worktrees/{name}")).await?;
        Ok(())
    }

    pub async fn merge_worktree(&self, base: &str, name: &str) -> Result<()> {
        self.post(&format!("{base}/api/worktrees/{name}/merge"), json!({}))
            .await?;
        Ok(())
    }

    pub async fn send_prompt(
        &self,
        base: &str,
        name: &str,
        text: &str,
        preamble: Option<&str>,
    ) -> Result<()> {
        let mut body = json!({ "text": text });
        if let Some(pre) = preamble {
            body["preamble"] = json!(pre);
        }
        self.post(&format!("{base}/api/worktrees/{name}/send"), body)
            .await?;
        Ok(())
    }

    /// Returns the created tab (id + label).
    pub async fn create_tab(
        &self,
        base: &str,
        name: &str,
        source_tab_id: Option<&str>,
    ) -> Result<WorktreeTab> {
        let body = fork_body(source_tab_id);
        let v = self
            .post(&format!("{base}/api/worktrees/{name}/tabs"), body)
            .await?;
        Ok(serde_json::from_value::<CreatedTab>(v)?.tab)
    }

    /// Start a fresh session of `agent` as a new tab, rather than forking.
    pub async fn create_agent_tab(
        &self,
        base: &str,
        name: &str,
        agent: &str,
    ) -> Result<WorktreeTab> {
        let v = self
            .post(
                &format!("{base}/api/worktrees/{name}/agent-tabs"),
                json!({ "agent": agent }),
            )
            .await?;
        Ok(serde_json::from_value::<CreatedTab>(v)?.tab)
    }

    pub async fn select_tab(&self, base: &str, name: &str, tab_id: &str) -> Result<()> {
        self.post(
            &format!("{base}/api/worktrees/{name}/tabs/{tab_id}/select"),
            json!({}),
        )
        .await?;
        Ok(())
    }

    pub async fn delete_tab(&self, base: &str, name: &str, tab_id: &str) -> Result<()> {
        self.delete(&format!("{base}/api/worktrees/{name}/tabs/{tab_id}"))
            .await?;
        Ok(())
    }
}

// --- Inbox (hub routes; drafts are global) --------------------------------

/// The self-declared caller marker the server writes into audit records. It
/// is unauthenticated: it says which surface acted, not who.
const CALLER_HEADER: &str = "x-sebenza-caller";

/// Read the control token the server requires on mutating inbox routes. Same
/// file the server generates, so no handshake is needed.
pub(crate) fn control_token() -> Result<String> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    let path = std::path::PathBuf::from(home)
        .join(".config")
        .join("sebenza")
        .join("control-token");
    std::fs::read_to_string(&path)
        .map(|s| s.trim().to_string())
        .map_err(|_| {
            anyhow!(
                "no control token at {}; start the server once to generate it",
                path.display()
            )
        })
}

impl Http {
    /// `POST /api/tracks/{id}/complete` — complete a track of the worktree
    /// `worktree_id` (control token).
    pub async fn complete_track(&self, track_id: &str, worktree_id: &str) -> Result<Value> {
        let resp = self
            .http
            .post(format!(
                "{}/api/tracks/{}/complete",
                self.hub,
                urlencode(track_id)
            ))
            .bearer_auth(control_token()?)
            .json(&json!({ "worktreeId": worktree_id }))
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }
}

impl Http {
    /// `POST /api/tracks/{id}/plan/approve` — approve a track's committed
    /// plan and snapshot its edit boundary (operator token).
    pub async fn approve_track_plan(&self, track_id: &str) -> Result<Value> {
        let resp = self
            .http
            .post(format!(
                "{}/api/tracks/{}/plan/approve",
                self.hub,
                urlencode(track_id)
            ))
            .bearer_auth(crate::login::operator_token()?)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `POST /api/tracks/{id}/signoff` — sign off a track through the
    /// daemon's compare-and-swap gate (operator token).
    pub async fn sign_off_track(&self, track_id: &str) -> Result<Value> {
        let resp = self
            .http
            .post(format!(
                "{}/api/tracks/{}/signoff",
                self.hub,
                urlencode(track_id)
            ))
            .bearer_auth(crate::login::operator_token()?)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `POST /api/findings/{id}/decision` — confirm or reject a finding
    /// the two review runs disagree on (operator token).
    pub async fn decide_finding(&self, finding_id: &str, decision: &str) -> Result<Value> {
        let resp = self
            .http
            .post(format!(
                "{}/api/findings/{}/decision",
                self.hub,
                urlencode(finding_id)
            ))
            .bearer_auth(crate::login::operator_token()?)
            .json(&json!({ "decision": decision }))
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `POST /api/review/tracks/{id}/existing-checks` — report the four
    /// existing sebenza-review checks of the worktree's track (control
    /// token).
    pub async fn record_existing_checks(
        &self,
        track_id: &str,
        worktree_id: &str,
        checks: &[(&str, String)],
    ) -> Result<Value> {
        let checks: Vec<Value> = checks
            .iter()
            .map(|(check, status)| json!({ "check": check, "status": status }))
            .collect();
        let resp = self
            .http
            .post(format!(
                "{}/api/review/tracks/{}/existing-checks",
                self.hub,
                urlencode(track_id)
            ))
            .bearer_auth(control_token()?)
            .json(&json!({ "worktreeId": worktree_id, "checks": checks }))
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `GET <base>/api/review/tracks/{id}` — a track's latest review job.
    pub async fn review_status(&self, base: &str, track_id: &str) -> Result<Value> {
        self.get(&format!("{base}/api/review/tracks/{}", urlencode(track_id)))
            .await
    }

    /// `GET <base>/api/review/tracks/{id}/findings` — a track's findings.
    pub async fn review_findings(&self, base: &str, track_id: &str) -> Result<Value> {
        self.get(&format!(
            "{base}/api/review/tracks/{}/findings",
            urlencode(track_id)
        ))
        .await
    }
}

impl Http {
    /// `POST /api/operator/login` — start a CLI operator login.
    pub async fn operator_login_start(&self, verifier_hash: &str) -> Result<Value> {
        let resp = self
            .http
            .post(format!("{}/api/operator/login", self.hub))
            .bearer_auth(control_token()?)
            .json(&serde_json::json!({ "client": "sebenza-cli", "verifierHash": verifier_hash }))
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `GET /api/operator/login/{id}` — poll it with the verifier.
    pub async fn operator_login_poll(&self, login_id: &str, verifier: &str) -> Result<Value> {
        let resp = self
            .http
            .get(format!("{}/api/operator/login/{login_id}", self.hub))
            .header("x-sebenza-login-verifier", verifier)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }
}

impl Http {
    /// One factory route call: the operator token for operator routes, the
    /// control token otherwise.
    pub async fn factory_call(&self, call: &crate::factory_cli::Call) -> Result<Value> {
        let token = if call.operator {
            crate::login::operator_token()?
        } else {
            control_token()?
        };
        let url = format!("{}{}", self.hub, call.path);
        let req = match call.method {
            "GET" => self.http.get(url),
            "PUT" => self.http.put(url),
            _ => self.http.post(url),
        }
        .bearer_auth(token);
        let req = match &call.body {
            Some(b) => req.json(b),
            None => req,
        };
        let resp = req
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `POST /api/inbox` with a kind.
    pub async fn inbox_create_kind(&self, title: &str, kind: &str) -> Result<Value> {
        let resp = self
            .http
            .post(format!("{}/api/inbox", self.hub))
            .bearer_auth(control_token()?)
            .json(&serde_json::json!({ "title": title, "kind": kind }))
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }
}

/// Where `inbox ls` reads from. `all` sends `includeDropped` as well, the only
/// flag a daemon from before `includeCompleted` knows.
fn inbox_list_url(hub: &str, search: Option<&str>, all: bool) -> String {
    let mut url = format!("{hub}/api/inbox?includeCompleted={all}&includeDropped={all}");
    if let Some(s) = search {
        url.push_str(&format!("&search={}", urlencode(s)));
    }
    url
}

impl Http {
    /// `GET /api/inbox`: active items, or every item with `all`.
    pub async fn inbox_list(&self, search: Option<&str>, all: bool) -> Result<Value> {
        self.get(&inbox_list_url(&self.hub, search, all)).await
    }

    /// `GET /api/inbox/{id}`
    pub async fn inbox_get(&self, id: &str) -> Result<Value> {
        self.get(&format!("{}/api/inbox/{id}", self.hub)).await
    }

    /// `GET /api/inbox/{id}/notes`
    pub async fn inbox_notes(&self, id: &str) -> Result<Value> {
        self.get(&format!("{}/api/inbox/{id}/notes", self.hub))
            .await
    }

    /// `GET /api/inbox/{id}/graph`
    pub async fn inbox_graph(&self, id: &str) -> Result<Value> {
        self.get(&format!("{}/api/inbox/{id}/graph", self.hub))
            .await
    }

    /// `POST /api/inbox`
    pub async fn inbox_create(&self, title: &str) -> Result<Value> {
        let resp = self
            .http
            .post(format!("{}/api/inbox", self.hub))
            .bearer_auth(control_token()?)
            .json(&serde_json::json!({ "title": title }))
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `PUT /api/inbox/{id}/body`
    pub async fn inbox_save_body(
        &self,
        id: &str,
        expected_hash: &str,
        body: &str,
    ) -> Result<Value> {
        let resp = self
            .http
            .put(format!("{}/api/inbox/{id}/body", self.hub))
            .bearer_auth(control_token()?)
            .json(&serde_json::json!({ "expectedHash": expected_hash, "body": body }))
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `PATCH /api/inbox/{id}` — rename, (un)link a project, or drop.
    pub async fn inbox_patch(&self, id: &str, patch: Value) -> Result<Value> {
        let resp = self
            .http
            .patch(format!("{}/api/inbox/{id}", self.hub))
            .bearer_auth(control_token()?)
            .json(&patch)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `DELETE /api/inbox/{id}` — `confirmed` is required for a promoted draft.
    pub async fn inbox_delete(&self, id: &str, confirmed: bool) -> Result<Value> {
        let resp = self
            .http
            .delete(format!("{}/api/inbox/{id}?confirmed={confirmed}", self.hub))
            .bearer_auth(control_token()?)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }
}

impl Http {
    /// `POST /api/inbox/{id}/convert` — returns the job id.
    pub async fn inbox_convert(&self, id: &str, targets: Value) -> Result<Value> {
        let resp = self
            .http
            .post(format!("{}/api/inbox/{id}/convert", self.hub))
            .bearer_auth(control_token()?)
            .json(&serde_json::json!({ "targets": targets }))
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `POST /api/inbox/{id}/convert/instructions` — waits for the agent.
    pub async fn inbox_convert_instructions(&self, id: &str, targets: Value) -> Result<Value> {
        let url = format!("{}/api/inbox/{id}/convert/instructions", self.hub);
        self.inbox_decision(url, serde_json::json!({ "targets": targets }))
            .await
    }

    /// `PATCH /api/inbox/{id}/priority` — `{"priority": null}` clears.
    pub async fn inbox_set_priority(&self, id: &str, body: Value) -> Result<Value> {
        let resp = self
            .http
            .patch(format!("{}/api/inbox/{id}/priority", self.hub))
            .bearer_auth(control_token()?)
            .header(CALLER_HEADER, "cli")
            .json(&body)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `GET /api/inbox/{id}/comments`
    pub async fn inbox_comments(&self, id: &str) -> Result<Value> {
        self.get(&format!("{}/api/inbox/{id}/comments", self.hub))
            .await
    }

    /// `POST /api/inbox/{id}/comments`
    pub async fn inbox_post_comment(&self, id: &str, body: Value) -> Result<Value> {
        let resp = self
            .http
            .post(format!("{}/api/inbox/{id}/comments", self.hub))
            .bearer_auth(control_token()?)
            .header(CALLER_HEADER, "cli")
            .json(&body)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `GET /api/inbox/{id}/requests`
    pub async fn inbox_requests(&self, id: &str) -> Result<Value> {
        self.get(&format!("{}/api/inbox/{id}/requests", self.hub))
            .await
    }

    /// `GET /api/inbox/{id}/requests?filter=…`
    pub async fn inbox_requests_filtered(&self, id: &str, filter: Option<&str>) -> Result<Value> {
        match filter {
            Some(f) => {
                self.get(&format!("{}/api/inbox/{id}/requests?filter={f}", self.hub))
                    .await
            }
            None => self.inbox_requests(id).await,
        }
    }

    /// `GET /api/inbox/{id}/requests/{rid}/history`
    pub async fn inbox_request_history(&self, id: &str, rid: &str) -> Result<Value> {
        self.get(&format!(
            "{}/api/inbox/{id}/requests/{rid}/history",
            self.hub
        ))
        .await
    }

    /// `POST /api/inbox/{id}/requests/{rid}/{action}` on an operator-only
    /// route (dismiss, archive, notice/retry): the cached `sebenza-cli login`
    /// operator token, never the shared control token.
    pub async fn inbox_operator_decision(
        &self,
        id: &str,
        rid: &str,
        action: &str,
    ) -> Result<Value> {
        let resp = self
            .http
            .post(format!(
                "{}/api/inbox/{id}/requests/{rid}/{action}",
                self.hub
            ))
            .bearer_auth(crate::login::operator_token()?)
            .json(&serde_json::json!({}))
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `POST` to a request decision route with the token and the CLI marker.
    async fn inbox_decision(&self, url: String, body: Value) -> Result<Value> {
        let resp = self
            .http
            .post(url)
            .bearer_auth(control_token()?)
            .header(CALLER_HEADER, "cli")
            .json(&body)
            .send()
            .await
            .map_err(|e| friendly_connect_error(&e, self.port))?;
        self.read_json(resp).await
    }

    /// `POST /api/inbox/{id}/requests/{rid}/confirm`
    pub async fn inbox_confirm(&self, id: &str, rid: &str, body: Value) -> Result<Value> {
        let url = format!("{}/api/inbox/{id}/requests/{rid}/confirm", self.hub);
        self.inbox_decision(url, body).await
    }

    /// `POST /api/inbox/{id}/requests/{rid}/reject`
    pub async fn inbox_reject(&self, id: &str, rid: &str, reason: &str) -> Result<Value> {
        let url = format!("{}/api/inbox/{id}/requests/{rid}/reject", self.hub);
        self.inbox_decision(url, serde_json::json!({ "reason": reason }))
            .await
    }

    /// `POST /api/inbox/{id}/requests/{rid}/redeliver`
    pub async fn inbox_redeliver(&self, id: &str, rid: &str) -> Result<Value> {
        let url = format!("{}/api/inbox/{id}/requests/{rid}/redeliver", self.hub);
        self.inbox_decision(url, serde_json::json!({})).await
    }

    /// `POST /api/inbox/{id}/requests/{rid}/retry-triage`
    pub async fn inbox_retry_triage(&self, id: &str, rid: &str) -> Result<Value> {
        let url = format!("{}/api/inbox/{id}/requests/{rid}/retry-triage", self.hub);
        self.inbox_decision(url, serde_json::json!({})).await
    }

    /// `POST /api/inbox/{id}/comments/{eventId}/redact`
    pub async fn inbox_redact(&self, id: &str, event_id: &str) -> Result<Value> {
        let url = format!("{}/api/inbox/{id}/comments/{event_id}/redact", self.hub);
        self.inbox_decision(url, serde_json::json!({})).await
    }

    /// `GET /api/inbox/{id}/agent/jobs/{jobId}`
    pub async fn inbox_agent_job(&self, id: &str, job_id: &str) -> Result<Value> {
        self.get(&format!("{}/api/inbox/{id}/agent/jobs/{job_id}", self.hub))
            .await
    }

    /// `POST /api/inbox/{id}/agent/draft-help` — returns the job id.
    pub async fn inbox_draft_help(&self, id: &str, instruction: Option<&str>) -> Result<Value> {
        let url = format!("{}/api/inbox/{id}/agent/draft-help", self.hub);
        let body = match instruction {
            Some(i) => serde_json::json!({ "instruction": i }),
            None => serde_json::json!({}),
        };
        self.inbox_decision(url, body).await
    }

    /// `GET /api/inbox/jobs/{id}` — the CLI polls rather than holding a socket.
    pub async fn inbox_job(&self, job_id: &str) -> Result<Value> {
        self.get(&format!("{}/api/inbox/jobs/{job_id}", self.hub))
            .await
    }
}

// --- Note routes (diagram commands) ----------------------------------------

/// A non-2xx answer from the daemon, kept whole so a command can show its
/// `code`, `reasons` and other details, not just the message.
#[derive(Debug)]
pub struct ApiFailure {
    /// The HTTP status.
    pub status: u16,
    /// The `{error, code, ...}` body, or `Null` when it was not JSON.
    pub body: Value,
}

impl ApiFailure {
    /// The machine code (`schema_invalid`, `operator_required`, ...), if any.
    pub fn code(&self) -> Option<&str> {
        self.body.get("code").and_then(Value::as_str)
    }
}

impl std::fmt::Display for ApiFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.body.get("error").and_then(Value::as_str) {
            Some(msg) => f.write_str(msg),
            None => write!(f, "HTTP {}", self.status),
        }
    }
}

impl std::error::Error for ApiFailure {}

/// The answer to a request for `feature`; see [`Http::newer_request`].
async fn read_newer(feature: &str, resp: reqwest::Response) -> Result<Value> {
    let status = resp.status();
    if status == reqwest::StatusCode::NO_CONTENT {
        return Ok(Value::Null);
    }
    let text = resp.text().await?;
    let reply = serde_json::from_str(&text).ok().filter(Value::is_object);
    let unknown_route = status.is_success() || matches!(status.as_u16(), 404 | 405);
    match reply {
        Some(body) if status.is_success() => Ok(body),
        None if unknown_route => Err(anyhow!(
            "unsupported: this daemon has no {feature}; update it and restart it"
        )),
        reply => Err(ApiFailure {
            status: status.as_u16(),
            body: reply.unwrap_or(Value::Null),
        }
        .into()),
    }
}

// --- Component library routes ----------------------------------------------

const LIBRARY_PATH: &str = "/api/diagram-library";

impl Http {
    /// Send one component-library request.
    async fn library_request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
    ) -> Result<Value> {
        self.newer_request("diagram library", method, path, body, token)
            .await
    }

    /// Send a request for `feature`, which an older daemon may lack. Such a
    /// daemon answers with the dashboard's HTML, usually as a 200, so a
    /// success or a missing route that is not JSON means "unsupported".
    async fn newer_request(
        &self,
        feature: &str,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
    ) -> Result<Value> {
        let resp = self.send_api(method, path, body, token).await?;
        read_newer(feature, resp).await
    }

    /// `GET /api/diagram-library` — `{entries, unreadable}`.
    pub async fn library_list(&self) -> Result<Value> {
        self.library_request(reqwest::Method::GET, LIBRARY_PATH, None, None)
            .await
    }

    /// `GET /api/diagram-library/{id}` — one component.
    pub async fn library_get(&self, id: &str) -> Result<Value> {
        let path = format!("{LIBRARY_PATH}/{}", urlencode(id));
        self.library_request(reqwest::Method::GET, &path, None, None)
            .await
    }

    /// `POST /api/diagram-library`, or `PUT …/{id}` over an existing
    /// component (operator token).
    pub async fn library_save(&self, id: Option<&str>, body: &Value, token: &str) -> Result<Value> {
        let (method, path) = match id {
            Some(id) => (
                reqwest::Method::PUT,
                format!("{LIBRARY_PATH}/{}", urlencode(id)),
            ),
            None => (reqwest::Method::POST, LIBRARY_PATH.to_string()),
        };
        self.library_request(method, &path, Some(body), Some(token))
            .await
    }

    /// `DELETE /api/diagram-library/{id}?expectedRevision=` (operator token).
    pub async fn library_delete(&self, id: &str, revision: &str, token: &str) -> Result<()> {
        let path = format!(
            "{LIBRARY_PATH}/{}?expectedRevision={}",
            urlencode(id),
            urlencode(revision)
        );
        self.library_request(reqwest::Method::DELETE, &path, None, Some(token))
            .await
            .map(|_| ())
    }
}

// --- Shared diagram routes --------------------------------------------------

const DIAGRAMS_PATH: &str = "/api/diagrams";

impl Http {
    async fn diagrams_request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
    ) -> Result<Value> {
        self.newer_request("shared diagrams", method, path, body, token)
            .await
    }

    /// `GET /api/diagrams` — `{entries, unreadable}`, without bodies.
    pub async fn shared_diagrams(&self) -> Result<Value> {
        self.diagrams_request(reqwest::Method::GET, DIAGRAMS_PATH, None, None)
            .await
    }

    /// `GET /api/diagrams/{id}` — one diagram with its body.
    pub async fn shared_diagram(&self, id: &str) -> Result<Value> {
        let path = format!("{DIAGRAMS_PATH}/{}", urlencode(id));
        self.diagrams_request(reqwest::Method::GET, &path, None, None)
            .await
    }

    /// `POST /api/diagrams`, or `PUT …/{id}` over an existing diagram
    /// (operator token).
    pub async fn shared_diagram_save(
        &self,
        id: Option<&str>,
        body: &Value,
        token: &str,
    ) -> Result<Value> {
        let (method, path) = match id {
            Some(id) => (
                reqwest::Method::PUT,
                format!("{DIAGRAMS_PATH}/{}", urlencode(id)),
            ),
            None => (reqwest::Method::POST, DIAGRAMS_PATH.to_string()),
        };
        self.diagrams_request(method, &path, Some(body), Some(token))
            .await
    }

    /// `DELETE /api/diagrams/{id}?expectedRevision=` (operator token).
    pub async fn shared_diagram_delete(&self, id: &str, revision: &str, token: &str) -> Result<()> {
        let path = format!(
            "{DIAGRAMS_PATH}/{}?expectedRevision={}",
            urlencode(id),
            urlencode(revision)
        );
        self.diagrams_request(reqwest::Method::DELETE, &path, None, Some(token))
            .await
            .map(|_| ())
    }
}

// --- Remote diagram routes --------------------------------------------------

const REMOTE_PATH: &str = "/api/remote-diagrams";
/// Carries the lock token; never a URL, which ends up in logs.
const LOCK_TOKEN_HEADER: &str = "x-sebenza-lock-token";
/// Names the bucket the user was shown, so that nothing goes to another.
const REMOTE_SPACE_HEADER: &str = "x-sebenza-remote-space";

/// The operator token of a remote change, with the lock token when one is
/// held.
#[derive(Clone, Copy)]
pub struct RemoteAuth<'a> {
    pub operator: &'a str,
    pub lock: Option<&'a str>,
}

impl Http {
    async fn remote_request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
        header: Option<(&str, &str)>,
    ) -> Result<Value> {
        let path = format!("{REMOTE_PATH}{path}");
        let mut call = self.api_call(method, &path, body, token);
        if let Some((name, value)) = header {
            call = call.header(name, value);
        }
        read_newer("remote diagrams", self.send(call).await?).await
    }

    /// A change that sends the lock token, if there is one.
    async fn remote_change(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        auth: RemoteAuth<'_>,
    ) -> Result<Value> {
        let lock = auth.lock.map(|token| (LOCK_TOKEN_HEADER, token));
        self.remote_request(method, path, body, Some(auth.operator), lock)
            .await
    }

    /// `GET /api/remote-diagrams/status`.
    pub async fn remote_status(&self) -> Result<Value> {
        self.remote_request(reqwest::Method::GET, "/status", None, None, None)
            .await
    }

    /// `GET /api/remote-diagrams` — `{entries, unreadable, truncated}`.
    pub async fn remote_diagrams(&self) -> Result<Value> {
        self.remote_request(reqwest::Method::GET, "", None, None, None)
            .await
    }

    /// `GET /api/remote-diagrams/{id}` — one diagram with its body and lock.
    pub async fn remote_diagram(&self, id: &str) -> Result<Value> {
        let path = format!("/{}", urlencode(id));
        self.remote_request(reqwest::Method::GET, &path, None, None, None)
            .await
    }

    /// `POST /api/remote-diagrams` into `space` (operator token).
    pub async fn remote_create(&self, body: &Value, space: &str, token: &str) -> Result<Value> {
        let space = Some((REMOTE_SPACE_HEADER, space));
        self.remote_request(reqwest::Method::POST, "", Some(body), Some(token), space)
            .await
    }

    /// `POST /api/remote-diagrams/copies` into `space` (operator token).
    pub async fn remote_copy(&self, body: &Value, space: &str, token: &str) -> Result<Value> {
        let (method, space) = (reqwest::Method::POST, Some((REMOTE_SPACE_HEADER, space)));
        self.remote_request(method, "/copies", Some(body), Some(token), space)
            .await
    }

    /// `PUT /api/remote-diagrams/{id}`; it never creates one.
    pub async fn remote_update(
        &self,
        id: &str,
        body: &Value,
        auth: RemoteAuth<'_>,
    ) -> Result<Value> {
        let path = format!("/{}", urlencode(id));
        self.remote_change(reqwest::Method::PUT, &path, Some(body), auth)
            .await
    }

    /// `DELETE /api/remote-diagrams/{id}?expectedRevision=` — `{result}`.
    pub async fn remote_delete(
        &self,
        id: &str,
        revision: &str,
        auth: RemoteAuth<'_>,
    ) -> Result<Value> {
        let (id, revision) = (urlencode(id), urlencode(revision));
        let path = format!("/{id}?expectedRevision={revision}");
        self.remote_change(reqwest::Method::DELETE, &path, None, auth)
            .await
    }

    /// `POST /api/remote-diagrams/{id}/lock` — `{lockId, token}`.
    pub async fn remote_lock(&self, id: &str, auth: RemoteAuth<'_>) -> Result<Value> {
        let path = format!("/{}/lock", urlencode(id));
        self.remote_change(reqwest::Method::POST, &path, None, auth)
            .await
    }

    /// `DELETE /api/remote-diagrams/{id}/lock`.
    pub async fn remote_release(&self, id: &str, auth: RemoteAuth<'_>) -> Result<()> {
        let path = format!("/{}/lock", urlencode(id));
        self.remote_change(reqwest::Method::DELETE, &path, None, auth)
            .await
            .map(|_| ())
    }

    /// `POST /api/remote-diagrams/{id}/force-unlock` of the `shown` lock.
    pub async fn remote_force_unlock(
        &self,
        id: &str,
        shown: &Value,
        auth: RemoteAuth<'_>,
    ) -> Result<()> {
        let path = format!("/{}/force-unlock", urlencode(id));
        self.remote_change(reqwest::Method::POST, &path, Some(shown), auth)
            .await
            .map(|_| ())
    }
}

const CHAT_PATH: &str = "/api/diagram-chat";

impl Http {
    /// `GET /api/diagram-chat`: the diagram helper's conversation (operator token).
    pub async fn diagram_chat(&self, token: &str) -> Result<Value> {
        self.newer_request(
            "the diagram helper",
            reqwest::Method::GET,
            CHAT_PATH,
            None,
            Some(token),
        )
        .await
    }

    /// `POST /api/diagram-chat/messages`: `{messageId}` (operator token).
    pub async fn diagram_chat_say(&self, body: &Value, token: &str) -> Result<Value> {
        let path = format!("{CHAT_PATH}/messages");
        self.newer_request(
            "the diagram helper",
            reqwest::Method::POST,
            &path,
            Some(body),
            Some(token),
        )
        .await
    }
}

impl Http {
    /// Like `read_json`, but a refusal keeps its whole body as [`ApiFailure`].
    async fn read_api(&self, resp: reqwest::Response) -> Result<Value> {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let body = serde_json::from_str(&body).unwrap_or(Value::Null);
            return Err(ApiFailure {
                status: status.as_u16(),
                body,
            }
            .into());
        }
        if body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&body).context("invalid JSON from server")
    }

    /// Send one note-route request, with the bearer token when given and
    /// the CLI caller marker on writes.
    async fn note_request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
    ) -> Result<Value> {
        let resp = self.send_api(method, path, body, token).await?;
        self.read_api(resp).await
    }

    /// Send one JSON API request; see [`Self::note_request`].
    async fn send_api(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
    ) -> Result<reqwest::Response> {
        self.send(self.api_call(method, path, body, token)).await
    }

    fn api_call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        token: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let mut req = self
            .http
            .request(method.clone(), format!("{}{path}", self.hub));
        if let Some(token) = token {
            req = req.bearer_auth(token);
        }
        if method != reqwest::Method::GET {
            req = req.header(CALLER_HEADER, "cli");
        }
        if let Some(body) = body {
            req = req.json(body);
        }
        req
    }

    async fn send(&self, call: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let sent = call.send().await;
        sent.map_err(|e| friendly_connect_error(&e, self.port))
    }

    /// `GET /api/inbox/{id}/notes` — the notes and list hash.
    pub async fn note_list(&self, id: &str) -> Result<Value> {
        let path = format!("/api/inbox/{}/notes", urlencode(id));
        self.note_request(reqwest::Method::GET, &path, None, None)
            .await
    }

    /// `POST /api/inbox/{id}/notes/diagram/validate` — the dry run; `body`
    /// is exactly `{xml, replaces_note_id?}` (control token).
    pub async fn diagram_validate(&self, id: &str, body: &Value, token: &str) -> Result<Value> {
        let path = format!("/api/inbox/{}/notes/diagram/validate", urlencode(id));
        self.note_request(reqwest::Method::POST, &path, Some(body), Some(token))
            .await
    }

    /// `POST /api/inbox/{id}/notes` — add a note.
    pub async fn note_add(&self, id: &str, body: &Value, token: &str) -> Result<Value> {
        let path = format!("/api/inbox/{}/notes", urlencode(id));
        self.note_request(reqwest::Method::POST, &path, Some(body), Some(token))
            .await
    }

    /// `PUT /api/inbox/{id}/notes/{nid}` — replace a note.
    pub async fn note_update(
        &self,
        id: &str,
        nid: &str,
        body: &Value,
        token: &str,
    ) -> Result<Value> {
        let path = format!("/api/inbox/{}/notes/{}", urlencode(id), urlencode(nid));
        self.note_request(reqwest::Method::PUT, &path, Some(body), Some(token))
            .await
    }

    /// `GET /api/inbox/{id}/notes/{nid}/versions[?generation=g]` — version
    /// metadata, as the API returns it (the daemon requires the operator
    /// token).
    pub async fn note_versions(
        &self,
        id: &str,
        nid: &str,
        generation: Option<u32>,
        token: &str,
    ) -> Result<Value> {
        let path = format!(
            "/api/inbox/{}/notes/{}/versions{}",
            urlencode(id),
            urlencode(nid),
            generation_query(generation)
        );
        self.note_request(reqwest::Method::GET, &path, None, Some(token))
            .await
    }

    /// `GET /api/inbox/{id}/notes/{nid}/versions/{n}[?generation=g]` — one
    /// earlier body (the daemon requires the operator token).
    pub async fn note_version(
        &self,
        id: &str,
        nid: &str,
        n: u32,
        generation: Option<u32>,
        token: &str,
    ) -> Result<Value> {
        let path = format!(
            "/api/inbox/{}/notes/{}/versions/{n}{}",
            urlencode(id),
            urlencode(nid),
            generation_query(generation)
        );
        self.note_request(reqwest::Method::GET, &path, None, Some(token))
            .await
    }
}

fn generation_query(generation: Option<u32>) -> String {
    generation
        .map(|g| format!("?generation={g}"))
        .unwrap_or_default()
}

/// Minimal percent-encoding for a query value.
fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// Without a tab the server forks the root, whatever its agent.
fn fork_body(source_tab_id: Option<&str>) -> Value {
    match source_tab_id {
        Some(id) => json!({ "sourceTabId": id }),
        None => json!({}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // TS-28, TS-34
    #[test]
    fn a_fork_names_its_source_only_when_one_is_given() {
        assert_eq!(fork_body(None), json!({}));
        assert_eq!(
            fork_body(Some("agent-1")),
            json!({"sourceTabId": "agent-1"})
        );
    }

    // TS-16 (inbox_completed_filter): `--all` sends both flags.
    #[test]
    fn inbox_ls_asks_for_completed_items_only_with_all() {
        assert_eq!(
            inbox_list_url("http://h", None, false),
            "http://h/api/inbox?includeCompleted=false&includeDropped=false"
        );
        assert_eq!(
            inbox_list_url("http://h", Some("a b"), true),
            format!(
                "http://h/api/inbox?includeCompleted=true&includeDropped=true&search={}",
                urlencode("a b")
            )
        );
    }
}
