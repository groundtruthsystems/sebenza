//! The `factory:` block of `~/.ai/sebenza.yaml`: which agent and model play
//! each software-factory role, and the reviewer independence rule (BR-08).
//!
//! ```yaml
//! factory:
//!   solution:
//!     coordinator: { agent: claude, model: claude-opus-5-5 }
//!     designer:    { agent: claude, model: claude-opus-5-5 }
//!     reviewer:    { agent: codex }
//!   project:
//!     reviewer:    { agent: claude, model: claude-fable-5-2 }
//!   diagrams:
//!     helper:      { model: claude-opus-5-5, timeout_secs: 180 }
//! ```
//!
//! A per-item `factory:` override in the draft frontmatter wins over this
//! block, role by role ([`FactoryConfig::resolve`]).

use super::solution::{AgentProfile, FactoryOverrides};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Keys a role entry may carry besides `agent` and `model`. They are read
/// from the file only and kept there when the block is saved.
pub const ROLE_SETTING_KEYS: [&str; 4] = [
    "accept_unverified_history",
    "context_window",
    "max_output",
    "tokenizer",
];

/// The context window a solution role is given when its entry sets none
/// (Q8: conservative).
pub const DEFAULT_CONTEXT_WINDOW: u64 = 128_000;
/// The output a solution role may produce when its entry sets none (Q8).
pub const DEFAULT_MAX_OUTPUT: u64 = 16_384;

/// How a role's brief is counted against its budget.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Tokenizer {
    /// One token per byte: an upper bound for byte-level tokenizers.
    #[default]
    Bytes,
    /// The CLI's exact token-count API.
    Exact,
}

/// A solution role's budget (FR-06): its brief plus `max_output` must fit
/// in `context_window` tokens.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
pub struct RoleBudget {
    /// Tokens the role's model accepts, brief and output together.
    pub context_window: u64,
    /// Tokens kept free for the role's reply.
    pub max_output: u64,
    /// How the brief is counted.
    pub tokenizer: Tokenizer,
}

/// What each role CLI's tokenizer is known to support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenizerSupport {
    /// The factory agent (`claude`, `codex`, `grok`).
    pub agent: &'static str,
    /// Its tokens each cover at least one byte, so bytes bound the count.
    pub byte_level: bool,
    /// It exposes an exact token-count API Sebenza can call.
    pub exact_counter: bool,
}

/// The tokenizer table: every factory agent uses a byte-level BPE
/// vocabulary; none exposes a token counter Sebenza calls yet.
pub const TOKENIZER_SUPPORT: [TokenizerSupport; 3] = [
    TokenizerSupport {
        agent: "claude",
        byte_level: true,
        exact_counter: false,
    },
    TokenizerSupport {
        agent: "codex",
        byte_level: true,
        exact_counter: false,
    },
    TokenizerSupport {
        agent: "grok",
        byte_level: true,
        exact_counter: false,
    },
];

/// Per-role settings beyond the profile. A missing key takes the
/// conservative value (Q8).
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq, Default)]
pub struct RoleSettings {
    /// Let this role run on a CLI not proven to be kept out of the inbox
    /// store once note history exists (FR-18, T-NEW-10). Default `false`.
    pub accept_unverified_history: bool,
    /// `context_window` as the file sets it; see [`RoleSettings::budget`].
    pub context_window: Option<u64>,
    /// `max_output` as the file sets it.
    pub max_output: Option<u64>,
    /// `tokenizer` as the file sets it.
    pub tokenizer: Option<Tokenizer>,
}

impl RoleSettings {
    /// The role's budget, with [`DEFAULT_CONTEXT_WINDOW`],
    /// [`DEFAULT_MAX_OUTPUT`] and byte counting for whatever is unset.
    pub fn budget(&self) -> RoleBudget {
        RoleBudget {
            context_window: self.context_window.unwrap_or(DEFAULT_CONTEXT_WINDOW),
            max_output: self.max_output.unwrap_or(DEFAULT_MAX_OUTPUT),
            tokenizer: self.tokenizer.unwrap_or_default(),
        }
    }

    /// The warning owed for role `key` when its budget falls back to a
    /// default (Q8), naming the role and the missing keys.
    pub fn budget_warning(&self, key: &str) -> Option<String> {
        let missing: Vec<&str> = [
            ("context_window", self.context_window.is_none()),
            ("max_output", self.max_output.is_none()),
        ]
        .into_iter()
        .filter_map(|(k, unset)| unset.then_some(k))
        .collect();
        if missing.is_empty() {
            return None;
        }
        let b = self.budget();
        Some(format!(
            "factory: {key} sets no {}; using the defaults (context_window {}, max_output {})",
            missing.join(" or "),
            b.context_window,
            b.max_output
        ))
    }
}

/// The agents a factory role may run on.
pub const FACTORY_AGENTS: [&str; 3] = ["claude", "codex", "grok"];

/// Agents whose read-only enforcement is not yet verified by the conformance
/// tests (technical-architecture.md). They may coordinate, but never review.
/// None today: grok passed `conformance_grok_is_read_only`.
pub const UNVERIFIED_REVIEWER_AGENTS: [&str; 0] = [];

/// The agent a role runs on when nothing configures it.
pub const DEFAULT_ROLE_AGENT: &str = "claude";

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct SolutionProfiles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinator: Option<AgentProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designer: Option<AgentProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<AgentProfile>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct ProjectProfiles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<AgentProfile>,
}

/// The diagram helper's time limit per attempt when the file sets none.
pub const DEFAULT_HELPER_TIMEOUT_SECS: u64 = 180;
/// The longest time limit the diagram helper may be given.
pub const MAX_HELPER_TIMEOUT_SECS: u64 = 600;

/// `diagrams.helper`: the Diagrams page's chat helper. It names no agent
/// because the helper always runs `claude`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct HelperSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
}

/// The `diagrams:` block.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct DiagramProfiles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper: Option<HelperSettings>,
}

/// What the diagram helper runs with, defaults filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperProfile {
    /// `None` leaves the choice to the CLI.
    pub model: Option<String>,
    pub timeout_secs: u64,
}

/// The global role profiles. Round limits are constants
/// ([`super::solution::MAX_REVIEW_ROUNDS`]), not configuration.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct FactoryConfig {
    #[serde(default)]
    pub solution: SolutionProfiles,
    #[serde(default)]
    pub project: ProjectProfiles,
    /// Left out when unset, so a file that never named it stays readable by
    /// an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagrams: Option<DiagramProfiles>,
    /// `<level>.<role>` -> settings, from the file's role entries.
    #[serde(skip)]
    pub settings: BTreeMap<String, RoleSettings>,
}

/// Every role's profile for one item, after overrides. Reviewers stay
/// optional: an unset reviewer is refused at run, not guessed.
#[derive(Debug, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveProfiles {
    pub coordinator: AgentProfile,
    pub designer: AgentProfile,
    pub solution_reviewer: Option<AgentProfile>,
    pub project_reviewer: Option<AgentProfile>,
}

impl FactoryConfig {
    /// Apply an item's overrides role by role over this global block.
    pub fn resolve(&self, overrides: Option<&FactoryOverrides>) -> EffectiveProfiles {
        let o = overrides.cloned().unwrap_or_default();
        let fallback = || AgentProfile::new(DEFAULT_ROLE_AGENT, None);
        EffectiveProfiles {
            coordinator: o
                .coordinator
                .or_else(|| self.solution.coordinator.clone())
                .unwrap_or_else(fallback),
            designer: o
                .designer
                .or_else(|| self.solution.designer.clone())
                .unwrap_or_else(fallback),
            solution_reviewer: o
                .reviewer
                .solution
                .or_else(|| self.solution.reviewer.clone()),
            project_reviewer: o.reviewer.project.or_else(|| self.project.reviewer.clone()),
        }
    }

    /// The check run when this block is saved: every profile names a known
    /// agent, and every configured reviewer is independent where that can be
    /// judged now. See [`validate_profiles`].
    pub fn validate(&self) -> Result<(), FactoryConfigError> {
        self.check_helper()?;
        validate_profiles(&self.resolve(None))
    }

    fn check_helper(&self) -> Result<(), FactoryConfigError> {
        let Some(helper) = self.diagrams.as_ref().and_then(|d| d.helper.as_ref()) else {
            return Ok(());
        };
        if helper.model.as_ref().is_some_and(|m| m.trim().is_empty()) {
            return Err(FactoryConfigError::Invalid(
                "diagrams.helper.model must not be empty".into(),
            ));
        }
        if helper
            .timeout_secs
            .is_some_and(|t| !(1..=MAX_HELPER_TIMEOUT_SECS).contains(&t))
        {
            return Err(FactoryConfigError::Invalid(format!(
                "diagrams.helper.timeout_secs must be from 1 to {MAX_HELPER_TIMEOUT_SECS}"
            )));
        }
        Ok(())
    }

    /// The diagram helper's model and limit. Without its own model it uses
    /// the Coordinator's, when that also runs `claude`.
    pub fn diagram_helper(&self) -> HelperProfile {
        let own = self
            .diagrams
            .as_ref()
            .and_then(|d| d.helper.clone())
            .unwrap_or_default();
        let coordinator = self.resolve(None).coordinator;
        HelperProfile {
            model: own.model.or(match coordinator.agent.as_str() {
                "claude" => coordinator.model,
                _ => None,
            }),
            timeout_secs: own.timeout_secs.unwrap_or(DEFAULT_HELPER_TIMEOUT_SECS),
        }
    }

    /// The settings of role `key` (`solution.designer`, `project.reviewer`,
    /// ...), defaults where the file sets nothing.
    pub fn role_settings(&self, key: &str) -> RoleSettings {
        self.settings.get(key).copied().unwrap_or_default()
    }
}

/// Validate the profiles a save would leave in effect: known agents, and an
/// independent solution reviewer against the designer. The project reviewer is
/// checked for what it is on its own (not lightweight, not unverified); its
/// designer is the worktree's agent, so the full rule runs at review time
/// ([`check_independence`]).
pub fn validate_profiles(p: &EffectiveProfiles) -> Result<(), FactoryConfigError> {
    for (role, profile) in [
        ("coordinator", Some(&p.coordinator)),
        ("designer", Some(&p.designer)),
        ("solution reviewer", p.solution_reviewer.as_ref()),
        ("project reviewer", p.project_reviewer.as_ref()),
    ] {
        if let Some(profile) = profile {
            check_known_agent(role, profile)?;
        }
    }
    if let Some(r) = &p.solution_reviewer {
        check_independence(&p.designer, r).map_err(|e| FactoryConfigError::NotIndependent {
            level: "solution",
            reason: e,
        })?;
    }
    if let Some(r) = &p.project_reviewer {
        check_reviewer_alone(r).map_err(|e| FactoryConfigError::NotIndependent {
            level: "project",
            reason: e,
        })?;
    }
    Ok(())
}

fn check_known_agent(role: &str, p: &AgentProfile) -> Result<(), FactoryConfigError> {
    if FACTORY_AGENTS.contains(&p.agent.as_str()) {
        Ok(())
    } else {
        Err(FactoryConfigError::UnknownAgent {
            role: role.to_string(),
            agent: p.agent.clone(),
        })
    }
}

/// A `factory:` block or override the daemon refuses.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FactoryConfigError {
    #[error("factory: {0}")]
    Invalid(String),
    #[error("factory: {role} agent {agent:?} is not one of claude, codex, grok")]
    UnknownAgent { role: String, agent: String },
    /// 422 `not_independent`.
    #[error("factory: the {level} reviewer is not independent: {reason}")]
    NotIndependent {
        level: &'static str,
        reason: IndependenceError,
    },
}

impl FactoryConfigError {
    /// The API error code: `not_independent` for a reviewer refusal.
    pub fn code(&self) -> &'static str {
        match self {
            FactoryConfigError::NotIndependent { .. } => "not_independent",
            _ => "invalid_factory_config",
        }
    }
}

/// Why a reviewer may not review a designer's work (BR-08). Each says what to
/// change.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IndependenceError {
    #[error("no reviewer is configured")]
    NoReviewer,
    #[error("{model} is a lightweight model, which never reviews")]
    Lightweight { model: String },
    #[error(
        "{agent} cannot review: its read-only enforcement is unverified, so it may only coordinate"
    )]
    UnverifiedAgent { agent: String },
    #[error(
        "the reviewer is {agent} like the designer, so both models must be set explicitly and differ"
    )]
    ModelUnset { agent: String },
    #[error("the reviewer uses the designer's own agent and model ({agent} {model})")]
    SameModel { agent: String, model: String },
    #[error("{reviewer} is less capable than the designer's {designer}")]
    LessCapable { reviewer: String, designer: String },
    #[error(
        "the capability of {model} is unknown, so it cannot be shown to be at least as capable as the designer's model; pick a different agent or a known model"
    )]
    UnknownCapability { model: String },
}

/// How capable a model is, as far as independence cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModelTier {
    /// Never reviews (e.g. Haiku).
    Lightweight,
    Standard,
    Advanced,
    Frontier,
}

/// The capability table. Lightweight markers are recognised for any agent;
/// tiers above that are known for Claude's families. Anything else is
/// `None`, which the same-agent rule treats as unprovable.
pub fn model_tier(model: &str) -> Option<ModelTier> {
    let m = model.to_ascii_lowercase();
    const LIGHT: [&str; 5] = ["haiku", "mini", "nano", "flash", "lite"];
    if LIGHT.iter().any(|w| m.contains(w)) {
        return Some(ModelTier::Lightweight);
    }
    if m.contains("fable") {
        Some(ModelTier::Frontier)
    } else if m.contains("opus") {
        Some(ModelTier::Advanced)
    } else if m.contains("sonnet") {
        Some(ModelTier::Standard)
    } else {
        None
    }
}

/// The checks that need no designer: a lightweight model or an unverified
/// agent never reviews.
pub fn check_reviewer_alone(reviewer: &AgentProfile) -> Result<(), IndependenceError> {
    if UNVERIFIED_REVIEWER_AGENTS.contains(&reviewer.agent.as_str()) {
        return Err(IndependenceError::UnverifiedAgent {
            agent: reviewer.agent.clone(),
        });
    }
    if let Some(model) = &reviewer.model {
        if model_tier(model) == Some(ModelTier::Lightweight) {
            return Err(IndependenceError::Lightweight {
                model: model.clone(),
            });
        }
    }
    Ok(())
}

/// BR-08: the reviewer is independent of the designer when it runs on a
/// different agent, or on the same agent with both models set explicitly,
/// different, and the reviewer's at least as capable. A lightweight model or
/// an unverified agent never reviews.
pub fn check_independence(
    designer: &AgentProfile,
    reviewer: &AgentProfile,
) -> Result<(), IndependenceError> {
    check_reviewer_alone(reviewer)?;
    if !reviewer.agent.eq_ignore_ascii_case(&designer.agent) {
        return Ok(());
    }
    let (Some(rm), Some(dm)) = (&reviewer.model, &designer.model) else {
        return Err(IndependenceError::ModelUnset {
            agent: reviewer.agent.clone(),
        });
    };
    if rm.eq_ignore_ascii_case(dm) {
        return Err(IndependenceError::SameModel {
            agent: reviewer.agent.clone(),
            model: rm.clone(),
        });
    }
    let Some(rt) = model_tier(rm) else {
        return Err(IndependenceError::UnknownCapability { model: rm.clone() });
    };
    let Some(dt) = model_tier(dm) else {
        return Err(IndependenceError::UnknownCapability { model: dm.clone() });
    };
    if rt < dt {
        return Err(IndependenceError::LessCapable {
            reviewer: rm.clone(),
            designer: dm.clone(),
        });
    }
    Ok(())
}

/// The reviewer to run for a review, or why none may run: unset, or not
/// independent of `designer`.
pub fn reviewer_for(
    designer: &AgentProfile,
    reviewer: Option<&AgentProfile>,
) -> Result<AgentProfile, IndependenceError> {
    let reviewer = reviewer.ok_or(IndependenceError::NoReviewer)?;
    check_independence(designer, reviewer)?;
    Ok(reviewer.clone())
}

/// The reviewer/test agent a new worktree pairs with its work agent.
///
/// An explicitly `requested` reviewer must be a factory agent and independent
/// of `work` (BR-08), or the worktree is refused. With none requested, the
/// configured project reviewer is used when it is independent; otherwise the
/// worktree is created without one (`Ok(None)`) and the operator can set it
/// later, rather than failing a create the caller never asked to pair.
pub fn resolve_worktree_reviewer(
    work: &AgentProfile,
    requested: Option<&AgentProfile>,
    factory: &FactoryConfig,
) -> Result<Option<AgentProfile>, FactoryConfigError> {
    let normalized = |p: &AgentProfile| AgentProfile {
        agent: p.agent.trim().to_string(),
        model: p
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string),
    };
    match requested {
        Some(r) => {
            let r = normalized(r);
            check_known_agent("reviewer", &r)?;
            check_independence(work, &r).map_err(|e| FactoryConfigError::NotIndependent {
                level: "worktree",
                reason: e,
            })?;
            Ok(Some(r))
        }
        None => Ok(factory
            .project
            .reviewer
            .as_ref()
            .map(normalized)
            .filter(|r| check_known_agent("reviewer", r).is_ok())
            .filter(|r| check_independence(work, r).is_ok())),
    }
}

/// Parse a `factory:` block. `None` is the empty default (every role on
/// claude, no reviewers). Unknown keys and agents are errors; independence is
/// checked by [`FactoryConfig::validate`].
pub fn parse_factory_config(
    raw: Option<&serde_yaml::Value>,
) -> Result<FactoryConfig, FactoryConfigError> {
    let Some(raw) = raw else {
        return Ok(FactoryConfig::default());
    };
    if raw.is_null() {
        return Ok(FactoryConfig::default());
    }
    let mut config: FactoryConfig = serde_yaml::from_value(raw.clone())
        .map_err(|e| FactoryConfigError::Invalid(e.to_string()))?;
    // `AgentProfile` is lenient (it also reads draft frontmatter); the global
    // block is strict, so a typo is reported rather than ignored.
    for level in ["solution", "project"] {
        let roles = raw.get(level).and_then(|v| v.as_mapping());
        for (role, profile) in roles.into_iter().flatten() {
            let name = format!("{level}.{}", role.as_str().unwrap_or_default());
            for key in profile.as_mapping().into_iter().flat_map(|m| m.keys()) {
                let key = key.as_str().unwrap_or_default();
                if !matches!(key, "agent" | "model") && !ROLE_SETTING_KEYS.contains(&key) {
                    return Err(FactoryConfigError::Invalid(format!(
                        "{name}: unknown key {key:?}"
                    )));
                }
            }
            if let Some(settings) = parse_role_settings(&name, profile)? {
                config.settings.insert(name, settings);
            }
        }
    }
    config.check_helper()?;
    let p = config.resolve(None);
    for (role, profile) in [
        ("solution.coordinator", config.solution.coordinator.as_ref()),
        ("solution.designer", config.solution.designer.as_ref()),
        ("solution.reviewer", p.solution_reviewer.as_ref()),
        ("project.reviewer", p.project_reviewer.as_ref()),
    ] {
        if let Some(profile) = profile {
            check_known_agent(role, profile)?;
        }
    }
    Ok(config)
}

/// The settings on one role entry, or `None` if it sets none.
fn parse_role_settings(
    name: &str,
    entry: &serde_yaml::Value,
) -> Result<Option<RoleSettings>, FactoryConfigError> {
    if !ROLE_SETTING_KEYS.iter().any(|k| entry.get(k).is_some()) {
        return Ok(None);
    }
    let invalid =
        |key: &str, rule: &str| FactoryConfigError::Invalid(format!("{name}.{key} {rule}"));
    let accept = match entry.get("accept_unverified_history") {
        None => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| invalid("accept_unverified_history", "must be true or false"))?,
    };
    let positive = |key: &str| -> Result<Option<u64>, FactoryConfigError> {
        match entry.get(key) {
            None => Ok(None),
            Some(v) => v
                .as_u64()
                .filter(|n| *n > 0)
                .map(Some)
                .ok_or_else(|| invalid(key, "must be a positive whole number of tokens")),
        }
    };
    let settings = RoleSettings {
        accept_unverified_history: accept,
        context_window: positive("context_window")?,
        max_output: positive("max_output")?,
        tokenizer: parse_tokenizer(entry).map_err(|rule| invalid("tokenizer", rule))?,
    };
    let budget = settings.budget();
    if budget.max_output >= budget.context_window {
        return Err(invalid(
            "max_output",
            "must be smaller than the context_window",
        ));
    }
    let agent = entry
        .get("agent")
        .and_then(|a| a.as_str())
        .unwrap_or(DEFAULT_ROLE_AGENT);
    check_tokenizer(name, agent, budget.tokenizer, &TOKENIZER_SUPPORT)?;
    Ok(Some(settings))
}

fn parse_tokenizer(entry: &serde_yaml::Value) -> Result<Option<Tokenizer>, &'static str> {
    match entry.get("tokenizer").map(|v| v.as_str()) {
        None => Ok(None),
        Some(Some("bytes")) => Ok(Some(Tokenizer::Bytes)),
        Some(Some("exact")) => Ok(Some(Tokenizer::Exact)),
        Some(_) => Err("must be bytes or exact"),
    }
}

/// Whether role `name` on `agent` can be budgeted with `tokenizer`: bytes
/// need a byte-level tokenizer, exact needs a recorded counter. Otherwise
/// the role cannot be configured.
pub fn check_tokenizer(
    name: &str,
    agent: &str,
    tokenizer: Tokenizer,
    table: &[TokenizerSupport],
) -> Result<(), FactoryConfigError> {
    let support = table.iter().find(|t| t.agent == agent);
    let ok = match tokenizer {
        Tokenizer::Bytes => support.is_some_and(|t| t.byte_level),
        Tokenizer::Exact => support.is_some_and(|t| t.exact_counter),
    };
    if ok {
        return Ok(());
    }
    let why = match tokenizer {
        Tokenizer::Bytes => "has no byte-level tokenizer, so bytes do not bound its tokens",
        Tokenizer::Exact => "has no exact token counter recorded",
    };
    Err(FactoryConfigError::Invalid(format!(
        "{name}.tokenizer: {agent} {why}; this role cannot be configured with it"
    )))
}

#[cfg(test)]
mod role_settings_tests {
    use super::*;

    fn parse(yaml: &str) -> Result<FactoryConfig, FactoryConfigError> {
        let v: serde_yaml::Value = serde_yaml::from_str(yaml).unwrap();
        parse_factory_config(Some(&v))
    }

    #[test]
    fn accept_unverified_history_is_read_per_role() {
        let c = parse(
            "solution:\n  reviewer: { agent: codex, accept_unverified_history: true }\n  designer: { agent: claude }\n",
        )
        .unwrap();
        assert!(
            c.role_settings("solution.reviewer")
                .accept_unverified_history
        );
        assert!(
            !c.role_settings("solution.designer")
                .accept_unverified_history
        );
        assert_eq!(c.solution.reviewer, Some(AgentProfile::new("codex", None)));
    }

    // Q8 = C: a missing key takes the conservative default.
    #[test]
    fn a_missing_setting_is_conservative() {
        let c = parse("solution:\n  coordinator: { agent: codex }\n").unwrap();
        assert_eq!(
            c.role_settings("solution.coordinator"),
            RoleSettings::default()
        );
        assert!(
            !c.role_settings("project.reviewer")
                .accept_unverified_history
        );
    }

    #[test]
    fn a_non_boolean_setting_is_an_error() {
        let e = parse(
            "solution:\n  coordinator: { agent: codex, accept_unverified_history: yes-please }\n",
        )
        .unwrap_err();
        assert!(e.to_string().contains("accept_unverified_history"), "{e}");
    }

    #[test]
    fn unknown_role_keys_are_still_errors() {
        assert!(parse("solution:\n  coordinator: { agent: codex, acept: true }\n").is_err());
    }
}

#[cfg(test)]
mod worktree_reviewer_tests {
    use super::*;

    fn p(agent: &str, model: Option<&str>) -> AgentProfile {
        AgentProfile::new(agent, model)
    }

    fn factory_with(reviewer: Option<AgentProfile>) -> FactoryConfig {
        FactoryConfig {
            project: ProjectProfiles { reviewer },
            ..Default::default()
        }
    }

    #[test]
    fn requested_reviewer_on_another_agent_is_accepted() {
        let got = resolve_worktree_reviewer(
            &p("claude", None),
            Some(&p("codex", Some(" "))),
            &FactoryConfig::default(),
        );
        assert_eq!(got, Ok(Some(p("codex", None))));
    }

    #[test]
    fn requested_reviewer_that_is_not_independent_is_refused() {
        let err = resolve_worktree_reviewer(
            &p("claude", None),
            Some(&p("claude", None)),
            &FactoryConfig::default(),
        )
        .unwrap_err();
        assert!(matches!(err, FactoryConfigError::NotIndependent { .. }));
        assert_eq!(
            resolve_worktree_reviewer(
                &p("claude", None),
                Some(&p("grok", None)),
                &FactoryConfig::default()
            ),
            Ok(Some(p("grok", None))),
            "grok is verified read-only"
        );
        assert!(
            resolve_worktree_reviewer(
                &p("claude", None),
                Some(&p("my-custom", None)),
                &FactoryConfig::default()
            )
            .is_err(),
            "only factory agents review"
        );
    }

    #[test]
    fn default_reviewer_comes_from_the_project_block_when_independent() {
        let f = factory_with(Some(p("codex", None)));
        assert_eq!(
            resolve_worktree_reviewer(&p("claude", None), None, &f),
            Ok(Some(p("codex", None)))
        );
        // Same agent, no models: not independent, so no default reviewer.
        assert_eq!(
            resolve_worktree_reviewer(&p("codex", None), None, &f),
            Ok(None)
        );
        assert_eq!(
            resolve_worktree_reviewer(&p("claude", None), None, &FactoryConfig::default()),
            Ok(None)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::solution::ReviewerProfiles;

    fn p(agent: &str, model: Option<&str>) -> AgentProfile {
        AgentProfile::new(agent, model)
    }

    // TS-19: claude opus designer; same-agent reviewers need a more or equally
    // capable, explicit, non-lightweight model.
    #[test]
    fn independence_follows_br_08() {
        let designer = p("claude", Some("claude-opus-5-5"));
        let refused = |r: AgentProfile| check_independence(&designer, &r).unwrap_err();

        assert!(matches!(
            refused(p("claude", Some("claude-sonnet-5-5"))),
            IndependenceError::LessCapable { .. }
        ));
        assert!(matches!(
            refused(p("claude", Some("claude-haiku-5-5"))),
            IndependenceError::Lightweight { .. }
        ));
        assert!(matches!(
            refused(p("claude", None)),
            IndependenceError::ModelUnset { .. }
        ));
        assert!(matches!(
            refused(p("claude", Some("claude-opus-5-5"))),
            IndependenceError::SameModel { .. }
        ));
        assert!(matches!(
            refused(p("CLAUDE", Some("Claude-Opus-5-5"))),
            IndependenceError::SameModel { .. }
        ));

        assert_eq!(check_independence(&designer, &p("codex", None)), Ok(()));
        assert_eq!(check_independence(&designer, &p("grok", None)), Ok(()));
        assert_eq!(
            check_independence(&designer, &p("claude", Some("claude-fable-5-2"))),
            Ok(())
        );
        assert_eq!(
            check_independence(&designer, &p("claude", Some("opus-4-1"))),
            Ok(()),
            "another model of the same tier is at least as capable"
        );
    }

    // TS-18: reviewer equal to the designer (same agent, same or unset model).
    #[test]
    fn a_reviewer_equal_to_the_designer_is_refused() {
        for (d, r) in [
            (p("codex", None), p("codex", None)),
            (p("codex", Some("gpt-5")), p("codex", Some("gpt-5"))),
            (p("claude", Some("opus")), p("claude", None)),
            (p("claude", None), p("claude", Some("opus"))),
        ] {
            let e = check_independence(&d, &r).unwrap_err();
            assert!(
                matches!(
                    e,
                    IndependenceError::ModelUnset { .. } | IndependenceError::SameModel { .. }
                ),
                "{d:?} vs {r:?}: {e:?}"
            );
        }
    }

    #[test]
    fn lightweight_and_unverified_reviewers_never_review() {
        let designer = p("claude", Some("opus"));
        assert!(matches!(
            check_independence(&designer, &p("codex", Some("gpt-5-mini"))),
            Err(IndependenceError::Lightweight { .. })
        ));
        let e = IndependenceError::UnverifiedAgent {
            agent: "new-cli".into(),
        };
        assert!(
            e.to_string().contains("unverified"),
            "the reason says why: {e}"
        );
    }

    #[test]
    fn unknown_capability_is_refused_for_the_same_agent_only() {
        let d = p("codex", Some("gpt-5"));
        assert!(matches!(
            check_independence(&d, &p("codex", Some("gpt-5.5"))),
            Err(IndependenceError::UnknownCapability { .. })
        ));
        assert_eq!(check_independence(&d, &p("claude", Some("sonnet"))), Ok(()));
    }

    #[test]
    fn every_refusal_has_a_reason() {
        let e = check_independence(&p("claude", Some("opus")), &p("claude", Some("sonnet")))
            .unwrap_err();
        assert_eq!(
            e.to_string(),
            "sonnet is less capable than the designer's opus"
        );
        let err = FactoryConfigError::NotIndependent {
            level: "solution",
            reason: e,
        };
        assert_eq!(err.code(), "not_independent");
        assert!(
            err.to_string()
                .contains("solution reviewer is not independent")
        );
        assert_eq!(
            reviewer_for(&p("claude", None), None),
            Err(IndependenceError::NoReviewer)
        );
    }

    fn global() -> FactoryConfig {
        parse_factory_config(Some(
            &serde_yaml::from_str(
                "solution:\n  coordinator: {agent: codex}\n  designer: {agent: claude, model: opus}\n  reviewer: {agent: codex}\nproject:\n  reviewer: {agent: claude, model: fable}\n",
            )
            .unwrap(),
        ))
        .unwrap()
    }

    #[test]
    fn the_block_parses_and_defaults_to_claude_with_no_reviewers() {
        let cfg = global();
        assert_eq!(cfg.solution.coordinator, Some(p("codex", None)));
        assert_eq!(cfg.project.reviewer, Some(p("claude", Some("fable"))));
        assert_eq!(cfg.validate(), Ok(()));

        let none = parse_factory_config(None).unwrap().resolve(None);
        assert_eq!(none.coordinator, p("claude", None));
        assert_eq!(none.designer, p("claude", None));
        assert_eq!(none.solution_reviewer, None);
        assert_eq!(none.project_reviewer, None);
    }

    #[test]
    fn bad_blocks_are_refused() {
        let parse = |y: &str| parse_factory_config(Some(&serde_yaml::from_str(y).unwrap()));
        assert!(matches!(
            parse("limits: {rounds: 5}"),
            Err(FactoryConfigError::Invalid(_))
        ));
        assert!(matches!(
            parse("solution: {reviewer: {agent: opencode}}"),
            Err(FactoryConfigError::UnknownAgent { .. })
        ));
        assert!(matches!(
            parse("solution: {reviewer: {agent: codex, temperature: 1}}"),
            Err(FactoryConfigError::Invalid(_))
        ));
        // Shape is fine, independence is not: refused when saved.
        let cfg = parse("solution: {designer: {agent: codex}, reviewer: {agent: codex}}").unwrap();
        assert!(matches!(
            cfg.validate(),
            Err(FactoryConfigError::NotIndependent {
                level: "solution",
                ..
            })
        ));
        let cfg = parse("project: {reviewer: {agent: claude, model: claude-haiku-5-5}}").unwrap();
        assert!(matches!(
            cfg.validate(),
            Err(FactoryConfigError::NotIndependent {
                level: "project",
                ..
            })
        ));
    }

    // FR-08: per-item overrides win role by role.
    #[test]
    fn item_overrides_take_precedence() {
        let o = FactoryOverrides {
            designer: Some(p("codex", None)),
            reviewer: ReviewerProfiles {
                solution: Some(p("claude", Some("fable"))),
                project: None,
            },
            ..Default::default()
        };
        let eff = global().resolve(Some(&o));
        assert_eq!(eff.coordinator, p("codex", None), "from the global block");
        assert_eq!(eff.designer, p("codex", None), "overridden");
        assert_eq!(eff.solution_reviewer, Some(p("claude", Some("fable"))));
        assert_eq!(eff.project_reviewer, Some(p("claude", Some("fable"))));
        assert_eq!(validate_profiles(&eff), Ok(()));

        // An override that makes the reviewer equal the designer is refused.
        let clash = FactoryOverrides {
            designer: Some(p("codex", None)),
            ..Default::default()
        };
        let eff = global().resolve(Some(&clash));
        assert!(matches!(
            validate_profiles(&eff),
            Err(FactoryConfigError::NotIndependent { .. })
        ));
    }

    #[test]
    fn the_tier_table_orders_known_models() {
        assert_eq!(model_tier("claude-haiku-5-5"), Some(ModelTier::Lightweight));
        assert!(model_tier("sonnet") < model_tier("opus"));
        assert!(model_tier("opus") < model_tier("claude-fable-5-2"));
        assert_eq!(model_tier("gpt-5"), None);
    }

    fn parsed(yaml: &str) -> Result<FactoryConfig, FactoryConfigError> {
        parse_factory_config(Some(&serde_yaml::from_str(yaml).unwrap()))
    }

    // TS-33: an older file means what it did, and is written back without the
    // new key, so an older daemon can still read it.
    #[test]
    fn ts33_a_file_without_the_helper_is_unchanged() {
        let cfg = parsed("solution:\n  coordinator: { agent: claude, model: opus }\n").unwrap();
        assert_eq!(cfg.diagrams, None);
        assert!(!serde_yaml::to_string(&cfg).unwrap().contains("diagrams"));
    }

    // TS-33: the model is the helper's own, else a claude Coordinator's, else
    // the CLI's choice.
    #[test]
    fn ts33_the_helper_takes_its_model_only_from_a_claude_coordinator() {
        let model = |yaml: &str| parsed(yaml).unwrap().diagram_helper();
        let helper = |model: Option<&str>, timeout_secs| HelperProfile {
            model: model.map(str::to_string),
            timeout_secs,
        };
        assert_eq!(FactoryConfig::default().diagram_helper(), helper(None, 180));
        let claude = "solution:\n  coordinator: { agent: claude, model: opus }\n";
        assert_eq!(model(claude), helper(Some("opus"), 180));
        let codex = "solution:\n  coordinator: { agent: codex, model: gpt-5 }\n";
        assert_eq!(model(codex), helper(None, 180));
        let own = format!("{claude}diagrams:\n  helper: {{ model: haiku, timeout_secs: 600 }}\n");
        assert_eq!(model(&own), helper(Some("haiku"), 600));
    }

    #[test]
    fn ts33_bad_helper_settings_are_refused() {
        for bad in [
            "timeout_secs: 0",
            "timeout_secs: 601",
            "timeout_secs: -1",
            "model: ' '",
            "agent: codex",
        ] {
            let yaml = format!("diagrams:\n  helper: {{ {bad} }}\n");
            assert!(parsed(&yaml).is_err(), "{bad}");
        }
        assert!(parsed("diagrams:\n  helper: { timeout_secs: 1 }\n").is_ok());
        // The API path does not parse YAML, so saving checks it too.
        let cfg = FactoryConfig {
            diagrams: Some(DiagramProfiles {
                helper: Some(HelperSettings {
                    model: None,
                    timeout_secs: Some(601),
                }),
            }),
            ..FactoryConfig::default()
        };
        assert!(cfg.validate().is_err());
    }
}
