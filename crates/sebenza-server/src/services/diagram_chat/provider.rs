//! What a helper turn would run, and where it would send text (UC-08a, TH-8).
//!
//! The helper ignores the user's own Claude settings files, so a provider or
//! sign-in chosen only there would be replaced without a word. Such a turn is
//! refused instead, with a message that names the variable to set. The
//! provider is worked out from the environment the child receives and the
//! administrator's settings, which the CLI always applies.

use crate::services::chat::gate::ChatGate;
use crate::services::role_runner::HELPER_AGENT;
use crate::services::standards_review::launcher::egress::provider_endpoint;
use crate::services::system_agent::isolation::child_env;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// The first `claude` proven to stay inside one folder (TS-39).
pub const MIN_VERSION: (u64, u64, u64) = (2, 1, 358);

/// The operating systems, as [`std::env::consts::OS`] names them, on which
/// TS-39 has passed. Any other refuses every message, and no setting changes
/// that: run TS-39 on a system before adding it.
const PROVEN_SYSTEMS: &[&str] = &["linux"];

/// Provider and sign-in variables the helper's child receives on top of the
/// ones every agent child does.
const HELPER_ENV: &[&str] = &[
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_VERTEX_BASE_URL",
    "ANTHROPIC_VERTEX_PROJECT_ID",
    "AWS_ACCESS_KEY_ID",
    "AWS_BEARER_TOKEN_BEDROCK",
    "AWS_CONFIG_FILE",
    "AWS_DEFAULT_REGION",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "AWS_SHARED_CREDENTIALS_FILE",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_SKIP_BEDROCK_AUTH",
    "CLAUDE_CODE_SKIP_VERTEX_AUTH",
    "CLOUD_ML_REGION",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_PROJECT",
];
/// Per-model Vertex regions, such as `VERTEX_REGION_CLAUDE_4_5_OPUS`.
const VERTEX_REGION_PREFIX: &str = "VERTEX_REGION_";
/// The provider and sign-in variables every agent child already receives.
const SHARED_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "AWS_PROFILE",
    "AWS_REGION",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
];
/// Providers the helper does not support: their variables are never passed on.
const UNSUPPORTED: &[&str] = &[
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_GATEWAY",
];
/// Any of these signs the child in without a settings file's helper program.
const CREDENTIALS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
];

/// Why the helper will not run. The messages name what to fix and never hold
/// a value from a settings file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HelperRefusal {
    #[error(
        "The helper does not run on this operating system yet: it is proven to stay inside its \
         folder on Linux only."
    )]
    UnprovenSystem,
    #[error("claude is not installed. Install version {} or later.", min_version())]
    NotInstalled,
    #[error(
        "The version of claude could not be read. Check that `claude --version` works where \
         Sebenza runs."
    )]
    VersionUnknown,
    #[error(
        "claude {0} cannot be confined to one folder. Update it to {min} or later.",
        min = min_version()
    )]
    TooOld(String),
    #[error(
        "Your Claude settings choose {0}, and the helper does not read them. Set {0} to the same \
         value in the environment Sebenza starts in, then restart Sebenza."
    )]
    UserSetting(String),
    #[error(
        "Your Claude settings sign in with apiKeyHelper, and the helper does not read them. Set \
         ANTHROPIC_API_KEY or ANTHROPIC_AUTH_TOKEN in the environment Sebenza starts in, then \
         restart Sebenza."
    )]
    SignInHelper,
    #[error("The helper does not support the provider that {0} chooses.")]
    Unsupported(&'static str),
    #[error("A Claude settings file could not be read, so the provider is unknown.")]
    SettingsUnreadable,
}

fn min_version() -> String {
    let (major, minor, patch) = MIN_VERSION;
    format!("{major}.{minor}.{patch}")
}

/// A program, environment and provider that were checked together. A turn runs
/// exactly these.
#[derive(Debug, Clone)]
pub struct HelperReady {
    /// The real file, with links resolved.
    pub binary: String,
    pub version: String,
    pub env: HashMap<String, String>,
    pub provider: String,
}

/// Where the helper's program, environment and settings come from.
#[derive(Debug, Clone)]
pub struct HelperHost {
    env: Vec<(String, String)>,
    managed_dir: PathBuf,
    system: &'static str,
}

impl HelperHost {
    /// This daemon's own environment and the machine's administrator settings.
    pub fn from_process() -> Self {
        let managed = match cfg!(target_os = "macos") {
            true => "/Library/Application Support/ClaudeCode",
            false => "/etc/claude-code",
        };
        Self::new(
            std::env::vars().collect(),
            managed.into(),
            std::env::consts::OS,
        )
    }

    /// A host with this environment, administrator settings folder and
    /// operating system.
    pub fn new(env: Vec<(String, String)>, managed_dir: PathBuf, system: &'static str) -> Self {
        Self {
            env,
            managed_dir,
            system,
        }
    }

    fn var(&self, name: &str) -> Option<&str> {
        self.env
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The operator's home folder.
    pub fn home(&self) -> PathBuf {
        PathBuf::from(self.var("HOME").unwrap_or("/root"))
    }

    /// The child's whole environment.
    fn child_env(&self) -> HashMap<String, String> {
        let mut env = child_env(self.env.clone());
        env.extend(
            self.env
                .iter()
                .filter(|(k, _)| {
                    HELPER_ENV.contains(&k.as_str()) || k.starts_with(VERTEX_REGION_PREFIX)
                })
                .cloned(),
        );
        env
    }

    /// The provider a turn started now would use.
    pub fn provider(&self) -> Result<String, HelperRefusal> {
        self.checked_provider(&self.child_env())
    }

    fn checked_provider(&self, env: &HashMap<String, String>) -> Result<String, HelperRefusal> {
        if !PROVEN_SYSTEMS.contains(&self.system) {
            return Err(HelperRefusal::UnprovenSystem);
        }
        let managed = self.managed_env()?;
        for name in UNSUPPORTED {
            if self.var(name).is_some_and(truthy) || managed.get(*name).is_some_and(|v| truthy(v)) {
                return Err(HelperRefusal::Unsupported(name));
            }
        }
        self.check_user_settings(env)?;
        let mut effective = env.clone();
        effective.extend(managed);
        Ok(provider_name(&effective))
    }

    /// Everything a turn needs, or why it may not run.
    pub async fn ready(&self) -> Result<HelperReady, HelperRefusal> {
        let env = self.child_env();
        let provider = self.checked_provider(&env)?;
        let binary = self.binary().ok_or(HelperRefusal::NotInstalled)?;
        let reported = ChatGate::read_version(&binary)
            .await
            .ok_or(HelperRefusal::VersionUnknown)?;
        let version = parse_version(&reported).ok_or(HelperRefusal::VersionUnknown)?;
        let (major, minor, patch) = version;
        let shown = format!("{major}.{minor}.{patch}");
        if version < MIN_VERSION {
            return Err(HelperRefusal::TooOld(shown));
        }
        Ok(HelperReady {
            binary,
            version: shown,
            env,
            provider,
        })
    }

    fn binary(&self) -> Option<String> {
        std::env::split_paths(self.var("PATH")?)
            .map(|dir| dir.join(HELPER_AGENT))
            .find(|p| p.is_file())
            .and_then(|p| p.canonicalize().ok())
            .map(|p| p.to_string_lossy().to_string())
    }

    /// The `env` blocks of the administrator's settings, later files winning.
    fn managed_env(&self) -> Result<HashMap<String, String>, HelperRefusal> {
        let mut files = vec![self.managed_dir.join("managed-settings.json")];
        let mut extra: Vec<PathBuf> =
            std::fs::read_dir(self.managed_dir.join("managed-settings.d"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect();
        extra.sort();
        files.extend(extra);
        let mut env = HashMap::new();
        for file in files {
            env.extend(settings_env(&read_settings(&file)?));
        }
        Ok(env)
    }

    /// Refuse a provider or sign-in that only the user's settings choose.
    fn check_user_settings(&self, env: &HashMap<String, String>) -> Result<(), HelperRefusal> {
        let dir = self
            .var("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| self.var("HOME").map(|home| Path::new(home).join(".claude")));
        let Some(dir) = dir else { return Ok(()) };
        let settings = read_settings(&dir.join("settings.json"))?;
        let mut chosen: Vec<_> = settings_env(&settings).into_iter().collect();
        chosen.sort();
        for (name, value) in chosen {
            if let Some(known) = UNSUPPORTED.iter().find(|u| **u == name) {
                if truthy(&value) {
                    return Err(HelperRefusal::Unsupported(known));
                }
            } else if !same_choice(&name, &value, env.get(&name)) {
                return Err(HelperRefusal::UserSetting(name));
            }
        }
        let signed_in = CREDENTIALS.iter().any(|c| env.contains_key(*c));
        if settings.get("apiKeyHelper").is_some() && !signed_in {
            return Err(HelperRefusal::SignInHelper);
        }
        Ok(())
    }
}

/// Whether the child ends up with what a user setting chose. Variables that
/// choose neither a provider nor a sign-in do not matter.
fn same_choice(name: &str, chosen: &str, child: Option<&String>) -> bool {
    let child = child.map(String::as_str).unwrap_or_default();
    match name {
        "CLAUDE_CODE_USE_BEDROCK" | "CLAUDE_CODE_USE_VERTEX" => truthy(chosen) == truthy(child),
        _ if HELPER_ENV.contains(&name)
            || SHARED_ENV.contains(&name)
            || name.starts_with(VERTEX_REGION_PREFIX) =>
        {
            chosen == child
        }
        _ => true,
    }
}

/// How the CLI reads a switch.
fn truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// A settings file as JSON; a missing file has no settings.
fn read_settings(path: &Path) -> Result<serde_json::Value, HelperRefusal> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|_| HelperRefusal::SettingsUnreadable),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Value::Null),
        Err(_) => Err(HelperRefusal::SettingsUnreadable),
    }
}

fn settings_env(settings: &serde_json::Value) -> HashMap<String, String> {
    let entries = settings.get("env").and_then(|e| e.as_object());
    entries
        .into_iter()
        .flatten()
        .map(|(k, v)| {
            let value = v.as_str().map_or_else(|| v.to_string(), str::to_string);
            (k.clone(), value)
        })
        .collect()
}

/// The agent and the service it sends to, without any credential.
fn provider_name(env: &HashMap<String, String>) -> String {
    let var = |name: &str| env.get(name).map(|v| v.trim()).filter(|v| !v.is_empty());
    let on = |name: &str| var(name).is_some_and(truthy);
    let at = |name: &str| {
        var(name)
            .map(|url| format!(" at {}", provider_endpoint(Some(url))))
            .unwrap_or_default()
    };
    if on("CLAUDE_CODE_USE_BEDROCK") {
        let region = var("AWS_REGION").or(var("AWS_DEFAULT_REGION"));
        let place = match (region, var("AWS_PROFILE")) {
            (Some(region), _) => region.to_string(),
            (None, Some(profile)) => format!("in the region of AWS profile {profile}"),
            (None, None) => "in its default region".to_string(),
        };
        let address = at("ANTHROPIC_BEDROCK_BASE_URL");
        return format!("{HELPER_AGENT} through Amazon Bedrock {place}{address}");
    }
    if on("CLAUDE_CODE_USE_VERTEX") {
        let regions: BTreeSet<&str> = env
            .iter()
            .filter(|(k, _)| *k == "CLOUD_ML_REGION" || k.starts_with(VERTEX_REGION_PREFIX))
            .map(|(_, v)| v.trim())
            .collect();
        let place = match regions.is_empty() {
            true => "in its default region".to_string(),
            false => regions.into_iter().collect::<Vec<_>>().join(", "),
        };
        let project = var("ANTHROPIC_VERTEX_PROJECT_ID").or(var("GOOGLE_CLOUD_PROJECT"));
        let project = project
            .map(|p| format!(", project {p}"))
            .unwrap_or_default();
        let address = at("ANTHROPIC_VERTEX_BASE_URL");
        return format!("{HELPER_AGENT} through Google Vertex AI {place}{project}{address}");
    }
    let host = provider_endpoint(var("ANTHROPIC_BASE_URL"));
    format!("{HELPER_AGENT} at {host}")
}

/// `2.1.358 (Claude Code)` as numbers.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split_whitespace().next()?.split('.');
    let version = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(version)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    const TESTDATA: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/services/role_runner/testdata"
    );

    /// A machine in a temporary folder: a home, a `PATH` with a stub
    /// `claude`, and administrator settings. Removed when dropped.
    pub(crate) struct Machine {
        pub dir: PathBuf,
        pub env: Vec<(String, String)>,
    }

    impl Machine {
        pub(crate) fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "sebenza-helper-host-{}",
                common::util::id::random_ulid()
            ));
            for sub in ["bin", "home/.claude", "managed/managed-settings.d"] {
                std::fs::create_dir_all(dir.join(sub)).unwrap();
            }
            let path = format!(
                "{}:{}",
                dir.join("bin").display(),
                std::env::var("PATH").unwrap()
            );
            let home = dir.join("home").display().to_string();
            let machine = Machine {
                dir,
                env: vec![("PATH".into(), path), ("HOME".into(), home)],
            };
            machine.install("stub-role.sh");
            machine
        }

        /// Point `claude` at a checked-in stub.
        pub(crate) fn install(&self, stub: &str) {
            let link = self.dir.join("bin/claude");
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(Path::new(TESTDATA).join(stub), link).unwrap();
        }

        pub(crate) fn set(&mut self, name: &str, value: &str) {
            self.env.push((name.into(), value.into()));
        }

        pub(crate) fn user_settings(&self, settings: serde_json::Value) {
            let file = self.dir.join("home/.claude/settings.json");
            std::fs::write(file, settings.to_string()).unwrap();
        }

        pub(crate) fn host(&self) -> HelperHost {
            self.host_on("linux")
        }

        /// The same machine under another operating system.
        pub(crate) fn host_on(&self, system: &'static str) -> HelperHost {
            HelperHost::new(self.env.clone(), self.dir.join("managed"), system)
        }
    }

    impl Drop for Machine {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn named(vars: &[(&str, &str)]) -> String {
        let mut m = Machine::new();
        for (k, v) in vars {
            m.set(k, v);
        }
        m.host().provider().unwrap()
    }

    // TS-27: exact names, without credentials.
    #[test]
    fn ts27_the_provider_is_named_from_the_childs_environment() {
        assert_eq!(named(&[]), "claude at api.anthropic.com:443");
        assert_eq!(
            named(&[(
                "ANTHROPIC_BASE_URL",
                "https://me:hunter2@Gate.example/v1?k=s"
            )]),
            "claude at gate.example:443"
        );
        let bedrock = ("CLAUDE_CODE_USE_BEDROCK", "1");
        for (vars, name) in [
            (vec![bedrock], "in its default region"),
            (vec![bedrock, ("AWS_REGION", "eu-west-1")], "eu-west-1"),
            (
                vec![bedrock, ("AWS_DEFAULT_REGION", "us-east-2")],
                "us-east-2",
            ),
            (
                vec![bedrock, ("AWS_PROFILE", "clinic")],
                "in the region of AWS profile clinic",
            ),
            (
                vec![
                    bedrock,
                    ("AWS_REGION", "eu-west-1"),
                    ("ANTHROPIC_BEDROCK_BASE_URL", "https://u:p@proxy.example"),
                ],
                "eu-west-1 at proxy.example:443",
            ),
        ] {
            assert_eq!(
                named(&vars),
                format!("claude through Amazon Bedrock {name}")
            );
        }
        assert_eq!(
            named(&[
                ("CLAUDE_CODE_USE_VERTEX", "true"),
                ("CLOUD_ML_REGION", "us-east5"),
                ("VERTEX_REGION_CLAUDE_4_5_OPUS", "europe-west1"),
                ("ANTHROPIC_VERTEX_PROJECT_ID", "p1"),
                ("ANTHROPIC_VERTEX_BASE_URL", "http://v.example"),
            ]),
            "claude through Google Vertex AI europe-west1, us-east5, project p1 at v.example:80"
        );
        assert_eq!(
            named(&[("CLAUDE_CODE_USE_BEDROCK", "0")]),
            "claude at api.anthropic.com:443"
        );
    }

    // TS-27: the administrator's settings decide; later files win.
    #[test]
    fn ts27_administrator_settings_name_the_provider() {
        let m = Machine::new();
        let write = |name: &str, url: &str| {
            let text = json!({"env": {"ANTHROPIC_BASE_URL": url}}).to_string();
            std::fs::write(m.dir.join("managed").join(name), text).unwrap();
        };
        write("managed-settings.json", "https://a.example");
        assert_eq!(m.host().provider().unwrap(), "claude at a.example:443");
        write("managed-settings.d/20.json", "https://c.example");
        write("managed-settings.d/10.json", "https://b.example");
        assert_eq!(m.host().provider().unwrap(), "claude at c.example:443");
        std::fs::write(m.dir.join("managed/managed-settings.json"), "{").unwrap();
        assert_eq!(m.host().provider(), Err(HelperRefusal::SettingsUnreadable));
    }

    #[test]
    fn the_child_gets_provider_variables_and_no_sebenza_ones() {
        let mut m = Machine::new();
        m.set("CLAUDE_CODE_OAUTH_TOKEN", "t");
        m.set("VERTEX_REGION_X", "r");
        m.set("SEBENZA_CONTROL_TOKEN", "no");
        m.set("GITHUB_TOKEN", "no");
        let env = m.host().child_env();
        assert_eq!(env["CLAUDE_CODE_OAUTH_TOKEN"], "t");
        assert_eq!(env["VERTEX_REGION_X"], "r");
        assert!(env.values().all(|v| v != "no"));
    }

    // TS-30: each refusing setting, once missing from the child's environment
    // and once different there. The same value in both is fine.
    #[test]
    fn ts30_a_choice_only_the_users_settings_make_is_refused() {
        for (name, value, other) in [
            ("CLAUDE_CODE_USE_BEDROCK", "1", "0"),
            ("CLAUDE_CODE_USE_VERTEX", "1", "0"),
            (
                "ANTHROPIC_BASE_URL",
                "https://a.example",
                "https://b.example",
            ),
            ("ANTHROPIC_BEDROCK_BASE_URL", "https://a.example", "x"),
            ("ANTHROPIC_VERTEX_BASE_URL", "https://a.example", "x"),
            ("AWS_REGION", "eu-west-1", "us-east-1"),
            ("CLOUD_ML_REGION", "eu-west-1", "us-east-1"),
            ("VERTEX_REGION_CLAUDE_4_5_OPUS", "eu-west-1", "us-east-1"),
            ("ANTHROPIC_VERTEX_PROJECT_ID", "p1", "p2"),
            ("AWS_PROFILE", "clinic", "home"),
            ("ANTHROPIC_API_KEY", "made-up-1", "made-up-2"),
            ("ANTHROPIC_AUTH_TOKEN", "made-up-1", "made-up-2"),
            ("CLAUDE_CODE_OAUTH_TOKEN", "made-up-1", "made-up-2"),
        ] {
            for child in [None, Some(other)] {
                let mut m = Machine::new();
                m.user_settings(json!({"env": {name: value}}));
                if let Some(child) = child {
                    m.set(name, child);
                }
                let refusal = m.host().provider().unwrap_err();
                assert_eq!(refusal, HelperRefusal::UserSetting(name.into()));
                let text = refusal.to_string();
                assert!(text.contains(name) && !text.contains("made-up"), "{text}");
            }
            let mut m = Machine::new();
            m.user_settings(json!({"env": {name: value}}));
            m.set(name, value);
            assert!(m.host().provider().is_ok(), "{name} set in both");
        }
    }

    #[test]
    fn ts30_a_sign_in_helper_needs_a_key_in_the_environment() {
        let mut m = Machine::new();
        m.user_settings(json!({"apiKeyHelper": "/bin/key"}));
        assert_eq!(m.host().provider(), Err(HelperRefusal::SignInHelper));
        m.set("ANTHROPIC_API_KEY", "made-up");
        assert!(m.host().provider().is_ok());
    }

    #[test]
    fn ts30_unsupported_providers_are_refused_wherever_they_are_chosen() {
        for name in UNSUPPORTED {
            let m = Machine::new();
            m.user_settings(json!({"env": {*name: "1"}}));
            assert_eq!(m.host().provider(), Err(HelperRefusal::Unsupported(name)));
            let mut m = Machine::new();
            m.set(name, "1");
            assert_eq!(m.host().provider(), Err(HelperRefusal::Unsupported(name)));
        }
    }

    #[test]
    fn settings_that_choose_nothing_are_ignored() {
        let mut m = Machine::new();
        m.user_settings(json!({"model": "opus", "env": {"MY_FLAG": "1", "N": 3}}));
        assert!(m.host().provider().is_ok());
        let other = m.dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("settings.json"), "not json").unwrap();
        m.set("CLAUDE_CONFIG_DIR", &other.display().to_string());
        assert_eq!(m.host().provider(), Err(HelperRefusal::SettingsUnreadable));
    }

    // TS-30: missing and old programs are refused, and the program checked is
    // the one run even when the link is moved afterwards.
    #[tokio::test]
    async fn ts30_only_a_proven_system_is_accepted() {
        let m = Machine::new();
        assert!(m.host_on("linux").ready().await.is_ok());
        for system in ["macos", "windows", "freebsd", "android", "Linux", ""] {
            let host = m.host_on(system);
            assert_eq!(host.provider(), Err(HelperRefusal::UnprovenSystem));
            let refused = host.ready().await.unwrap_err();
            assert_eq!(refused, HelperRefusal::UnprovenSystem, "{system:?}");
        }
        // The daemon's own host is judged by the system it was built for.
        assert_eq!(HelperHost::from_process().system, std::env::consts::OS);
    }

    #[tokio::test]
    async fn ts30_the_program_is_checked_and_pinned() {
        let mut m = Machine::new();
        let ready = m.host().ready().await.unwrap();
        assert_eq!(ready.version, "2.1.358");
        assert_eq!(ready.provider, "claude at api.anthropic.com:443");
        m.install("stub-old-claude.sh");
        assert!(ready.binary.ends_with("/testdata/stub-role.sh"));
        let refusal = m.host().ready().await.unwrap_err();
        assert_eq!(refusal, HelperRefusal::TooOld("2.1.357".into()));
        assert!(refusal.to_string().contains("2.1.358 or later"));
        m.env[0].1 = m.dir.join("home").display().to_string();
        assert_eq!(
            m.host().ready().await.unwrap_err(),
            HelperRefusal::NotInstalled
        );
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!(parse_version("2.1.358 (Claude Code)"), Some((2, 1, 358)));
        assert!(parse_version("2.10.0") > Some(MIN_VERSION));
        for bad in ["", "claude", "2.1", "2.1.x", "2.1.3.4"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }
}
