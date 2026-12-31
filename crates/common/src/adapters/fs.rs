use crate::domain::model::{
    FileRevision, OPEN_SESSIONS_STATE_VERSION, OpenSessionsState, PrEntry, ROOT_TAB_ID,
    WORKTREE_ARCHIVE_STATE_VERSION, WorktreeArchiveState, WorktreeMeta, WorktreeStoragePaths,
    WorktreeTab, WorktreeTabKind,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub fn get_worktree_storage_paths(git_dir: &str) -> WorktreeStoragePaths {
    let sebenza_dir = Path::new(git_dir).join(".ai").join("sebenza");
    let join = |name: &str| sebenza_dir.join(name).to_string_lossy().to_string();
    WorktreeStoragePaths {
        git_dir: git_dir.to_string(),
        sebenza_dir: sebenza_dir.to_string_lossy().to_string(),
        meta_path: join("meta.json"),
        runtime_env_path: join("runtime.env"),
        control_env_path: join("control.env"),
        prs_path: join("prs.json"),
    }
}

/// Read and normalize a worktree's `meta.json`. Best-effort: returns `None` when
/// the file is missing or unparseable (worktree treated as unmanaged).
pub fn read_worktree_meta(git_dir: &str) -> Option<WorktreeMeta> {
    let paths = get_worktree_storage_paths(git_dir);
    let content = fs::read_to_string(&paths.meta_path).ok()?;
    let meta: WorktreeMeta = serde_json::from_str(&content).ok()?;
    Some(normalize_worktree_meta(meta))
}

/// The root tab's label: the work agent, or the main checkout's login shell.
pub fn root_tab_label(agent: &str) -> &'static str {
    if agent == crate::domain::model::MAIN_REPO_AGENT_SENTINEL {
        "Terminal"
    } else {
        crate::domain::model::ROOT_TAB_LABEL
    }
}

/// Backfill a single root tab for worktrees created before tabs existed, stamp
/// the owning agent onto agent-bearing tabs written before that field existed,
/// and normalize an empty/whitespace label to `None`.
fn normalize_worktree_meta(mut meta: WorktreeMeta) -> WorktreeMeta {
    if let Some(label) = meta.label.take() {
        let trimmed = label.trim();
        if !trimmed.is_empty() {
            meta.label = Some(trimmed.to_string());
        }
    }

    let has_tabs = meta.tabs.as_ref().map(|t| !t.is_empty()).unwrap_or(false);
    if !has_tabs {
        let session_id = meta
            .conversation
            .as_ref()
            .map(|c| c.conversation_session_id().to_string());
        let root_tab = WorktreeTab {
            tab_id: ROOT_TAB_ID.to_string(),
            kind: WorktreeTabKind::Root,
            label: root_tab_label(&meta.agent).to_string(),
            seq: None,
            session_id,
            pane_id: None,
            agent: Some(meta.agent.clone()),
            created_at: meta.created_at.clone(),
        };
        meta.tabs = Some(vec![root_tab]);
        meta.active_tab_id = Some(ROOT_TAB_ID.to_string());
        if meta.fork_counter.is_none() {
            meta.fork_counter = Some(0);
        }
    }

    // Root and fork tabs always run the worktree's own agent, so a missing
    // `agent` on an existing tab is a pre-field file, not an absence. Stamping it
    // here means the restore path never has to guess which agent a tab belongs
    // to. Shell tabs run no agent and are deliberately left as `None`.
    if let Some(tabs) = meta.tabs.take() {
        let agent = meta.agent.clone();
        meta.tabs = Some(
            tabs.into_iter()
                .map(|mut tab| {
                    // Pre-pairing metas called the root tab "Root".
                    if tab.kind == WorktreeTabKind::Root && tab.label == "Root" {
                        tab.label = root_tab_label(&agent).to_string();
                    }
                    if tab.agent.is_none() && tab.kind != WorktreeTabKind::Shell {
                        tab.agent = Some(agent.clone());
                    }
                    tab
                })
                .collect(),
        );
    }

    meta
}

/// Read a worktree's `prs.json`. Returns `[]` on any failure (missing/corrupt).
pub fn read_worktree_prs(git_dir: &str) -> Vec<PrEntry> {
    let paths = get_worktree_storage_paths(git_dir);
    let Ok(content) = fs::read_to_string(&paths.prs_path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<PrEntry>>(&content).unwrap_or_default()
}

/// Build the runtime env map used to expand service URL templates. Mirrors
/// `buildRuntimeEnvMap`: dotenv < startupEnvValues < allocatedPorts < extra < SEBENZA_*.
pub fn build_runtime_env_map(
    meta: &WorktreeMeta,
    extra_env: &HashMap<String, String>,
    dotenv_values: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut env: HashMap<String, String> = HashMap::new();
    env.extend(dotenv_values.iter().map(|(k, v)| (k.clone(), v.clone())));
    env.extend(
        meta.startup_env_values
            .iter()
            .map(|(k, v)| (k.clone(), v.clone())),
    );
    for (k, v) in &meta.allocated_ports {
        env.insert(k.clone(), v.to_string());
    }
    env.extend(extra_env.iter().map(|(k, v)| (k.clone(), v.clone())));
    env.insert("SEBENZA_WORKTREE_ID".to_string(), meta.worktree_id.clone());
    env.insert("SEBENZA_BRANCH".to_string(), meta.branch.clone());
    env.insert("SEBENZA_PROFILE".to_string(), meta.profile.clone());
    env.insert("SEBENZA_AGENT".to_string(), meta.agent.clone());
    env.insert("SEBENZA_RUNTIME".to_string(), meta.runtime.clone());
    env
}

/// Parse a `.env`-style file into a key/value map (mirrors `parseDotenv`):
/// skips comment lines, honors an optional `export` prefix, and strips matching
/// surrounding quotes.
pub fn parse_dotenv(content: &str) -> HashMap<String, String> {
    let mut env = HashMap::new();
    for line in content.split('\n') {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let Some((key, raw_value)) = parse_dotenv_line(line) else {
            continue;
        };
        let value = if raw_value.len() >= 2
            && ((raw_value.starts_with('"') && raw_value.ends_with('"'))
                || (raw_value.starts_with('\'') && raw_value.ends_with('\'')))
        {
            raw_value[1..raw_value.len() - 1].to_string()
        } else {
            raw_value.trim_end().to_string()
        };
        env.insert(key, value);
    }
    env
}

/// Match `^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)` → (key, rest).
fn parse_dotenv_line(line: &str) -> Option<(String, &str)> {
    let rest = line.trim_start();
    let rest = rest
        .strip_prefix("export ")
        .map(str::trim_start)
        .unwrap_or(rest);
    let mut chars = rest.char_indices();
    let (_, first) = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let mut end = rest.len();
    for (idx, ch) in rest.char_indices().skip(1) {
        if !(ch.is_ascii_alphanumeric() || ch == '_') {
            end = idx;
            break;
        }
    }
    let key = &rest[..end];
    let after = rest[end..].trim_start();
    let value = after.strip_prefix('=')?.trim_start();
    Some((key.to_string(), value))
}

/// Load a worktree's `.env.local`, or an empty map if absent/unreadable.
pub fn load_dotenv_local(worktree_path: &str) -> HashMap<String, String> {
    match fs::read_to_string(Path::new(worktree_path).join(".env.local")) {
        Ok(content) => parse_dotenv(&content),
        Err(_) => HashMap::new(),
    }
}

/// Why a track file read failed, so callers can pick the right HTTP status.
#[derive(Debug)]
pub enum TrackFileError {
    /// The requested path escaped the Sebenza workspace directory.
    Traversal,
    /// No Sebenza workspace directory, or the file is absent.
    NotFound,
    /// A write was refused: only existing markdown docs may be edited.
    NotEditable,
    /// A write's expected hash no longer matches the file on disk.
    Conflict { actual: String },
    /// The write itself failed.
    Io(String),
}

/// Resolve the Sebenza workspace directory for a worktree: `<worktree>/.ai/sebenza`,
/// the layout written by the `sebenza` Claude Code plugin (`sebenza-setup`). `None`
/// when the worktree has no workspace.
///
/// Not to be confused with [`get_worktree_storage_paths`], which uses
/// `<git_dir>/.ai/sebenza` — the same suffix under a *different* root (`.git/` or
/// `.git/worktrees/<name>/`) for this app's own runtime state. The two never collide.
pub fn resolve_tracks_dir(worktree_path: &str) -> Option<PathBuf> {
    let dir = Path::new(worktree_path).join(".ai").join("sebenza");
    dir.is_dir().then_some(dir)
}

/// Read `<worktree>/.ai/sebenza/tracks.json` (`sebenza-tracks-v1`) as parsed JSON.
/// `None` when there is no workspace, the file is absent, or it doesn't parse.
///
/// Each track gains response-only document paths for the files that are
/// actually readable beside its other docs: `test_plan_path` and
/// `architecture_paths`. `tracks.json` on disk is not rewritten.
pub fn read_tracks(worktree_path: &str) -> Option<serde_json::Value> {
    let dir = resolve_tracks_dir(worktree_path)?;
    let content = fs::read_to_string(dir.join("tracks.json")).ok()?;
    let mut value: serde_json::Value = serde_json::from_str(&content).ok()?;
    annotate_track_doc_paths(&dir, &mut value);
    Some(value)
}

/// The split architecture docs a design may produce, keyed by the domain the
/// viewer labels them with. Order is the order the viewer shows them in.
pub const ARCHITECTURE_DOCS: [(&str, &str); 5] = [
    ("business", "business-architecture.md"),
    ("application", "application-architecture.md"),
    ("data", "data-architecture.md"),
    ("security", "security-architecture.md"),
    ("technical", "technical-architecture.md"),
];

/// Set the response-only document paths on every track: `test_plan_path` and
/// `architecture_paths` (`{ <domain>: <path> }`). Only files that resolve
/// inside the workspace and exist are reported; a recorded path that does not
/// resolve is dropped, so the board never offers a missing or escaping file.
pub(crate) fn annotate_track_doc_paths(workspace: &Path, tracks: &mut serde_json::Value) {
    let Some(list) = tracks.get_mut("tracks").and_then(|v| v.as_array_mut()) else {
        return;
    };
    for track in list {
        let Some(obj) = track.as_object_mut() else {
            continue;
        };
        let recorded = |obj: &serde_json::Map<String, serde_json::Value>| {
            obj.get("test_plan_path")
                .and_then(|v| v.as_str())
                .map(str::to_string)
        };
        let test_plan = first_readable(workspace, obj, recorded(obj), "test-plan.md");
        set_or_remove(
            obj,
            "test_plan_path",
            test_plan.map(serde_json::Value::String),
        );

        let mut arch = serde_json::Map::new();
        for (domain, file) in ARCHITECTURE_DOCS {
            let recorded = obj
                .get("architecture_paths")
                .and_then(|v| v.get(domain))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if let Some(path) = first_readable(workspace, obj, recorded, file) {
                arch.insert(domain.to_string(), serde_json::Value::String(path));
            }
        }
        let arch = (!arch.is_empty()).then_some(serde_json::Value::Object(arch));
        set_or_remove(obj, "architecture_paths", arch);
    }
}

fn set_or_remove(
    obj: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    value: Option<serde_json::Value>,
) {
    match value {
        Some(v) => {
            obj.insert(key.to_string(), v);
        }
        None => {
            obj.remove(key);
        }
    }
}

/// The first readable candidate for `file_name`: an explicit recorded path,
/// then the sibling of `spec_path` / `design_path` / `plan_path`, then
/// `./tracks/<track_id>/<file_name>`.
fn first_readable(
    workspace: &Path,
    track: &serde_json::Map<String, serde_json::Value>,
    recorded: Option<String>,
    file_name: &str,
) -> Option<String> {
    doc_candidates(track, recorded, file_name)
        .into_iter()
        .find(|path| track_file_is_file(workspace, path))
}

fn doc_candidates(
    track: &serde_json::Map<String, serde_json::Value>,
    recorded: Option<String>,
    file_name: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(path) = recorded {
        push_candidate(&mut out, &path);
    }
    for key in ["spec_path", "design_path", "plan_path"] {
        let sibling = track
            .get(key)
            .and_then(|v| v.as_str())
            .and_then(|anchor| doc_sibling(anchor, file_name));
        if let Some(sibling) = sibling {
            push_candidate(&mut out, &sibling);
        }
    }
    let conventional = track
        .get("track_id")
        .and_then(|v| v.as_str())
        .and_then(|id| conventional_doc(id, file_name));
    if let Some(path) = conventional {
        push_candidate(&mut out, &path);
    }
    out
}

fn push_candidate(out: &mut Vec<String>, path: &str) {
    let path = path.trim();
    if path.is_empty() || out.iter().any(|existing| existing == path) {
        return;
    }
    out.push(path.to_string());
}

/// `./tracks/<id>/spec.md` → `./tracks/<id>/<file_name>`, preserving the
/// anchor's prefix. Rejects `..` so a hostile path field cannot escape.
fn doc_sibling(anchor: &str, file_name: &str) -> Option<String> {
    let anchor = anchor.trim();
    let slash = anchor.rfind('/')?;
    if slash == 0 {
        return None;
    }
    let parent = &anchor[..slash];
    if parent.is_empty() || parent.split('/').any(|part| part == "..") {
        return None;
    }
    Some(format!("{parent}/{file_name}"))
}

fn conventional_doc(track_id: &str, file_name: &str) -> Option<String> {
    if track_id.is_empty()
        || !track_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    Some(format!("./tracks/{track_id}/{file_name}"))
}

/// Read a text file at `<workspace_dir>/<rel>` (e.g. `tracks/<id>/plan.json`) — the
/// track `design_path` / `spec_path` / `test_plan_path` / `plan_path` values are
/// relative to the workspace root. Guards against path traversal: `rel` may not be absolute or
/// contain `..`, and the canonicalized target must stay within the workspace dir
/// (defends against symlink escapes).
pub fn read_track_file(worktree_path: &str, rel: &str) -> Result<String, TrackFileError> {
    let dir = resolve_tracks_dir(worktree_path).ok_or(TrackFileError::NotFound)?;
    read_track_file_in(&dir, rel)
}

/// Traversal-guarded read of `<dir>/<rel>`, where `dir` is an already-resolved
/// Sebenza workspace. Split out so the registry portfolio can reuse the guard for
/// projects that aren't worktrees of the active project.
pub fn read_track_file_in(dir: &Path, rel: &str) -> Result<String, TrackFileError> {
    let target = resolve_track_file(dir, rel)?;
    fs::read_to_string(&target).map_err(|_| TrackFileError::NotFound)
}

/// Canonical path of `<dir>/<rel>` when it stays inside the workspace.
fn resolve_track_file(dir: &Path, rel: &str) -> Result<PathBuf, TrackFileError> {
    let rel_path = Path::new(rel.trim_start_matches("./"));
    if rel_path.is_absolute()
        || rel_path
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(TrackFileError::Traversal);
    }
    let canon_dir = fs::canonicalize(dir).map_err(|_| TrackFileError::NotFound)?;
    match fs::canonicalize(dir.join(rel_path)) {
        Ok(target) if target.starts_with(&canon_dir) => Ok(target),
        Ok(_) => Err(TrackFileError::Traversal),
        Err(_) => Err(TrackFileError::NotFound),
    }
}

/// Replace an existing markdown doc at `<worktree>/.ai/sebenza/<rel>` (spec.md /
/// design.md / test-plan.md), gated on `expected_hash` — the body hash the editor
/// loaded. A mismatch is a [`TrackFileError::Conflict`] and writes nothing. Only
/// `.md` files that already exist are writable, so `plan.json` / `tracks.json`
/// stay read-only and no new files appear. Returns the new body hash.
pub fn write_track_file(
    worktree_path: &str,
    rel: &str,
    expected_hash: &str,
    content: &str,
) -> Result<String, TrackFileError> {
    let dir = resolve_tracks_dir(worktree_path).ok_or(TrackFileError::NotFound)?;
    let target = resolve_track_file(&dir, rel)?;
    let is_md = target
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
    if !is_md || !target.is_file() {
        return Err(TrackFileError::NotEditable);
    }
    let current = fs::read_to_string(&target).map_err(|_| TrackFileError::NotFound)?;
    let actual = FileRevision::of_body(&current).body_hash;
    if actual != expected_hash {
        return Err(TrackFileError::Conflict { actual });
    }
    // Write beside the target, then rename over it, so a reader never sees a
    // half-written doc.
    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = target.with_file_name(format!(".{file_name}.tmp"));
    fs::write(&tmp, content).map_err(|e| TrackFileError::Io(e.to_string()))?;
    fs::rename(&tmp, &target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        TrackFileError::Io(e.to_string())
    })?;
    Ok(FileRevision::of_body(content).body_hash)
}

fn track_file_is_file(dir: &Path, rel: &str) -> bool {
    resolve_track_file(dir, rel)
        .ok()
        .is_some_and(|path| path.is_file())
}

fn project_archive_state_path(git_dir: &str) -> String {
    Path::new(git_dir)
        .join(".ai")
        .join("sebenza")
        .join("archive.json")
        .to_string_lossy()
        .to_string()
}

/// Create the `<gitDir>/.ai/sebenza` storage directory (idempotent).
pub fn ensure_worktree_storage_dirs(git_dir: &str) -> Result<WorktreeStoragePaths, String> {
    let paths = get_worktree_storage_paths(git_dir);
    fs::create_dir_all(&paths.sebenza_dir).map_err(|e| e.to_string())?;
    Ok(paths)
}

/// Write `meta.json` (pretty-printed with a trailing newline).
pub fn write_worktree_meta(git_dir: &str, meta: &WorktreeMeta) -> Result<(), String> {
    let paths = ensure_worktree_storage_dirs(git_dir)?;
    let json = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    // Beside the target, then renamed over it: an interrupted write keeps the old file.
    let tmp = format!("{}.{}.tmp", paths.meta_path, crate::util::id::random_hex(4));
    fs::write(&tmp, format!("{json}\n"))
        .and_then(|()| fs::rename(&tmp, &paths.meta_path))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            e.to_string()
        })
}

pub fn write_worktree_prs(git_dir: &str, prs: &[PrEntry]) -> Result<(), String> {
    let paths = ensure_worktree_storage_dirs(git_dir)?;
    let json = serde_json::to_string_pretty(prs).map_err(|e| e.to_string())?;
    fs::write(&paths.prs_path, format!("{json}\n")).map_err(|e| e.to_string())
}

/// Read the project's `archive.json`. Returns an empty (versioned) state on any
/// failure or shape mismatch, mirroring `readWorktreeArchiveState`.
pub fn read_worktree_archive_state(git_dir: &str) -> WorktreeArchiveState {
    let empty = || WorktreeArchiveState {
        schema_version: WORKTREE_ARCHIVE_STATE_VERSION,
        entries: Vec::new(),
    };
    let Ok(content) = fs::read_to_string(project_archive_state_path(git_dir)) else {
        return empty();
    };
    serde_json::from_str::<WorktreeArchiveState>(&content).unwrap_or_else(|_| empty())
}

pub fn write_worktree_archive_state(
    git_dir: &str,
    state: &WorktreeArchiveState,
) -> Result<(), String> {
    ensure_worktree_storage_dirs(git_dir)?;
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    fs::write(project_archive_state_path(git_dir), format!("{json}\n")).map_err(|e| e.to_string())
}

fn project_open_sessions_state_path(git_dir: &str) -> String {
    Path::new(git_dir)
        .join(".ai")
        .join("sebenza")
        .join("open-sessions.json")
        .to_string_lossy()
        .to_string()
}

/// Read the project's `open-sessions.json`. Empty (versioned) state on any
/// failure or shape mismatch, mirroring `readOpenSessionsState`.
pub fn read_open_sessions_state(git_dir: &str) -> OpenSessionsState {
    let empty = || OpenSessionsState {
        schema_version: OPEN_SESSIONS_STATE_VERSION,
        saved_at: String::new(),
        branches: Vec::new(),
    };
    let Ok(content) = fs::read_to_string(project_open_sessions_state_path(git_dir)) else {
        return empty();
    };
    serde_json::from_str::<OpenSessionsState>(&content).unwrap_or_else(|_| empty())
}

pub fn write_open_sessions_state(git_dir: &str, state: &OpenSessionsState) -> Result<(), String> {
    ensure_worktree_storage_dirs(git_dir)?;
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    fs::write(
        project_open_sessions_state_path(git_dir),
        format!("{json}\n"),
    )
    .map_err(|e| e.to_string())
}

/// Serialize an env map to a sorted `KEY=value` file, shell-quoting unsafe values.
/// Mirrors `renderEnvFile` (sort by key, trailing newline).
pub fn render_env_file(env: &HashMap<String, String>) -> String {
    let mut entries: Vec<(&String, &String)> = env.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = String::new();
    for (key, value) in entries {
        out.push_str(key);
        out.push('=');
        out.push_str(&quote_env_value(value));
        out.push('\n');
    }
    out
}

fn quote_env_value(value: &str) -> String {
    if !value.is_empty() && value.chars().all(is_safe_env_char) {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Safe env-value character class `[A-Za-z0-9_./:@%+=,-]`.
fn is_safe_env_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '_' | '.' | '/' | ':' | '@' | '%' | '+' | '=' | ',' | '-')
}

pub fn write_runtime_env(git_dir: &str, env: &HashMap<String, String>) -> Result<(), String> {
    let paths = ensure_worktree_storage_dirs(git_dir)?;
    fs::write(&paths.runtime_env_path, render_env_file(env)).map_err(|e| e.to_string())
}

pub fn write_control_env(git_dir: &str, env: &HashMap<String, String>) -> Result<(), String> {
    let paths = ensure_worktree_storage_dirs(git_dir)?;
    fs::write(&paths.control_env_path, render_env_file(env)).map_err(|e| e.to_string())
}

/// Build the control env map injected into agent processes (`buildControlEnvMap`).
pub fn build_control_env_map(
    control_url: &str,
    control_token: &str,
    worktree_id: &str,
    branch: &str,
    git_dir: &str,
) -> HashMap<String, String> {
    HashMap::from([
        ("SEBENZA_CONTROL_URL".to_string(), control_url.to_string()),
        // For anything in the pane that wants to call the helper by path.
        (
            "SEBENZA_AGENTCTL".to_string(),
            format!("{git_dir}/.ai/sebenza/sebenza-agentctl"),
        ),
        (
            "SEBENZA_CONTROL_TOKEN".to_string(),
            control_token.to_string(),
        ),
        ("SEBENZA_WORKTREE_ID".to_string(), worktree_id.to_string()),
        ("SEBENZA_BRANCH".to_string(), branch.to_string()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_env_carries_the_agentctl_path() {
        let env = build_control_env_map(
            "http://127.0.0.1:5111",
            "tok",
            "wt1",
            "feature",
            "/repo/.git",
        );
        assert_eq!(
            env.get("SEBENZA_AGENTCTL").map(String::as_str),
            Some("/repo/.git/.ai/sebenza/sebenza-agentctl"),
            "the pane can call the helper by path"
        );
        // Pre-existing keys must be untouched.
        assert_eq!(
            env.get("SEBENZA_CONTROL_TOKEN").map(String::as_str),
            Some("tok")
        );
        assert_eq!(
            env.get("SEBENZA_BRANCH").map(String::as_str),
            Some("feature")
        );
    }

    fn temp_worktree() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sebenza-tracks-test-{}",
            crate::util::id::random_hex(8)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolve_tracks_dir_finds_ai_sebenza_only() {
        let wt = temp_worktree();
        assert!(resolve_tracks_dir(&wt.to_string_lossy()).is_none());

        // The retired Conductor layouts are no longer recognized.
        fs::create_dir_all(wt.join("conductor")).unwrap();
        fs::create_dir_all(wt.join(".sebenza").join("conductor")).unwrap();
        assert!(resolve_tracks_dir(&wt.to_string_lossy()).is_none());

        let workspace = wt.join(".ai").join("sebenza");
        fs::create_dir_all(&workspace).unwrap();
        assert_eq!(resolve_tracks_dir(&wt.to_string_lossy()), Some(workspace));

        fs::remove_dir_all(&wt).ok();
    }

    #[test]
    fn read_tracks_present_and_absent() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        assert!(read_tracks(&wt_str).is_none());

        let dir = wt.join(".ai").join("sebenza");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tracks.json"), r#"{"tracks":[{"track_id":"x"}]}"#).unwrap();
        let tracks = read_tracks(&wt_str).unwrap();
        assert_eq!(tracks["tracks"][0]["track_id"], "x");

        fs::remove_dir_all(&wt).ok();
    }

    #[test]
    fn read_tracks_reports_test_plan_beside_the_other_docs() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        let dir = wt.join(".ai").join("sebenza");
        let track_dir = dir.join("tracks").join("inbox_20260914");
        fs::create_dir_all(&track_dir).unwrap();
        fs::write(track_dir.join("spec.md"), "# Spec\n").unwrap();
        fs::write(track_dir.join("design.md"), "# Design\n").unwrap();
        fs::write(track_dir.join("test-plan.md"), "# Test plan\n").unwrap();
        let raw = r#"{"tracks":[{
            "track_id":"inbox_20260914",
            "spec_path":"./tracks/inbox_20260914/spec.md",
            "design_path":"./tracks/inbox_20260914/design.md"
        }]}"#;
        fs::write(dir.join("tracks.json"), raw).unwrap();

        let tracks = read_tracks(&wt_str).unwrap();
        assert_eq!(
            tracks["tracks"][0]["test_plan_path"],
            "./tracks/inbox_20260914/test-plan.md"
        );
        // The plugin's file is unchanged — the path is response-only.
        assert_eq!(fs::read_to_string(dir.join("tracks.json")).unwrap(), raw);

        fs::remove_dir_all(&wt).ok();
    }

    #[test]
    fn read_tracks_omits_test_plan_when_the_file_is_absent() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        let dir = wt.join(".ai").join("sebenza");
        fs::create_dir_all(dir.join("tracks").join("inbox_20260914")).unwrap();
        fs::write(
            dir.join("tracks.json"),
            r#"{"tracks":[{
                "track_id":"inbox_20260914",
                "spec_path":"./tracks/inbox_20260914/spec.md",
                "test_plan_path":"./tracks/inbox_20260914/missing.md"
            }]}"#,
        )
        .unwrap();

        let tracks = read_tracks(&wt_str).unwrap();
        assert!(tracks["tracks"][0].get("test_plan_path").is_none());

        fs::remove_dir_all(&wt).ok();
    }

    #[test]
    fn read_tracks_finds_test_plan_from_the_track_id_alone() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        let dir = wt.join(".ai").join("sebenza");
        let track_dir = dir.join("tracks").join("inbox_20260914");
        fs::create_dir_all(&track_dir).unwrap();
        fs::write(track_dir.join("test-plan.md"), "# Test plan\n").unwrap();
        fs::write(
            dir.join("tracks.json"),
            r#"{"tracks":[{"track_id":"inbox_20260914","test_plan_path":"../secret.md"}]}"#,
        )
        .unwrap();

        let tracks = read_tracks(&wt_str).unwrap();
        assert_eq!(
            tracks["tracks"][0]["test_plan_path"],
            "./tracks/inbox_20260914/test-plan.md"
        );

        fs::remove_dir_all(&wt).ok();
    }

    // TS-79: the split architecture docs present beside a track's other docs
    // are reported as response-only `architecture_paths`; absent ones are not.
    #[test]
    fn read_tracks_reports_present_architecture_docs() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        let dir = wt.join(".ai").join("sebenza");
        let track_dir = dir.join("tracks").join("arch_20261106");
        fs::create_dir_all(&track_dir).unwrap();
        fs::write(track_dir.join("design.md"), "# Design\n").unwrap();
        fs::write(track_dir.join("business-architecture.md"), "# B\n").unwrap();
        fs::write(track_dir.join("security-architecture.md"), "# S\n").unwrap();
        let raw = r#"{"tracks":[{
            "track_id":"arch_20261106",
            "design_path":"./tracks/arch_20261106/design.md"
        }]}"#;
        fs::write(dir.join("tracks.json"), raw).unwrap();

        let tracks = read_tracks(&wt_str).unwrap();
        assert_eq!(
            tracks["tracks"][0]["architecture_paths"],
            serde_json::json!({
                "business": "./tracks/arch_20261106/business-architecture.md",
                "security": "./tracks/arch_20261106/security-architecture.md",
            })
        );
        assert_eq!(fs::read_to_string(dir.join("tracks.json")).unwrap(), raw);

        fs::remove_dir_all(&wt).ok();
    }

    // TS-79: a track with no architecture docs carries no field at all.
    #[test]
    fn read_tracks_omits_architecture_paths_when_none_exist() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        let dir = wt.join(".ai").join("sebenza");
        fs::create_dir_all(dir.join("tracks").join("arch_20261106")).unwrap();
        fs::write(
            dir.join("tracks.json"),
            r#"{"tracks":[{"track_id":"arch_20261106","architecture_paths":{"data":"./x.md"}}]}"#,
        )
        .unwrap();

        let tracks = read_tracks(&wt_str).unwrap();
        assert!(tracks["tracks"][0].get("architecture_paths").is_none());

        fs::remove_dir_all(&wt).ok();
    }

    // TS-80: a recorded path that escapes the workspace or is missing is never
    // offered; the conventional sibling is used instead when it exists.
    #[test]
    fn architecture_paths_never_escape_the_workspace() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        let dir = wt.join(".ai").join("sebenza");
        let track_dir = dir.join("tracks").join("arch_20261106");
        fs::create_dir_all(&track_dir).unwrap();
        fs::write(wt.join(".ai").join("secret.md"), "secret").unwrap();
        fs::write(track_dir.join("data-architecture.md"), "# D\n").unwrap();
        fs::write(
            dir.join("tracks.json"),
            r#"{"tracks":[{"track_id":"arch_20261106","architecture_paths":{
                "data":"../secret.md",
                "technical":"../secret.md",
                "application":"./tracks/arch_20261106/missing.md"
            }}]}"#,
        )
        .unwrap();

        let tracks = read_tracks(&wt_str).unwrap();
        assert_eq!(
            tracks["tracks"][0]["architecture_paths"],
            serde_json::json!({ "data": "./tracks/arch_20261106/data-architecture.md" })
        );

        fs::remove_dir_all(&wt).ok();
    }

    // TS-79: an explicit, readable path recorded in tracks.json wins.
    #[test]
    fn architecture_paths_honour_a_readable_recorded_path() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        let dir = wt.join(".ai").join("sebenza");
        let track_dir = dir
            .join("tracks")
            .join("arch_20261106")
            .join("architecture");
        fs::create_dir_all(&track_dir).unwrap();
        fs::write(track_dir.join("technical.md"), "# T\n").unwrap();
        fs::write(
            dir.join("tracks.json"),
            r#"{"tracks":[{"track_id":"arch_20261106","architecture_paths":{
                "technical":"./tracks/arch_20261106/architecture/technical.md"
            }}]}"#,
        )
        .unwrap();

        let tracks = read_tracks(&wt_str).unwrap();
        assert_eq!(
            tracks["tracks"][0]["architecture_paths"]["technical"],
            "./tracks/arch_20261106/architecture/technical.md"
        );

        fs::remove_dir_all(&wt).ok();
    }

    #[test]
    fn read_track_file_guards_traversal() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        let dir = wt.join(".ai").join("sebenza");
        fs::create_dir_all(dir.join("tracks").join("t_1")).unwrap();
        fs::write(dir.join("tracks").join("t_1").join("plan.json"), "{}").unwrap();
        // Secret file outside the workspace dir, to attempt to reach via `..`.
        fs::write(wt.join("secret.txt"), "nope").unwrap();

        // Nested read works (leading "./" tolerated).
        assert_eq!(
            read_track_file(&wt_str, "./tracks/t_1/plan.json").unwrap(),
            "{}"
        );
        // Traversal is rejected.
        assert!(matches!(
            read_track_file(&wt_str, "../../secret.txt"),
            Err(TrackFileError::Traversal)
        ));
        // Absent file → NotFound.
        assert!(matches!(
            read_track_file(&wt_str, "tracks/t_1/missing.md"),
            Err(TrackFileError::NotFound)
        ));

        fs::remove_dir_all(&wt).ok();
    }

    #[test]
    fn write_track_file_is_hash_gated_and_markdown_only() {
        let wt = temp_worktree();
        let wt_str = wt.to_string_lossy().to_string();
        let track = wt.join(".ai").join("sebenza").join("tracks").join("t_1");
        fs::create_dir_all(&track).unwrap();
        fs::write(track.join("spec.md"), "# Spec\n").unwrap();
        fs::write(track.join("plan.json"), "{}").unwrap();
        fs::write(wt.join("secret.md"), "nope").unwrap();
        let loaded = FileRevision::of_body("# Spec\n").body_hash;

        // Happy path: written, new hash returned, no temp file left behind.
        let hash =
            write_track_file(&wt_str, "./tracks/t_1/spec.md", &loaded, "# Spec v2\n").unwrap();
        assert_eq!(hash, FileRevision::of_body("# Spec v2\n").body_hash);
        assert_eq!(
            fs::read_to_string(track.join("spec.md")).unwrap(),
            "# Spec v2\n"
        );
        assert!(!track.join(".spec.md.tmp").exists());

        // A stale hash is a conflict and writes nothing.
        assert!(matches!(
            write_track_file(&wt_str, "tracks/t_1/spec.md", &loaded, "clobber"),
            Err(TrackFileError::Conflict { actual }) if actual == hash
        ));
        assert_eq!(
            fs::read_to_string(track.join("spec.md")).unwrap(),
            "# Spec v2\n"
        );

        // Non-markdown and absent files are not editable; traversal is rejected.
        let json_hash = FileRevision::of_body("{}").body_hash;
        assert!(matches!(
            write_track_file(&wt_str, "tracks/t_1/plan.json", &json_hash, "[]"),
            Err(TrackFileError::NotEditable)
        ));
        assert!(matches!(
            write_track_file(&wt_str, "tracks/t_1/design.md", "", "x"),
            Err(TrackFileError::NotFound)
        ));
        assert!(matches!(
            write_track_file(&wt_str, "../../secret.md", "", "x"),
            Err(TrackFileError::Traversal)
        ));

        fs::remove_dir_all(&wt).ok();
    }

    #[test]
    fn env_file_is_sorted_and_quotes_unsafe_values() {
        let env = HashMap::from([
            ("B_SAFE".to_string(), "plain-value.1".to_string()),
            ("A_UNSAFE".to_string(), "has space".to_string()),
            ("C_QUOTE".to_string(), "it's".to_string()),
        ]);
        let rendered = render_env_file(&env);
        assert_eq!(
            rendered,
            "A_UNSAFE='has space'\nB_SAFE=plain-value.1\nC_QUOTE='it'\\''s'\n"
        );
    }
}

#[cfg(test)]
mod meta_normalization_tests {
    use super::*;

    /// A `meta.json` as written before per-tab agents existed: no `agent` field on
    /// any tab. Deserializing this must succeed, not fall back to "unmanaged".
    const LEGACY_META_JSON: &str = r#"{
        "schemaVersion": 1,
        "worktreeId": "wt-1",
        "branch": "feature",
        "createdAt": "2026-01-01T00:00:00Z",
        "profile": "default",
        "agent": "codex",
        "runtime": "host",
        "startupEnvValues": {},
        "allocatedPorts": {},
        "tabs": [
            { "tabId": "root", "kind": "root", "label": "Root", "seq": null,
              "sessionId": "sess-root", "createdAt": "2026-01-01T00:00:00Z" },
            { "tabId": "fork-1", "kind": "fork", "label": "Fork 1", "seq": 1,
              "sessionId": "sess-fork", "createdAt": "2026-01-01T00:00:00Z" },
            { "tabId": "shell-1", "kind": "shell", "label": "Shell", "seq": null,
              "sessionId": null, "createdAt": "2026-01-01T00:00:00Z" }
        ],
        "activeTabId": "root",
        "forkCounter": 1
    }"#;

    #[test]
    fn legacy_meta_without_tab_agents_deserializes_and_is_backfilled() {
        let raw: WorktreeMeta = serde_json::from_str(LEGACY_META_JSON).unwrap();
        // Before normalization the field is simply absent.
        assert!(raw.tabs.as_ref().unwrap().iter().all(|t| t.agent.is_none()));

        let meta = normalize_worktree_meta(raw);
        let tabs = meta.tabs.clone().unwrap();
        let by_id = |id: &str| tabs.iter().find(|t| t.tab_id == id).unwrap().clone();
        // Root and fork run the worktree's agent, so they are stamped with it...
        assert_eq!(by_id("root").agent.as_deref(), Some("codex"));
        assert_eq!(by_id("fork-1").agent.as_deref(), Some("codex"));
        // ...but a shell runs no agent and must stay unstamped.
        assert_eq!(by_id("shell-1").agent, None);
        // The old "Root" label reads as the work agent's tab.
        assert_eq!(by_id("root").label, "Work");
        // Metas from before work/reviewer pairs load without either field.
        assert_eq!(meta.reviewer, None);
        assert_eq!(meta.agent_model, None);
    }

    #[test]
    fn reviewer_and_model_round_trip_and_are_omitted_when_unset() {
        let mut meta: WorktreeMeta = serde_json::from_str(LEGACY_META_JSON).unwrap();
        let json = serde_json::to_string(&meta).unwrap();
        assert!(!json.contains("reviewer") && !json.contains("agentModel"));
        meta.agent_model = Some("gpt-5".into());
        meta.reviewer = Some(crate::domain::solution::AgentProfile::new(
            "claude",
            Some("claude-opus-5-5"),
        ));
        let back: WorktreeMeta =
            serde_json::from_str(&serde_json::to_string(&meta).unwrap()).unwrap();
        assert_eq!(back.agent_model.as_deref(), Some("gpt-5"));
        assert_eq!(back.reviewer, meta.reviewer);
    }

    #[test]
    fn backfilled_root_tab_carries_the_worktree_agent() {
        let mut meta: WorktreeMeta = serde_json::from_str(LEGACY_META_JSON).unwrap();
        meta.tabs = None; // pre-tabs worktree
        meta.active_tab_id = None;
        meta.fork_counter = None;

        let normalized = normalize_worktree_meta(meta);
        let tabs = normalized.tabs.unwrap();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].kind, WorktreeTabKind::Root);
        assert_eq!(tabs[0].agent.as_deref(), Some("codex"));
        assert_eq!(normalized.active_tab_id.as_deref(), Some(ROOT_TAB_ID));
    }

    #[test]
    fn an_explicit_tab_agent_survives_normalization() {
        // A Codex tab on a Claude worktree must not be rewritten to "claude".
        let mut meta: WorktreeMeta = serde_json::from_str(LEGACY_META_JSON).unwrap();
        meta.agent = "claude".to_string();
        let mut tabs = meta.tabs.take().unwrap();
        tabs[1].agent = Some("codex".to_string());
        meta.tabs = Some(tabs);

        let normalized = normalize_worktree_meta(meta);
        let tabs = normalized.tabs.unwrap();
        assert_eq!(tabs[0].agent.as_deref(), Some("claude")); // backfilled
        assert_eq!(tabs[1].agent.as_deref(), Some("codex")); // preserved
    }

    #[test]
    fn agent_tab_kind_round_trips_as_camel_case() {
        let tab = WorktreeTab {
            tab_id: "agent-codex-1".to_string(),
            kind: WorktreeTabKind::Agent,
            label: "Codex".to_string(),
            seq: Some(1),
            session_id: None,
            pane_id: None,
            agent: Some("codex".to_string()),
            created_at: "t".to_string(),
        };
        let json = serde_json::to_value(&tab).unwrap();
        assert_eq!(json["kind"], "agent");
        assert_eq!(json["agent"], "codex");
        let back: WorktreeTab = serde_json::from_value(json).unwrap();
        assert_eq!(back.kind, WorktreeTabKind::Agent);
    }

    #[test]
    fn absent_optional_fields_are_omitted_from_the_wire() {
        let tab = WorktreeTab {
            tab_id: "shell-1".to_string(),
            kind: WorktreeTabKind::Shell,
            label: "Shell".to_string(),
            seq: None,
            session_id: None,
            pane_id: None,
            agent: None,
            created_at: "t".to_string(),
        };
        let json = serde_json::to_value(&tab).unwrap();
        // Matches paneId's existing `.optional()` (omitted) contract, not null.
        assert!(json.get("agent").is_none());
        assert!(json.get("paneId").is_none());
    }
}
