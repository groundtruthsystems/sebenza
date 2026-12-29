use crate::domain::config::{
    AutoNameConfig, AutoNameProvider, AutoPullConfig, CustomAgentConfig, GitHubIntegrationConfig,
    IntegrationConfig, LauncherConfig, LifecycleHooksConfig, LinkedRepoConfig, OneshotConfig,
    PaneKind, PaneSplit, PaneTemplate, ProfileConfig, ProjectConfig, RemoteDiagramsConfig,
    RemoteDiagramsSetting, RuntimeKind, ServiceSpec, SystemAgentConfig, SystemAgentKind,
    WorkspaceConfig,
};
use crate::domain::remote_diagram::{Space, is_unsafe_char};
use anyhow::{Result, anyhow};
use indexmap::IndexMap;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn default_oneshot_system_prompt() -> String {
    vec![
        "You are running in Sebenza ONESHOT mode. There is NO interactive user — nobody is watching the chat or will respond to questions, approvals, or status checks. Any message asking the user to review, approve, confirm, take a look, or 'let you know' is wasted output: it will not be answered.",
        "Your job is to take the task to its real conclusion without pausing:",
        "1) Make the change. 2) Validate it (run the relevant tests, typecheck, build, or quick manual check). 3) Commit. 4) Push. 5) Open a pull request. Only then are you done.",
        "When something is ambiguous, pick the most reasonable default and proceed. When you would normally ask 'should I X or Y?', just pick one and continue — note the choice in the PR description if it matters.",
        "Never end your turn with a question, a suggestion to 'take a look', or a request for approval. Stop only when the PR is open, or when you hit a technical error you cannot recover from yourself (in which case clearly state the blocker).",
    ].join(" ")
}

pub fn default_config() -> ProjectConfig {
    let mut profiles = IndexMap::new();
    profiles.insert(
        "default".to_string(),
        ProfileConfig {
            runtime: RuntimeKind::Host,
            system_prompt: None,
            env_passthrough: vec![],
            yolo: None,
            panes: vec![
                PaneTemplate {
                    id: "agent".to_string(),
                    kind: PaneKind::Agent,
                    split: None,
                    size_pct: None,
                    focus: Some(true),
                    command: None,
                    cwd: None,
                    working_dir: None,
                },
                PaneTemplate {
                    id: "shell".to_string(),
                    kind: PaneKind::Shell,
                    split: Some(PaneSplit::Right),
                    size_pct: Some(25),
                    focus: None,
                    command: None,
                    cwd: None,
                    working_dir: None,
                },
            ],
            image: None,
            mounts: None,
        },
    );

    ProjectConfig {
        name: "Webmux".to_string(),
        workspace: WorkspaceConfig {
            main_branch: "main".to_string(),
            worktree_root: "../worktrees".to_string(),
            default_agent: "claude".to_string(),
            auto_pull: AutoPullConfig {
                enabled: false,
                interval_seconds: 300,
            },
        },
        profiles,
        agents: HashMap::new(),
        launchers: HashMap::new(),
        services: vec![],
        startup_envs: HashMap::new(),
        integrations: IntegrationConfig {
            github: GitHubIntegrationConfig {
                linked_repos: vec![],
                auto_remove_on_merge: false,
            },
        },
        lifecycle_hooks: LifecycleHooksConfig {
            post_create: None,
            pre_remove: None,
        },
        auto_name: None,
        oneshot: OneshotConfig {
            system_prompt: default_oneshot_system_prompt(),
        },
    }
}

/// Resolve the git root directory using `git rev-parse --show-toplevel`
pub fn git_root(dir: &str) -> String {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(dir)
        .output();

    match output {
        Ok(out) if out.status.success() => {
            let root = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if root.is_empty() {
                dir.to_string()
            } else {
                root
            }
        }
        _ => dir.to_string(),
    }
}

/// Resolve the project root for a directory (follows git-common-dir if in linked worktree)
pub fn project_root(dir: &str) -> String {
    let output = Command::new("git")
        .args(["rev-parse", "--git-common-dir"])
        .current_dir(dir)
        .output();

    match output {
        Ok(out) if out.status.success() => {
            let common_dir_raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !common_dir_raw.is_empty() {
                let path = Path::new(dir).join(common_dir_raw);
                if let Some(parent) = path.parent() {
                    if let Ok(canon) = fs::canonicalize(parent) {
                        return canon.to_string_lossy().to_string();
                    }
                }
            }
            git_root(dir)
        }
        _ => git_root(dir),
    }
}

/// Work out the repository's main branch when the config does not name one:
/// the remote's default branch (`origin/HEAD`), else a local `main`, else a
/// local `master`, else whatever HEAD is on, else `main`.
pub fn detect_main_branch(git_root: &str) -> String {
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git")
            .args(args)
            .current_dir(git_root)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !text.is_empty()).then_some(text)
    };

    if let Some(head) = git(&[
        "symbolic-ref",
        "--quiet",
        "--short",
        "refs/remotes/origin/HEAD",
    ]) && let Some(branch) = head.strip_prefix("origin/")
        && !branch.is_empty()
    {
        return branch.to_string();
    }
    for candidate in ["main", "master"] {
        if git(&["branch", "--list", candidate]).is_some() {
            return candidate.to_string();
        }
    }
    if let Some(branch) = git(&["rev-parse", "--abbrev-ref", "HEAD"])
        && branch != "HEAD"
    {
        return branch;
    }
    "main".to_string()
}

fn configured_main_branch(val: &serde_yaml::Value) -> bool {
    val.get("workspace")
        .and_then(|w| w.get("mainBranch"))
        .and_then(|v| v.as_str())
        .is_some()
}

/// Expand ${VAR} placeholders in a template string using an env map.
pub fn expand_template(template: &str, env: &HashMap<String, String>) -> String {
    let mut result = String::new();
    let mut remaining = template;

    while let Some(start_idx) = remaining.find("${") {
        result.push_str(&remaining[..start_idx]);
        let search_range = &remaining[start_idx + 2..];
        if let Some(end_idx) = search_range.find('}') {
            let var_name = &search_range[..end_idx];
            if let Some(value) = env.get(var_name) {
                result.push_str(value);
            }
            remaining = &search_range[end_idx + 1..];
        } else {
            result.push_str("${");
            remaining = search_range;
        }
    }
    result.push_str(remaining);
    result
}

fn merge_hook_command(project_cmd: Option<&str>, local_cmd: Option<&str>) -> Option<String> {
    match (project_cmd, local_cmd) {
        (Some(p), Some(l)) => Some(format!("set -e\n{}\n{}", p, l)),
        (Some(p), None) => Some(p.to_string()),
        (None, Some(l)) => Some(l.to_string()),
        (None, None) => None,
    }
}

/// Parse a yaml value into a ProjectConfig, filling in defaults where missing
fn parse_project_config(val: serde_yaml::Value) -> ProjectConfig {
    let mut config = default_config();

    if let Some(mapping) = val.as_mapping() {
        if let Some(name) = mapping.get("name").and_then(|v| v.as_str()) {
            config.name = name.to_string();
        }

        if let Some(workspace) = mapping.get("workspace").and_then(|v| v.as_mapping()) {
            if let Some(main_branch) = workspace.get("mainBranch").and_then(|v| v.as_str()) {
                config.workspace.main_branch = main_branch.to_string();
            }
            if let Some(worktree_root) = workspace.get("worktreeRoot").and_then(|v| v.as_str()) {
                config.workspace.worktree_root = worktree_root.to_string();
            }
            if let Some(default_agent) = workspace.get("defaultAgent").and_then(|v| v.as_str()) {
                config.workspace.default_agent = default_agent.to_string();
            }
            if let Some(auto_pull) = workspace.get("autoPull").and_then(|v| v.as_mapping()) {
                if let Some(enabled) = auto_pull.get("enabled").and_then(|v| v.as_bool()) {
                    config.workspace.auto_pull.enabled = enabled;
                }
                if let Some(interval) = auto_pull.get("intervalSeconds").and_then(|v| v.as_u64()) {
                    if interval >= 30 {
                        config.workspace.auto_pull.interval_seconds = interval;
                    }
                }
            }
        }

        // Parse profiles
        if let Some(profiles_val) = mapping.get("profiles") {
            if let Ok(p) =
                serde_yaml::from_value::<IndexMap<String, ProfileConfig>>(profiles_val.clone())
            {
                config.profiles = p;
            }
        }

        // Parse custom agents
        if let Some(agents_val) = mapping.get("agents") {
            if let Ok(a) =
                serde_yaml::from_value::<HashMap<String, CustomAgentConfig>>(agents_val.clone())
            {
                config.agents = a;
            }
        }

        // Parse launchers (external editors/tools for "Open in…")
        if let Some(launchers_val) = mapping.get("launchers") {
            if let Ok(l) =
                serde_yaml::from_value::<HashMap<String, LauncherConfig>>(launchers_val.clone())
            {
                config.launchers = l;
            }
        }

        // Parse services
        if let Some(services_val) = mapping.get("services") {
            if let Ok(s) = serde_yaml::from_value::<Vec<ServiceSpec>>(services_val.clone()) {
                config.services = s;
            }
        }

        // Parse startup envs
        if let Some(envs_val) = mapping.get("startupEnvs").and_then(|v| v.as_mapping()) {
            for (k, v) in envs_val {
                if let Some(k_str) = k.as_str() {
                    let v_str = match v {
                        serde_yaml::Value::Bool(b) => b.to_string(),
                        serde_yaml::Value::Number(n) => n.to_string(),
                        serde_yaml::Value::String(s) => s.clone(),
                        _ => String::new(),
                    };
                    config.startup_envs.insert(k_str.to_string(), v_str);
                }
            }
        }

        // Parse integrations
        if let Some(integrations) = mapping.get("integrations").and_then(|v| v.as_mapping()) {
            if let Some(github) = integrations.get("github") {
                if let Some(gh_map) = github.as_mapping() {
                    if let Some(repos_val) = gh_map.get("linkedRepos") {
                        if let Ok(repos) =
                            serde_yaml::from_value::<Vec<LinkedRepoConfig>>(repos_val.clone())
                        {
                            config.integrations.github.linked_repos = repos;
                        }
                    }
                    if let Some(auto_remove) =
                        gh_map.get("autoRemoveOnMerge").and_then(|v| v.as_bool())
                    {
                        config.integrations.github.auto_remove_on_merge = auto_remove;
                    }
                }
            }
        }

        // Parse lifecycle hooks
        if let Some(hooks) = mapping.get("lifecycleHooks").and_then(|v| v.as_mapping()) {
            if let Some(post_create) = hooks.get("postCreate").and_then(|v| v.as_str()) {
                config.lifecycle_hooks.post_create = Some(post_create.to_string());
            }
            if let Some(pre_remove) = hooks.get("preRemove").and_then(|v| v.as_str()) {
                config.lifecycle_hooks.pre_remove = Some(pre_remove.to_string());
            }
        }

        // Parse auto name. The config uses the snake_case key `auto_name`
        // and the snake_case `system_prompt` subkey.
        if let Some(auto_name_map) = mapping.get("auto_name").and_then(|v| v.as_mapping()) {
            let provider = match auto_name_map.get("provider").and_then(|v| v.as_str()) {
                Some("claude") => Some(AutoNameProvider::Claude),
                Some("grok") => Some(AutoNameProvider::Grok),
                Some("codex") => Some(AutoNameProvider::Codex),
                Some("opencode") => Some(AutoNameProvider::Opencode),
                _ => None,
            };
            if let Some(provider) = provider {
                let trimmed_string = |key: &str| {
                    auto_name_map
                        .get(key)
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string())
                };
                config.auto_name = Some(AutoNameConfig {
                    provider,
                    model: trimmed_string("model"),
                    system_prompt: trimmed_string("system_prompt"),
                });
            }
        }

        // Parse oneshot
        if let Some(oneshot) = mapping.get("oneshot").and_then(|v| v.as_mapping()) {
            if let Some(sys_prompt) = oneshot.get("systemPrompt").and_then(|v| v.as_str()) {
                config.oneshot.system_prompt = sys_prompt.to_string();
            }
        }
    }

    config
}

/// Load configuration by reading and merging `.ai/sebenza.yaml` and `.ai/sebenza.local.yaml`
pub fn load_config(dir: &str) -> ProjectConfig {
    let root = project_root(dir);
    let config_path = Path::new(&root).join(".ai").join("sebenza.yaml");
    let local_path = Path::new(&root).join(".ai").join("sebenza.local.yaml");

    let mut project_val = serde_yaml::Value::Mapping(serde_yaml::Mapping::new());
    if config_path.exists() {
        if let Ok(content) = fs::read_to_string(config_path) {
            if let Ok(val) = serde_yaml::from_str::<serde_yaml::Value>(&content) {
                project_val = val;
            }
        }
    }

    let main_branch_configured = configured_main_branch(&project_val);
    let mut config = parse_project_config(project_val);
    if !main_branch_configured {
        config.workspace.main_branch = detect_main_branch(&root);
    }

    // Apply local overlay if present
    if local_path.exists() {
        if let Ok(content) = fs::read_to_string(local_path) {
            if let Ok(local_val) = serde_yaml::from_str::<serde_yaml::Value>(&content) {
                if let Some(local_map) = local_val.as_mapping() {
                    // Local workspace worktreeRoot overlay
                    if let Some(workspace) = local_map.get("workspace").and_then(|v| v.as_mapping())
                    {
                        if let Some(worktree_root) =
                            workspace.get("worktreeRoot").and_then(|v| v.as_str())
                        {
                            config.workspace.worktree_root = worktree_root.to_string();
                        }
                        if let Some(auto_pull) =
                            workspace.get("autoPull").and_then(|v| v.as_mapping())
                        {
                            if let Some(enabled) =
                                auto_pull.get("enabled").and_then(|v| v.as_bool())
                            {
                                config.workspace.auto_pull.enabled = enabled;
                            }
                            if let Some(interval) =
                                auto_pull.get("intervalSeconds").and_then(|v| v.as_u64())
                            {
                                if interval >= 30 {
                                    config.workspace.auto_pull.interval_seconds = interval;
                                }
                            }
                        }
                    }

                    // Local profiles overlay (add or replace)
                    if let Some(profiles_val) = local_map.get("profiles") {
                        if let Ok(local_profiles) = serde_yaml::from_value::<
                            IndexMap<String, ProfileConfig>,
                        >(profiles_val.clone())
                        {
                            for (name, prof) in local_profiles {
                                config.profiles.insert(name, prof);
                            }
                        }
                    }

                    // Local custom agents overlay
                    if let Some(agents_val) = local_map.get("agents") {
                        if let Ok(local_agents) = serde_yaml::from_value::<
                            HashMap<String, CustomAgentConfig>,
                        >(agents_val.clone())
                        {
                            for (id, agent) in local_agents {
                                config.agents.insert(id, agent);
                            }
                        }
                    }

                    // Local launchers overlay
                    if let Some(launchers_val) = local_map.get("launchers") {
                        if let Ok(local_launchers) = serde_yaml::from_value::<
                            HashMap<String, LauncherConfig>,
                        >(launchers_val.clone())
                        {
                            for (id, launcher) in local_launchers {
                                config.launchers.insert(id, launcher);
                            }
                        }
                    }

                    // Local integrations overlay
                    if let Some(integrations) =
                        local_map.get("integrations").and_then(|v| v.as_mapping())
                    {
                        if let Some(github) =
                            integrations.get("github").and_then(|v| v.as_mapping())
                        {
                            if let Some(auto_remove) =
                                github.get("autoRemoveOnMerge").and_then(|v| v.as_bool())
                            {
                                config.integrations.github.auto_remove_on_merge = auto_remove;
                            }
                        }
                    }

                    // Local lifecycle hooks overlay
                    if let Some(hooks) =
                        local_map.get("lifecycleHooks").and_then(|v| v.as_mapping())
                    {
                        let local_post = hooks.get("postCreate").and_then(|v| v.as_str());
                        let local_pre = hooks.get("preRemove").and_then(|v| v.as_str());

                        config.lifecycle_hooks.post_create = merge_hook_command(
                            config.lifecycle_hooks.post_create.as_deref(),
                            local_post,
                        );
                        config.lifecycle_hooks.pre_remove = merge_hook_command(
                            config.lifecycle_hooks.pre_remove.as_deref(),
                            local_pre,
                        );
                    }
                }
            }
        }
    }

    // Global launchers (~/.ai/sebenza.yaml) apply to every project; a project
    // or local `launchers` entry with the same id overrides the global one.
    for (id, launcher) in global_launchers() {
        config.launchers.entry(id).or_insert(launcher);
    }

    config
}

/// Machine-wide launchers from `~/.ai/sebenza.yaml` (`launchers:` map), shown
/// in every project's "Open in…" menu. Editor choice is a per-user preference,
/// not project-specific. Best-effort: missing/malformed file → none.
fn global_launchers() -> HashMap<String, LauncherConfig> {
    let Ok(home) = std::env::var("HOME") else {
        return HashMap::new();
    };
    let path = Path::new(&home).join(".ai").join("sebenza.yaml");
    let Ok(content) = fs::read_to_string(&path) else {
        return HashMap::new();
    };
    serde_yaml::from_str::<serde_yaml::Value>(&content)
        .ok()
        .and_then(|val| {
            val.as_mapping()
                .and_then(|m| m.get("launchers"))
                .and_then(|v| {
                    serde_yaml::from_value::<HashMap<String, LauncherConfig>>(v.clone()).ok()
                })
        })
        .unwrap_or_default()
}

/// A `systemAgent` block the daemon refuses to start with.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("systemAgent: {0}")]
pub struct SystemAgentConfigError(pub String);

/// Validate a `systemAgent` block. `None` is the disabled default. Only
/// `claude` is accepted as the agent: grok, codex and opencode cannot be held
/// to read-only tools headlessly (SA-R2), so naming one is a startup error
/// rather than a silent fallback.
pub fn parse_system_agent_config(
    raw: Option<&serde_yaml::Value>,
) -> std::result::Result<SystemAgentConfig, SystemAgentConfigError> {
    let err = |msg: String| Err(SystemAgentConfigError(msg));
    let mut config = SystemAgentConfig::default();
    let Some(raw) = raw else {
        return Ok(config);
    };
    let Some(map) = raw.as_mapping() else {
        return err("must be a mapping".to_string());
    };
    config.enabled = true;
    for (key, value) in map {
        let Some(key) = key.as_str() else {
            return err("keys must be strings".to_string());
        };
        let text = || value.as_str().map(str::trim).filter(|s| !s.is_empty());
        let bounded = |min: u64, max: u64| {
            value
                .as_u64()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| {
                    SystemAgentConfigError(format!("{key} must be a whole number {min}-{max}"))
                })
        };
        match key {
            "enabled" => {
                config.enabled = value.as_bool().ok_or_else(|| {
                    SystemAgentConfigError("enabled must be true or false".to_string())
                })?;
            }
            "agent" => match text() {
                Some("claude") => config.agent = SystemAgentKind::Claude,
                Some(other @ ("grok" | "codex" | "opencode")) => {
                    return err(format!(
                        "agent {other} is not supported; only claude can run as the system \
                         agent, because it can be held to read-only tools headlessly"
                    ));
                }
                Some(other) => {
                    return err(format!("unknown agent {other:?}; only claude is supported"));
                }
                None => return err("agent must be a string".to_string()),
            },
            "model" => config.model = text().map(str::to_string),
            "maxConcurrent" => config.max_concurrent = bounded(1, 16)? as usize,
            "timeoutSecs" => config.timeout_secs = bounded(1, 3600)?,
            "turnCap" => config.turn_cap = bounded(1, 1000)? as u32,
            "binary" => {
                config.binary = Some(
                    text()
                        .ok_or_else(|| {
                            SystemAgentConfigError("binary must be a non-empty path".to_string())
                        })?
                        .to_string(),
                );
            }
            other => return err(format!("unknown key {other:?}")),
        }
    }
    Ok(config)
}

/// The machine-wide `systemAgent` block from `~/.ai/sebenza.yaml`. The inbox is
/// global, so its agent is configured once per machine, beside the launchers.
pub fn load_system_agent_config() -> std::result::Result<SystemAgentConfig, SystemAgentConfigError>
{
    let Ok(home) = std::env::var("HOME") else {
        return Ok(SystemAgentConfig::default());
    };
    load_system_agent_config_from(&Path::new(&home).join(".ai").join("sebenza.yaml"))
}

/// [`load_system_agent_config`] over an explicit file. A missing file is the
/// default; a file that is not YAML is an error, since it may hold the block.
pub fn load_system_agent_config_from(
    path: &Path,
) -> std::result::Result<SystemAgentConfig, SystemAgentConfigError> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SystemAgentConfig::default());
        }
        Err(e) => {
            return Err(SystemAgentConfigError(format!(
                "cannot read {}: {e}",
                path.display()
            )));
        }
    };
    let doc: serde_yaml::Value = serde_yaml::from_str(&content).map_err(|e| {
        SystemAgentConfigError(format!("{} is not valid YAML: {e}", path.display()))
    })?;
    parse_system_agent_config(doc.as_mapping().and_then(|m| m.get("systemAgent")))
}

/// The machine-wide `chat:` block from `~/.ai/sebenza.yaml`. An `enabled`
/// key is rejected: no config value can turn chat on.
pub fn load_chat_config() -> std::result::Result<crate::domain::config::ChatConfig, String> {
    load_chat_config_from(&global_config_path())
}

pub fn load_chat_config_from(
    path: &Path,
) -> std::result::Result<crate::domain::config::ChatConfig, String> {
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let doc: serde_yaml::Value =
        serde_yaml::from_str(&content).map_err(|e| format!("not valid YAML: {e}"))?;
    let Some(block) = doc.as_mapping().and_then(|m| m.get("chat")) else {
        return Ok(Default::default());
    };
    if block.get("enabled").is_some() {
        return Err("chat: there is no enabled key; the capability probe decides".to_string());
    }
    serde_yaml::from_value(block.clone()).map_err(|e| format!("chat: {e}"))
}

/// The machine-wide `remoteDiagrams:` block from `~/.ai/sebenza.yaml`.
pub fn load_remote_diagrams() -> RemoteDiagramsSetting {
    load_remote_diagrams_from(&global_config_path())
}

/// [`load_remote_diagrams`] over an explicit file. Any mistake is an
/// `Invalid` setting whose reason names the fix and quotes nothing, in case
/// a credential was pasted into the block.
pub fn load_remote_diagrams_from(path: &Path) -> RemoteDiagramsSetting {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return RemoteDiagramsSetting::NotConfigured;
        }
        Err(_) => return RemoteDiagramsSetting::Invalid("the settings cannot be read".into()),
    };
    let Ok(doc) = serde_yaml::from_str::<serde_yaml::Value>(&content) else {
        return RemoteDiagramsSetting::Invalid("the settings are not valid YAML".into());
    };
    match doc.as_mapping().and_then(|m| m.get("remoteDiagrams")) {
        None => RemoteDiagramsSetting::NotConfigured,
        Some(block) => match parse_remote_diagrams(block) {
            Ok(config) => RemoteDiagramsSetting::Configured(config),
            Err(reason) => RemoteDiagramsSetting::Invalid(format!("remoteDiagrams {reason}")),
        },
    }
}

fn parse_remote_diagrams(
    block: &serde_yaml::Value,
) -> std::result::Result<RemoteDiagramsConfig, &'static str> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Block {
        bucket: Option<String>,
        #[serde(default)]
        prefix: String,
        #[serde(default)]
        display_name: String,
    }
    if block.is_null() {
        return Err("names no bucket");
    }
    let block: Block = serde_yaml::from_value(block.clone())
        .map_err(|_| "takes only bucket, prefix and displayName, each as text")?;
    let bucket = block.bucket.ok_or("names no bucket")?;
    if !is_bucket_name(&bucket) {
        return Err("has a bucket that is not a Cloud Storage bucket name; leave out gs://");
    }
    if !is_object_prefix(&block.prefix) {
        return Err("has a prefix that is not plain folder names separated by /");
    }
    if block.display_name.len() > 200 || block.display_name.chars().any(is_unsafe_char) {
        return Err("has a displayName that is too long or has hidden characters");
    }
    Ok(RemoteDiagramsConfig {
        space: Space {
            bucket,
            prefix: block.prefix,
        },
        display_name: block.display_name.trim().to_string(),
    })
}

fn is_bucket_name(name: &str) -> bool {
    let edge = |b: Option<u8>| b.is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    (3..=222).contains(&name.len())
        && edge(name.bytes().next())
        && edge(name.bytes().last())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
}

fn is_object_prefix(prefix: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    prefix.is_empty()
        || (prefix.len() <= 200
            && prefix.split('/').all(|part| {
                !part.is_empty() && !matches!(part, "." | "..") && part.bytes().all(plain)
            }))
}

/// The machine-wide `notify:` block from `~/.ai/sebenza.yaml`. Missing file
/// or block is the default; a block of the wrong shape is an error.
pub fn load_notify_config() -> std::result::Result<crate::domain::config::NotifyConfig, String> {
    load_notify_config_from(&global_config_path())
}

pub fn load_notify_config_from(
    path: &Path,
) -> std::result::Result<crate::domain::config::NotifyConfig, String> {
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let doc: serde_yaml::Value =
        serde_yaml::from_str(&content).map_err(|e| format!("not valid YAML: {e}"))?;
    let Some(block) = doc.as_mapping().and_then(|m| m.get("notify")) else {
        return Ok(Default::default());
    };
    let cfg: crate::domain::config::NotifyConfig =
        serde_yaml::from_value(block.clone()).map_err(|e| format!("notify: {e}"))?;
    if cfg.max_attempts == 0 || cfg.poll_secs == 0 {
        return Err("notify: maxAttempts and pollSecs must be at least 1".to_string());
    }
    Ok(cfg)
}

/// The machine-wide `factory:` block from `~/.ai/sebenza.yaml`.
pub fn load_factory_config() -> std::result::Result<
    crate::domain::factory::FactoryConfig,
    crate::domain::factory::FactoryConfigError,
> {
    load_factory_config_from(&global_config_path())
}

/// `~/.ai/sebenza.yaml`, the machine-wide configuration file.
pub fn global_config_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    Path::new(&home).join(".ai").join("sebenza.yaml")
}

/// [`load_factory_config`] over an explicit file. A missing file or block is
/// the default; a block of the wrong shape is an error.
pub fn load_factory_config_from(
    path: &Path,
) -> std::result::Result<
    crate::domain::factory::FactoryConfig,
    crate::domain::factory::FactoryConfigError,
> {
    use crate::domain::factory::{FactoryConfigError, parse_factory_config};
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return parse_factory_config(None);
        }
        Err(e) => {
            return Err(FactoryConfigError::Invalid(format!(
                "cannot read {}: {e}",
                path.display()
            )));
        }
    };
    let doc: serde_yaml::Value = serde_yaml::from_str(&content).map_err(|e| {
        FactoryConfigError::Invalid(format!("{} is not valid YAML: {e}", path.display()))
    })?;
    parse_factory_config(doc.as_mapping().and_then(|m| m.get("factory")))
}

/// Validate `config` and write it as the `factory:` key of `path`, keeping
/// every other key. The file is written temp-then-rename and left 0600. A
/// refused config writes nothing.
/// Copy the file-only role settings
/// ([`crate::domain::factory::ROLE_SETTING_KEYS`]) from the factory block on
/// disk onto the block about to be written, for every role still present.
/// They are edited in the file, so a save from the dashboard must not drop
/// them.
fn keep_role_settings(old: Option<&serde_yaml::Value>, new: &mut serde_yaml::Value) {
    use crate::domain::factory::ROLE_SETTING_KEYS;
    let Some(old) = old else { return };
    for level in ["solution", "project"] {
        let Some(old_roles) = old.get(level).and_then(|v| v.as_mapping()) else {
            continue;
        };
        for (role, old_entry) in old_roles {
            let Some(entry) = new
                .get_mut(level)
                .and_then(|l| l.get_mut(role))
                .and_then(|e| e.as_mapping_mut())
            else {
                continue;
            };
            for key in ROLE_SETTING_KEYS {
                if let Some(v) = old_entry.get(key) {
                    entry.insert(key.into(), v.clone());
                }
            }
        }
    }
}

/// Keep the file's `diagrams:` block when the block being saved has none: the
/// dashboard's form does not show it.
fn keep_diagrams(old: Option<&serde_yaml::Value>, new: &mut serde_yaml::Value) {
    let Some(diagrams) = old.and_then(|o| o.get("diagrams")) else {
        return;
    };
    if let Some(new) = new.as_mapping_mut()
        && !new.contains_key("diagrams")
    {
        new.insert("diagrams".into(), diagrams.clone());
    }
}

pub fn save_factory_config_to(
    path: &Path,
    config: &crate::domain::factory::FactoryConfig,
) -> std::result::Result<(), crate::domain::factory::FactoryConfigError> {
    use crate::domain::factory::FactoryConfigError;
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    config.validate()?;
    let io = |e: std::io::Error| FactoryConfigError::Invalid(format!("{}: {e}", path.display()));
    let mut doc = match fs::read_to_string(path) {
        Ok(text) => serde_yaml::from_str::<serde_yaml::Value>(&text).map_err(|e| {
            FactoryConfigError::Invalid(format!("{} is not valid YAML: {e}", path.display()))
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            serde_yaml::Value::Mapping(Default::default())
        }
        Err(e) => return Err(io(e)),
    };
    if doc.is_null() {
        doc = serde_yaml::Value::Mapping(Default::default());
    }
    let Some(map) = doc.as_mapping_mut() else {
        return Err(FactoryConfigError::Invalid(format!(
            "{} is not a YAML mapping",
            path.display()
        )));
    };
    let mut value =
        serde_yaml::to_value(config).map_err(|e| FactoryConfigError::Invalid(e.to_string()))?;
    keep_role_settings(map.get("factory"), &mut value);
    keep_diagrams(map.get("factory"), &mut value);
    map.insert("factory".into(), value);
    let text =
        serde_yaml::to_string(&doc).map_err(|e| FactoryConfigError::Invalid(e.to_string()))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io)?;
    }
    let tmp = path.with_extension("yaml.tmp");
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(io)?;
    f.write_all(text.as_bytes()).map_err(io)?;
    f.sync_all().map_err(io)?;
    fs::rename(&tmp, path).map_err(io)?;
    Ok(())
}

fn read_local_config_document(root: &str) -> (PathBuf, serde_yaml::Value) {
    let local_path = Path::new(root).join(".ai").join("sebenza.local.yaml");
    let mut doc = serde_yaml::Value::Mapping(serde_yaml::Mapping::new());

    if local_path.exists() {
        if let Ok(content) = fs::read_to_string(&local_path) {
            if let Ok(parsed) = serde_yaml::from_str(&content) {
                doc = parsed;
            }
        }
    }

    (local_path, doc)
}

/// Persist local config document to file
fn write_local_config_document(path: &Path, doc: &serde_yaml::Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let content = serde_yaml::to_string(doc)?;
    fs::write(path, content)?;
    Ok(())
}

pub fn persist_local_github_config(dir: &str, auto_remove: Option<bool>) -> Result<()> {
    let root = project_root(dir);
    let (local_path, mut doc) = read_local_config_document(&root);

    let doc_map = doc
        .as_mapping_mut()
        .ok_or_else(|| anyhow!("Invalid YAML format"))?;

    let integrations = doc_map
        .entry(serde_yaml::Value::String("integrations".to_string()))
        .or_insert_with(|| serde_yaml::Value::Mapping(serde_yaml::Mapping::new()))
        .as_mapping_mut()
        .ok_or_else(|| anyhow!("Integrations is not a mapping"))?;

    let github = integrations
        .entry(serde_yaml::Value::String("github".to_string()))
        .or_insert_with(|| serde_yaml::Value::Mapping(serde_yaml::Mapping::new()))
        .as_mapping_mut()
        .ok_or_else(|| anyhow!("Github is not a mapping"))?;

    if let Some(val) = auto_remove {
        github.insert(
            serde_yaml::Value::String("autoRemoveOnMerge".to_string()),
            serde_yaml::Value::Bool(val),
        );
    }

    write_local_config_document(&local_path, &doc)?;
    Ok(())
}

pub fn persist_local_custom_agent(
    dir: &str,
    agent_id: &str,
    agent: &CustomAgentConfig,
) -> Result<()> {
    let root = project_root(dir);
    let (local_path, mut doc) = read_local_config_document(&root);

    let doc_map = doc
        .as_mapping_mut()
        .ok_or_else(|| anyhow!("Invalid YAML format"))?;

    let agents = doc_map
        .entry(serde_yaml::Value::String("agents".to_string()))
        .or_insert_with(|| serde_yaml::Value::Mapping(serde_yaml::Mapping::new()))
        .as_mapping_mut()
        .ok_or_else(|| anyhow!("Agents is not a mapping"))?;

    let serialized_agent = serde_yaml::to_value(agent)?;
    agents.insert(
        serde_yaml::Value::String(agent_id.to_string()),
        serialized_agent,
    );

    write_local_config_document(&local_path, &doc)?;
    Ok(())
}

pub fn remove_local_custom_agent(dir: &str, agent_id: &str) -> Result<()> {
    let root = project_root(dir);
    let (local_path, mut doc) = read_local_config_document(&root);

    if let Some(doc_map) = doc.as_mapping_mut() {
        if let Some(agents) = doc_map.get_mut("agents").and_then(|v| v.as_mapping_mut()) {
            agents.remove(&serde_yaml::Value::String(agent_id.to_string()));
            if agents.is_empty() {
                doc_map.remove("agents");
            }
        }
    }

    write_local_config_document(&local_path, &doc)?;
    Ok(())
}

#[cfg(test)]
mod main_branch_tests {
    use super::*;

    fn git(args: &[&str], dir: &Path) {
        let ok = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    fn repo(name: &str, initial_branch: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sebenza-main-branch-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        git(&["init", "-q", "-b", initial_branch], &dir);
        git(
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "init",
            ],
            &dir,
        );
        dir
    }

    #[test]
    fn a_master_repo_without_config_uses_master() {
        let dir = repo("master", "master");
        let config = load_config(dir.to_str().unwrap());
        assert_eq!(config.workspace.main_branch, "master");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_configured_main_branch_wins_over_detection() {
        let dir = repo("configured", "master");
        fs::create_dir_all(dir.join(".ai")).unwrap();
        fs::write(
            dir.join(".ai/sebenza.yaml"),
            "workspace:\n  mainBranch: trunk\n",
        )
        .unwrap();
        let config = load_config(dir.to_str().unwrap());
        assert_eq!(config.workspace.main_branch, "trunk");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_remote_default_branch_keeps_its_slashes() {
        let dir = repo("remote-head", "master");
        git(
            &["update-ref", "refs/remotes/origin/release/2026", "HEAD"],
            &dir,
        );
        git(
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/release/2026",
            ],
            &dir,
        );
        assert_eq!(detect_main_branch(dir.to_str().unwrap()), "release/2026");
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod system_agent_config_tests {
    use super::*;

    fn parse(yaml: &str) -> std::result::Result<SystemAgentConfig, SystemAgentConfigError> {
        let val: serde_yaml::Value = serde_yaml::from_str(yaml).expect("yaml");
        parse_system_agent_config(Some(&val))
    }

    #[test]
    fn absent_block_is_the_disabled_default() {
        let cfg = parse_system_agent_config(None).expect("default");
        assert!(!cfg.enabled);
        assert_eq!(cfg.agent, SystemAgentKind::Claude);
        assert_eq!(cfg.max_concurrent, 2);
        assert_eq!(cfg.timeout_secs, 120);
        assert_eq!(cfg.turn_cap, 40);
        assert_eq!(cfg.model, None);
        assert_eq!(cfg.binary, None);
    }

    #[test]
    fn a_block_without_enabled_turns_the_agent_on_with_defaults() {
        let cfg = parse("agent: claude\n").expect("ok");
        assert!(cfg.enabled);
        assert_eq!(cfg.max_concurrent, 2);
        assert_eq!(cfg.timeout_secs, 120);
        assert_eq!(cfg.turn_cap, 40);
    }

    #[test]
    fn every_field_is_read() {
        let cfg = parse(
            "enabled: false\nagent: claude\nmodel: ' claude-sonnet-4-5 '\nmaxConcurrent: 3\n\
             timeoutSecs: 30\nturnCap: 5\nbinary: /tmp/stub-agent.sh\n",
        )
        .expect("ok");
        assert_eq!(
            cfg,
            SystemAgentConfig {
                enabled: false,
                agent: SystemAgentKind::Claude,
                model: Some("claude-sonnet-4-5".into()),
                max_concurrent: 3,
                timeout_secs: 30,
                turn_cap: 5,
                binary: Some("/tmp/stub-agent.sh".into()),
            }
        );
    }

    // TS-16 / TS-35: only claude can be restricted to read-only, non-yolo
    // headless runs, so the other built-ins are a startup error, not a fallback.
    #[test]
    fn grok_codex_and_opencode_are_rejected_as_the_system_agent() {
        for agent in ["grok", "codex", "opencode"] {
            let err = parse(&format!("agent: {agent}\n")).expect_err(agent);
            assert!(err.0.contains(agent), "{err}");
            assert!(err.0.contains("claude"), "{err}");
        }
        assert!(parse("agent: my-custom\n").is_err());
    }

    #[test]
    fn out_of_range_limits_and_unknown_keys_are_rejected() {
        for yaml in [
            "maxConcurrent: 0\n",
            "timeoutSecs: 0\n",
            "turnCap: 0\n",
            "maxConcurrent: lots\n",
            "enabled: maybe\n",
            "binary: ''\n",
            "maxConcurent: 2\n",
        ] {
            assert!(parse(yaml).is_err(), "{yaml}");
        }
        let not_a_map: serde_yaml::Value = serde_yaml::from_str("- claude").unwrap();
        assert!(parse_system_agent_config(Some(&not_a_map)).is_err());
    }

    #[test]
    fn loads_from_a_file_and_treats_a_missing_file_as_default() {
        let dir = std::env::temp_dir().join(format!("sebenza-sa-config-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sebenza.yaml");
        assert!(!load_system_agent_config_from(&path).unwrap().enabled);

        fs::write(&path, "launchers: {}\nsystemAgent:\n  turnCap: 7\n").unwrap();
        let cfg = load_system_agent_config_from(&path).unwrap();
        assert!(cfg.enabled);
        assert_eq!(cfg.turn_cap, 7);

        fs::write(&path, "systemAgent:\n  agent: grok\n").unwrap();
        assert!(load_system_agent_config_from(&path).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod factory_config_tests {
    use super::*;
    use crate::domain::factory::{FactoryConfig, FactoryConfigError};
    use crate::domain::solution::AgentProfile;
    use std::os::unix::fs::PermissionsExt;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sebenza-factory-cfg-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("sebenza.yaml")
    }

    #[test]
    fn a_missing_file_or_block_is_the_default() {
        let path = temp("missing");
        assert_eq!(
            load_factory_config_from(&path).unwrap(),
            FactoryConfig::default()
        );
        fs::write(&path, "launchers: {}\n").unwrap();
        assert_eq!(
            load_factory_config_from(&path).unwrap(),
            FactoryConfig::default()
        );
    }

    #[test]
    fn save_keeps_other_keys_and_is_owner_only() {
        let path = temp("save");
        fs::write(&path, "systemAgent:\n  model: opus\nlaunchers: {}\n").unwrap();
        let mut cfg = FactoryConfig::default();
        cfg.solution.reviewer = Some(AgentProfile::new("codex", None));
        save_factory_config_to(&path, &cfg).unwrap();
        assert_eq!(load_factory_config_from(&path).unwrap(), cfg);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("systemAgent"), "other keys survive:\n{text}");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!path.with_extension("yaml.tmp").exists());
    }

    // TS-18 (save half): a reviewer equal to the designer is refused on save
    // and nothing is written.
    #[test]
    fn a_dependent_reviewer_is_refused_on_save() {
        let path = temp("refuse");
        fs::write(&path, "launchers: {}\n").unwrap();
        let before = fs::read_to_string(&path).unwrap();
        let mut cfg = FactoryConfig::default();
        cfg.solution.reviewer = Some(AgentProfile::new("claude", None));
        let err = save_factory_config_to(&path, &cfg).unwrap_err();
        assert_eq!(err.code(), "not_independent");
        assert!(matches!(err, FactoryConfigError::NotIndependent { .. }));
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    // TS-76: the per-role flag lives in the file; a dashboard save of the
    // profiles keeps it for roles that remain, and drops it with the role.
    #[test]
    fn save_keeps_accept_unverified_history() {
        let path = temp("settings");
        fs::write(
            &path,
            "factory:\n  solution:\n    reviewer: { agent: codex, accept_unverified_history: true }\n    coordinator: { agent: codex, accept_unverified_history: true }\n",
        )
        .unwrap();
        let mut cfg = load_factory_config_from(&path).unwrap();
        assert!(
            cfg.role_settings("solution.reviewer")
                .accept_unverified_history
        );
        cfg.solution.coordinator = None;
        save_factory_config_to(&path, &cfg).unwrap();
        let reloaded = load_factory_config_from(&path).unwrap();
        assert!(
            reloaded
                .role_settings("solution.reviewer")
                .accept_unverified_history
        );
        assert!(
            !reloaded
                .role_settings("solution.coordinator")
                .accept_unverified_history
        );
    }

    // FR-08 (track bpmn_diagram_notes_20261210): role budgets are file-only
    // keys too, so a dashboard save keeps them.
    #[test]
    fn save_keeps_role_budgets() {
        let path = temp("budgets");
        fs::write(
            &path,
            "factory:\n  solution:\n    designer: { agent: claude, context_window: 200000, max_output: 32000, tokenizer: bytes }\n",
        )
        .unwrap();
        let cfg = load_factory_config_from(&path).unwrap();
        save_factory_config_to(&path, &cfg).unwrap();
        let budget = load_factory_config_from(&path)
            .unwrap()
            .role_settings("solution.designer")
            .budget();
        assert_eq!(
            (budget.context_window, budget.max_output),
            (200_000, 32_000)
        );
    }

    // TS-33: the dashboard's form does not show the diagram helper, so a save
    // without it keeps the block, and one that names it replaces it.
    #[test]
    fn ts33_save_keeps_the_diagrams_block() {
        let path = temp("diagrams");
        fs::write(
            &path,
            "factory:\n  diagrams:\n    helper: { model: opus, timeout_secs: 60 }\n",
        )
        .unwrap();
        let mut cfg = FactoryConfig::default();
        cfg.solution.reviewer = Some(AgentProfile::new("codex", None));
        save_factory_config_to(&path, &cfg).unwrap();
        let mut kept = load_factory_config_from(&path).unwrap();
        assert_eq!(kept.solution, cfg.solution);
        let helper = kept.diagram_helper();
        assert_eq!(
            (helper.model.as_deref(), helper.timeout_secs),
            (Some("opus"), 60)
        );
        kept.diagrams = Some(Default::default());
        save_factory_config_to(&path, &kept).unwrap();
        let replaced = load_factory_config_from(&path).unwrap();
        assert_eq!(replaced.diagram_helper().timeout_secs, 180);
    }

    #[test]
    fn a_malformed_block_is_an_error() {
        let path = temp("bad");
        fs::write(&path, "factory:\n  solution: [1, 2]\n").unwrap();
        assert!(load_factory_config_from(&path).is_err());
    }
}

#[cfg(test)]
mod notify_config_tests {
    use super::*;

    #[test]
    fn notify_block_defaults_and_overrides() {
        let dir = std::env::temp_dir().join(format!("sebenza-notify-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("sebenza.yaml");
        let _ = fs::remove_file(&path);
        assert_eq!(load_notify_config_from(&path).unwrap().max_attempts, 6);
        fs::write(&path, "notify:\n  maxAttempts: 3\n").unwrap();
        let c = load_notify_config_from(&path).unwrap();
        assert_eq!((c.max_attempts, c.base_delay_secs, c.poll_secs), (3, 5, 30));
        fs::write(&path, "notify:\n  maxAttempts: 0\n").unwrap();
        assert!(load_notify_config_from(&path).is_err());
    }
}

#[cfg(test)]
mod chat_config_tests {
    use super::*;

    // TS-49 (config side): no config value can turn chat on.
    #[test]
    fn chat_block_has_no_enabled_switch() {
        let dir = std::env::temp_dir().join(format!("sebenza-chatcfg-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("sebenza.yaml");
        let _ = fs::remove_file(&path);
        assert_eq!(
            load_chat_config_from(&path).unwrap().max_handover_tokens,
            60_000
        );
        fs::write(&path, "chat:\n  maxTranscriptTokens: 100\n").unwrap();
        assert_eq!(
            load_chat_config_from(&path).unwrap().max_transcript_tokens,
            100
        );
        fs::write(&path, "chat:\n  enabled: true\n").unwrap();
        assert!(load_chat_config_from(&path).is_err());
    }
}

#[cfg(test)]
mod remote_diagrams_tests {
    use super::*;

    fn load(yaml: &str) -> RemoteDiagramsSetting {
        let id = crate::util::id::random_ulid();
        let path = std::env::temp_dir().join(format!("sebenza-remote-config-{id}.yaml"));
        fs::write(&path, yaml).unwrap();
        let setting = load_remote_diagrams_from(&path);
        fs::remove_file(&path).unwrap();
        setting
    }

    fn reason(yaml: &str) -> String {
        match load(yaml) {
            RemoteDiagramsSetting::Invalid(reason) => reason,
            other => panic!("{yaml}: {other:?}"),
        }
    }

    #[test]
    fn ts04_no_file_or_block_is_not_configured() {
        let missing = load_remote_diagrams_from(Path::new("/nonexistent/sebenza.yaml"));
        assert_eq!(missing, RemoteDiagramsSetting::NotConfigured);
        for yaml in ["", "notify:\n  pollSecs: 5\n"] {
            assert_eq!(load(yaml), RemoteDiagramsSetting::NotConfigured);
        }
    }

    #[test]
    fn a_whole_block_is_read_and_only_the_bucket_is_needed() {
        let configured = |bucket: &str, prefix: &str, name: &str| {
            RemoteDiagramsSetting::Configured(RemoteDiagramsConfig {
                space: Space {
                    bucket: bucket.into(),
                    prefix: prefix.into(),
                },
                display_name: name.into(),
            })
        };
        assert_eq!(
            load("remoteDiagrams:\n  bucket: synthetic-bucket\n"),
            configured("synthetic-bucket", "", "")
        );
        assert_eq!(
            load(
                "remoteDiagrams:\n  bucket: synthetic-bucket\n  prefix: team/a\n  displayName: Ada L\n"
            ),
            configured("synthetic-bucket", "team/a", "Ada L")
        );
    }

    #[test]
    fn ts04_every_mistake_turns_remote_off_with_a_reason() {
        for bad in [
            "",
            " {}",
            " x",
            "\n  prefix: a",
            "\n  bucket: [a]",
            "\n  bucket: abc\n  buckt: x",
        ] {
            reason(&format!("remoteDiagrams:{bad}\n"));
        }
        for bucket in ["gs://abc", "ab", "Upper", "-abc", "a b c", "../abc"] {
            let said = reason(&format!("remoteDiagrams:\n  bucket: \"{bucket}\"\n"));
            assert!(said.contains("bucket name"), "{said}");
        }
        for prefix in ["/a", "a/", "a//b", "..", "a/../b", "a b", "a?b"] {
            let yaml = format!("remoteDiagrams:\n  bucket: abc\n  prefix: \"{prefix}\"\n");
            assert!(reason(&yaml).contains("prefix"));
        }
        reason("remoteDiagrams:\n  bucket: abc\n  displayName: \"a\\u202Eb\"\n");
        reason("remoteDiagrams: [unclosed\n");
    }

    #[test]
    fn a_reason_never_quotes_the_settings() {
        let secret = "SENTINEL-not-a-real-key";
        for yaml in [
            format!("remoteDiagrams: {secret}\n"),
            format!("remoteDiagrams:\n  bucket: {secret}\n"),
            format!("remoteDiagrams:\n  bucket: abc\n  key: {secret}\n"),
            format!("remoteDiagrams: [{secret}\n"),
        ] {
            assert!(!reason(&yaml).contains("SENTINEL"));
        }
    }
}
