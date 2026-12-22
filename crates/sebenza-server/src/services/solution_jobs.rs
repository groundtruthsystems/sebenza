//! Durable records of solution jobs: what ran, how far it got, and why it
//! failed, plus each agent run's activity (reasoning, text, tool calls).
//!
//! Layout, beside the item's `solution/` documents:
//!
//! ```text
//! <inbox>/<id>/jobs/<job_id>.json            the record, rewritten per change
//! <inbox>/<id>/jobs/<job_id>/<run>.jsonl     one run's messages, in order
//! ```
//!
//! The record is written on every change, so a daemon that dies mid-job
//! leaves a `running` record that [`SolutionJobStore::recover`] marks
//! `interrupted` at the next start. Activity is written when a run ends,
//! from the run's own message list, so a run's log is complete or absent.
//! Everything persisted (messages, stderr, reply excerpts) passes the same
//! secret redaction as role output first.

use crate::services::agent_stream::{DraftMessage, RunOutcome};
use crate::services::role_runner::{MAX_PROMPT_BYTES, RoleJobError, RoleRefusal, RunStart};
use common::services::inbox_convert::redact_secrets;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tokio::sync::broadcast;

/// Job records kept per item; older ones (and their logs) are pruned.
pub const KEEP_JOBS: usize = 20;
/// Largest activity log per run. Past it one `truncated` line is written.
pub const MAX_LOG_BYTES: usize = 2 * 1024 * 1024;
/// Largest single message kept in a log (a prompt or a long tool result).
pub const MAX_MESSAGE_CHARS: usize = 64 * 1024;
/// How much of a rejected reply a failure keeps.
pub const REPLY_EXCERPT_CHARS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Running,
    Succeeded,
    Failed,
    Interrupted,
}

impl JobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            JobStatus::Running => "running",
            JobStatus::Succeeded => "succeeded",
            JobStatus::Failed => "failed",
            JobStatus::Interrupted => "interrupted",
        }
    }
}

/// What a finished run left behind for diagnosis.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetail {
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub timed_out: bool,
    pub elapsed_ms: u64,
    pub limit_secs: u64,
    /// The agent's `result` subtype: `success`, `error_max_turns`, ...
    pub result_subtype: Option<String>,
    pub num_turns: Option<u64>,
    pub agent_error: Option<String>,
    pub stderr_tail: Option<String>,
    pub unparsed_lines: u32,
    pub last_unparsed_line: Option<String>,
    /// The start of the final reply, kept so a rejected reply can be read.
    pub reply_excerpt: Option<String>,
}

/// One attempt at a step (a second one is the repair retry).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRun {
    pub run_id: String,
    pub attempt: u32,
    pub repair_reason: Option<String>,
    pub agent: String,
    pub model: Option<String>,
    pub limit_secs: u64,
    pub status: JobStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub detail: Option<RunDetail>,
    /// Messages written to this run's log (0 until it ends).
    #[serde(default)]
    pub logged_messages: usize,
}

/// One role's turn in a job: analyst, architect, reviewer, report, coordinator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStep {
    pub step: String,
    pub status: JobStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub runs: Vec<JobRun>,
}

/// Why a job failed, for a person: who, what, what to do, and the evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobFailure {
    /// Stable: `timeout`, `agent_failed`, `invalid_output`, `refused`,
    /// `too_large`, `interrupted`.
    pub code: String,
    pub step: Option<String>,
    pub summary: String,
    pub hint: Option<String>,
    pub detail: Option<RunDetail>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SolutionJob {
    pub job_id: String,
    pub item_id: String,
    /// `start_design`, `next_round`, `new_cycle`, `coordinator`.
    pub action: String,
    pub status: JobStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub steps: Vec<JobStep>,
    pub failure: Option<JobFailure>,
    /// Things that went wrong without failing the job (a comment that could
    /// not be posted, an event that could not be written).
    #[serde(default)]
    pub warnings: Vec<String>,
    /// A `convert` job's worktree: what the workspace shows as `creating`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<JobTarget>,
}

/// The (project path, branch) a `convert` job is creating.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobTarget {
    pub project: String,
    pub branch: String,
}

impl SolutionJob {
    pub fn running(&self) -> bool {
        self.status == JobStatus::Running
    }

    pub fn current_step(&self) -> Option<&JobStep> {
        self.steps.last()
    }

    /// The most recent run of the job, finished or not.
    pub fn last_run(&self) -> Option<&JobRun> {
        self.steps.iter().rev().find_map(|s| s.runs.last())
    }

    fn run_mut(&mut self, run_id: &str) -> Option<&mut JobRun> {
        self.steps
            .iter_mut()
            .flat_map(|s| s.runs.iter_mut())
            .find(|r| r.run_id == run_id)
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn excerpt(text: &str, chars: usize) -> String {
    let mut out: String = text.chars().take(chars).collect();
    if text.chars().nth(chars).is_some() {
        out.push('…');
    }
    out
}

fn redact(text: &str, known: &[String]) -> String {
    redact_secrets(text, known).0
}

/// A run id (`role:<item>:<role>:<ulid>`) as a file name.
fn run_file(run_id: &str) -> String {
    let safe: String = run_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}.jsonl")
}

/// The diagnostic part of a finished run, redacted.
pub fn run_detail(outcome: &RunOutcome, limit_secs: u64, known: &[String]) -> RunDetail {
    RunDetail {
        exit_code: outcome.exit_code,
        signal: outcome.signal,
        timed_out: outcome.timed_out,
        elapsed_ms: outcome.elapsed_ms,
        limit_secs,
        result_subtype: outcome.result.as_ref().and_then(|r| r.subtype.clone()),
        num_turns: outcome.result.as_ref().and_then(|r| r.num_turns),
        agent_error: outcome.error.as_deref().map(|e| redact(e, known)),
        stderr_tail: outcome.stderr_tail.as_deref().map(|e| redact(e, known)),
        unparsed_lines: outcome.unparsed_lines,
        last_unparsed_line: outcome
            .last_unparsed_line
            .as_deref()
            .map(|e| redact(e, known)),
        reply_excerpt: outcome
            .final_message
            .as_deref()
            .map(|m| redact(&excerpt(m, REPLY_EXCERPT_CHARS), known)),
    }
}

/// One persisted log line for `m`.
fn log_line(m: &DraftMessage, known: &[String]) -> serde_json::Value {
    serde_json::json!({
        "id": m.id,
        "role": m.role,
        "kind": m.kind,
        "text": redact(&excerpt(&m.text, MAX_MESSAGE_CHARS), known),
        "status": m.status,
        "createdAt": m.created_at,
        "toolName": m.tool_name,
        "toolCallId": m.tool_call_id,
    })
}

pub struct SolutionJobStore {
    /// The inbox directory: items live at `<dir>/<id>.md`, their files under `<dir>/<id>/`.
    dir: PathBuf,
    /// The latest job per item, running or not.
    latest: Mutex<HashMap<String, SolutionJob>>,
    /// Items a close holds: never persisted, so they never become the
    /// item's latest job; [`Self::begin`] honours them.
    reserved: Mutex<HashSet<String>>,
    tx: broadcast::Sender<SolutionJob>,
}

/// A close's hold on the item's job slot, released on drop.
pub struct Reservation<'a> {
    store: &'a SolutionJobStore,
    item: String,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.store
            .reserved
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.item);
    }
}

impl SolutionJobStore {
    pub fn new(inbox_dir: &Path) -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
            dir: inbox_dir.to_path_buf(),
            latest: Mutex::new(HashMap::new()),
            reserved: Mutex::new(HashSet::new()),
            tx,
        }
    }

    /// Every job record change, for live viewers.
    pub fn subscribe(&self) -> broadcast::Receiver<SolutionJob> {
        self.tx.subscribe()
    }

    fn jobs_dir(&self, item: &str) -> PathBuf {
        self.dir.join(item).join("jobs")
    }

    fn ensure_dir(path: &Path) -> std::io::Result<()> {
        fs::create_dir_all(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
    }

    fn persist(&self, job: &SolutionJob) -> std::io::Result<()> {
        let dir = self.jobs_dir(&job.item_id);
        Self::ensure_dir(&dir)?;
        let path = dir.join(format!("{}.json", job.job_id));
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_vec_pretty(job).map_err(std::io::Error::other)?;
        {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(&text)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &path)
    }

    /// Change the item's current job, persist it and tell viewers. A write
    /// failure is kept as a warning on the job rather than lost.
    fn update(&self, item: &str, f: impl FnOnce(&mut SolutionJob)) -> Option<SolutionJob> {
        let job = {
            let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
            // Only a running job changes; a finished one is history.
            let job = latest.get_mut(item).filter(|j| j.running())?;
            f(job);
            job.clone()
        };
        self.save(job)
    }

    fn save(&self, mut job: SolutionJob) -> Option<SolutionJob> {
        if let Err(e) = self.persist(&job) {
            tracing::warn!(item = %job.item_id, job = %job.job_id, "writing the job record failed: {e}");
            job.warnings
                .push(format!("the job record could not be saved: {e}"));
            if let Some(cur) = self
                .latest
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&job.item_id)
            {
                cur.warnings = job.warnings.clone();
            }
        }
        let _ = self.tx.send(job.clone());
        Some(job)
    }

    /// The item's latest job: the one in memory, else the newest on disk.
    pub fn latest(&self, item: &str) -> Option<SolutionJob> {
        if let Some(j) = self
            .latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(item)
        {
            return Some(j.clone());
        }
        self.list(item).into_iter().next()
    }

    pub fn is_running(&self, item: &str) -> bool {
        self.latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(item)
            .is_some_and(SolutionJob::running)
    }

    /// Hold the item's slot without starting a job, or `None` when a job
    /// runs or another hold exists. Lock order: `latest`, then `reserved`.
    pub fn reserve(&self, item: &str) -> Option<Reservation<'_>> {
        let latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        if latest.get(item).is_some_and(SolutionJob::running) {
            return None;
        }
        let mut reserved = self.reserved.lock().unwrap_or_else(|e| e.into_inner());
        if !reserved.insert(item.to_string()) {
            return None;
        }
        drop(latest);
        Some(Reservation {
            store: self,
            item: item.to_string(),
        })
    }

    /// Start a job for `item`, or `None` when one is already running.
    pub fn begin(&self, item: &str, action: &str, step: &str) -> Option<SolutionJob> {
        self.begin_with(item, action, step, None)
    }

    /// [`Self::begin`] for a job that creates one worktree.
    pub fn begin_with(
        &self,
        item: &str,
        action: &str,
        step: &str,
        target: Option<JobTarget>,
    ) -> Option<SolutionJob> {
        let job = {
            let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
            if latest.get(item).is_some_and(SolutionJob::running)
                || self
                    .reserved
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains(item)
            {
                return None;
            }
            let at = now();
            let job = SolutionJob {
                job_id: common::util::id::random_ulid(),
                item_id: item.to_string(),
                action: action.to_string(),
                status: JobStatus::Running,
                started_at: at.clone(),
                finished_at: None,
                steps: vec![JobStep {
                    step: step.to_string(),
                    status: JobStatus::Running,
                    started_at: at,
                    finished_at: None,
                    runs: vec![],
                }],
                failure: None,
                warnings: vec![],
                target,
            };
            latest.insert(item.to_string(), job.clone());
            job
        };
        self.prune(item, &job.job_id);
        self.save(job)
    }

    /// Close the running step as succeeded and open `step`.
    pub fn step(&self, item: &str, step: &str) {
        self.update(item, |job| {
            let at = now();
            if let Some(cur) = job.steps.last_mut() {
                if cur.step == step && cur.runs.is_empty() {
                    return;
                }
                if cur.status == JobStatus::Running {
                    cur.status = JobStatus::Succeeded;
                    cur.finished_at = Some(at.clone());
                }
            }
            job.steps.push(JobStep {
                step: step.to_string(),
                status: JobStatus::Running,
                started_at: at,
                finished_at: None,
                runs: vec![],
            });
        });
    }

    pub fn run_started(&self, item: &str, start: &RunStart) {
        self.update(item, |job| {
            if let Some(step) = job.steps.last_mut() {
                step.runs.push(JobRun {
                    run_id: start.run_id.clone(),
                    attempt: start.attempt,
                    repair_reason: start.repair_reason.clone(),
                    agent: start.agent.clone(),
                    model: start.model.clone(),
                    limit_secs: start.limit_secs,
                    status: JobStatus::Running,
                    started_at: now(),
                    finished_at: None,
                    detail: None,
                    logged_messages: 0,
                });
            }
        });
    }

    /// Record how a run ended and write its activity log.
    pub fn run_finished(
        &self,
        item: &str,
        run_id: &str,
        outcome: &RunOutcome,
        messages: &[DraftMessage],
        known: &[String],
    ) {
        let job_id = match self.latest(item) {
            Some(j) => j.job_id,
            None => return,
        };
        let logged = match self.write_log(item, &job_id, run_id, messages, known) {
            Ok(n) => n,
            Err(e) => {
                let msg = format!("the activity of {run_id} could not be saved: {e}");
                self.warn(item, &msg);
                0
            }
        };
        self.update(item, |job| {
            if let Some(run) = job.run_mut(run_id) {
                let limit = run.limit_secs;
                run.status = if outcome.succeeded() {
                    JobStatus::Succeeded
                } else {
                    JobStatus::Failed
                };
                run.finished_at = Some(now());
                run.detail = Some(run_detail(outcome, limit, known));
                run.logged_messages = logged;
            }
        });
    }

    fn write_log(
        &self,
        item: &str,
        job_id: &str,
        run_id: &str,
        messages: &[DraftMessage],
        known: &[String],
    ) -> std::io::Result<usize> {
        let dir = self.jobs_dir(item).join(job_id);
        Self::ensure_dir(&dir)?;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(dir.join(run_file(run_id)))?;
        let mut written = 0usize;
        let mut count = 0usize;
        for m in messages {
            let mut line = serde_json::to_string(&log_line(m, known))?;
            line.push('\n');
            if written + line.len() > MAX_LOG_BYTES {
                let marker = serde_json::json!({
                    "kind": "truncated",
                    "text": format!("{} more message(s) were not kept: the log is capped at {MAX_LOG_BYTES} bytes", messages.len() - count),
                });
                writeln!(f, "{marker}")?;
                break;
            }
            f.write_all(line.as_bytes())?;
            written += line.len();
            count += 1;
        }
        Ok(count)
    }

    pub fn warn(&self, item: &str, message: &str) {
        tracing::warn!(item, "{message}");
        self.update(item, |job| job.warnings.push(message.to_string()));
    }

    /// End the running job.
    pub fn end(&self, item: &str, failure: Option<JobFailure>) -> Option<SolutionJob> {
        self.update(item, |job| {
            let at = now();
            let status = if failure.is_some() {
                JobStatus::Failed
            } else {
                JobStatus::Succeeded
            };
            if let Some(step) = job.steps.last_mut()
                && step.status == JobStatus::Running
            {
                step.status = status;
                step.finished_at = Some(at.clone());
            }
            job.status = status;
            job.finished_at = Some(at);
            job.failure = failure;
        })
    }

    /// The item's jobs on disk, newest first.
    pub fn list(&self, item: &str) -> Vec<SolutionJob> {
        let Ok(entries) = fs::read_dir(self.jobs_dir(item)) else {
            return vec![];
        };
        let mut jobs: Vec<SolutionJob> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| fs::read(e.path()).ok())
            .filter_map(|b| serde_json::from_slice(&b).ok())
            .collect();
        // ULIDs sort by time.
        jobs.sort_by(|a, b| b.job_id.cmp(&a.job_id));
        jobs
    }

    /// One run's activity log, or `None` when there is no such run.
    pub fn run_log(
        &self,
        item: &str,
        job_id: &str,
        run_id: &str,
    ) -> Option<Vec<serde_json::Value>> {
        if !common::util::id::is_ulid(job_id) {
            return None;
        }
        let job = self.list(item).into_iter().find(|j| j.job_id == job_id)?;
        job.steps
            .iter()
            .flat_map(|s| s.runs.iter())
            .find(|r| r.run_id == run_id)?;
        let path = self.jobs_dir(item).join(job_id).join(run_file(run_id));
        let text = fs::read_to_string(path).unwrap_or_default();
        Some(
            text.lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect(),
        )
    }

    /// Delete all but the newest [`KEEP_JOBS`] records (never `keep`).
    fn prune(&self, item: &str, keep: &str) {
        let jobs = self.list(item);
        for old in jobs.iter().filter(|j| j.job_id != keep).skip(KEEP_JOBS - 1) {
            let dir = self.jobs_dir(item);
            let _ = fs::remove_file(dir.join(format!("{}.json", old.job_id)));
            let _ = fs::remove_dir_all(dir.join(&old.job_id));
        }
    }

    /// Mark every job left `running` by a previous daemon as interrupted, and
    /// return them (the service then repairs each item's phase).
    pub fn recover(&self) -> Vec<SolutionJob> {
        let Ok(items) = fs::read_dir(&self.dir) else {
            return vec![];
        };
        let mut out = Vec::new();
        for item in items.flatten().filter(|e| e.path().is_dir()) {
            let id = item.file_name().to_string_lossy().to_string();
            if !common::util::id::is_ulid(&id) {
                continue;
            }
            for mut job in self.list(&id).into_iter().filter(SolutionJob::running) {
                let at = now();
                let step = job.current_step().map(|s| s.step.clone());
                for s in job.steps.iter_mut() {
                    if s.status == JobStatus::Running {
                        s.status = JobStatus::Interrupted;
                        s.finished_at = Some(at.clone());
                    }
                    for r in s.runs.iter_mut().filter(|r| r.status == JobStatus::Running) {
                        r.status = JobStatus::Interrupted;
                        r.finished_at = Some(at.clone());
                    }
                }
                job.status = JobStatus::Interrupted;
                job.finished_at = Some(at);
                job.failure = Some(JobFailure {
                    code: "interrupted".into(),
                    summary: format!(
                        "The daemon stopped while the {} was running, so the job never finished.",
                        step.as_deref().map(step_label).unwrap_or("job")
                    ),
                    hint: Some(if job.action == "convert" {
                        "The worktree may be partly created: check the project's worktree list, then approve the handover again to retry."
                            .into()
                    } else {
                        "Nothing from the unfinished step was kept and no review round was used. Start it again."
                            .into()
                    }),
                    step,
                    detail: None,
                });
                if let Err(e) = self.persist(&job) {
                    tracing::warn!(item = %id, "marking job {} interrupted failed: {e}", job.job_id);
                }
                out.push(job);
            }
        }
        out
    }
}

fn seconds(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 60 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

/// A failed job, explained: which step, what happened, what to try, and the
/// last run's evidence.
pub fn failure_for(err: &RoleJobError, job: Option<&SolutionJob>) -> JobFailure {
    let step = job
        .and_then(SolutionJob::current_step)
        .map(|s| s.step.clone());
    let who = step.as_deref().map(step_label).unwrap_or("agent");
    let run = job.and_then(SolutionJob::last_run);
    let detail = run.and_then(|r| r.detail.clone());
    let agent = run
        .map(|r| r.agent.clone())
        .unwrap_or_else(|| "agent".into());
    let repaired = run.is_some_and(|r| r.attempt > 1);
    let summary = match err {
        RoleJobError::Timeout(_, limit) => {
            let took = detail.as_ref().map(|d| d.elapsed_ms).filter(|ms| *ms > 0);
            match took {
                Some(ms) => format!(
                    "The {who} timed out after {} (the limit is {}).",
                    seconds(ms),
                    seconds(limit * 1000)
                ),
                None => format!(
                    "The {who} timed out (the limit is {}).",
                    seconds(limit * 1000)
                ),
            }
        }
        RoleJobError::AgentFailed(why) => format!("The {who} failed: {why}."),
        RoleJobError::InvalidOutput(e) if repaired => {
            format!("The {who}'s reply could not be used, even after one repair attempt: {e}.")
        }
        RoleJobError::InvalidOutput(e) => format!("The {who}'s reply could not be used: {e}."),
        RoleJobError::Refused(r) => format!("The {who} could not start: {r}."),
        RoleJobError::PromptTooLarge => format!(
            "The {who}'s prompt is over the {MAX_PROMPT_BYTES}-byte limit, so it was not sent."
        ),
        RoleJobError::StaleReply(why) => {
            format!("The {who}'s reply was not used, because {why}.")
        }
        RoleJobError::BudgetExceeded(e) => format!("The {who} was not run: {e}."),
    };
    JobFailure {
        code: err.code().to_string(),
        hint: hint_for(err, detail.as_ref(), &agent),
        step,
        summary,
        detail,
    }
}

/// What the operator can do about `err`, when there is something useful to say.
fn hint_for(err: &RoleJobError, detail: Option<&RunDetail>, agent: &str) -> Option<String> {
    let evidence = detail
        .map(|d| {
            format!(
                "{}\n{}",
                d.stderr_tail.as_deref().unwrap_or(""),
                d.agent_error.as_deref().unwrap_or("")
            )
            .to_ascii_lowercase()
        })
        .unwrap_or_default();
    let mentions = |words: &[&str]| words.iter().any(|w| evidence.contains(w));
    if mentions(&[
        "not logged in",
        "please log in",
        "/login",
        "unauthorized",
        "401",
        "invalid api key",
        "invalid x-api-key",
        "authentication",
        "oauth token",
    ]) {
        return Some(format!(
            "The {agent} CLI does not appear to be signed in, or its credentials were rejected. Run `{agent}` in a terminal as the daemon's user to sign in, then retry."
        ));
    }
    if mentions(&["rate limit", "rate_limit", "429", "overloaded", "529"]) {
        return Some(
            "The model provider is rate-limiting or overloaded. Wait a minute, then retry.".into(),
        );
    }
    if detail.and_then(|d| d.result_subtype.as_deref()) == Some("error_max_turns") {
        return Some(
            "The agent used all its turns before it replied. Retrying often works; if it does not, trim the notes or split the solution.".into(),
        );
    }
    match err {
        RoleJobError::Timeout(..) => Some(
            "Retry. If it keeps timing out, open the run's activity to see where it stopped: a large context or a slow tool call is the usual cause.".into(),
        ),
        RoleJobError::Refused(RoleRefusal::NotInstalled(a)) => Some(format!(
            "Install the {a} CLI on the daemon's PATH, or choose another agent in the factory settings."
        )),
        RoleJobError::Refused(_) => None,
        RoleJobError::InvalidOutput(_) => Some(
            "Open the run's activity to read what the agent replied. Retrying usually works.".into(),
        ),
        RoleJobError::PromptTooLarge => Some(
            "Shorten the notes or documents the prompt carries, then retry.".into(),
        ),
        RoleJobError::StaleReply(_) => Some(
            "The solution changed while the agent worked. Run the step again on the current documents.".into(),
        ),
        RoleJobError::BudgetExceeded(e) => Some(format!(
            "Shorten or remove notes or documents, or raise the {}'s context_window in the factory settings, then retry.",
            e.role
        )),
        RoleJobError::AgentFailed(_) => match detail {
            Some(d) if d.signal == Some(9) && !d.timed_out => Some(
                "The CLI was killed from outside the daemon, often because the machine ran out of memory. Retry.".into(),
            ),
            Some(d) if d.exit_code.is_some_and(|c| c != 0) && d.stderr_tail.is_none() => Some(
                "The CLI printed no error. Open the run's activity to see its last messages.".into(),
            ),
            _ => None,
        },
    }
}

/// How a step reads in a sentence.
pub fn step_label(step: &str) -> &'static str {
    match step {
        "analyst" => "system analyst",
        "architect" => "solutions architect",
        "reviewer" => "solution reviewer",
        "report" => "coordinator's report",
        "coordinator" => "coordinator",
        "handover" => "solutions architect (handover)",
        "convert" => "worktree conversion",
        _ => "agent",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (SolutionJobStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "sebenza-solution-jobs-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        (SolutionJobStore::new(&dir), dir)
    }

    const ITEM: &str = "01JAAAAAAAAAAAAAAAAAAAAAAA";

    fn start(run_id: &str, attempt: u32) -> RunStart {
        RunStart {
            run_id: run_id.into(),
            attempt,
            repair_reason: (attempt == 2).then(|| "the reply is not a JSON object".into()),
            agent: "claude".into(),
            model: None,
            limit_secs: 600,
        }
    }

    fn message(id: &str, kind: &str, text: &str) -> DraftMessage {
        DraftMessage {
            id: id.into(),
            turn_id: "t".into(),
            role: "assistant".into(),
            kind: kind.into(),
            text: text.into(),
            status: "completed".into(),
            created_at: None,
            tool_name: None,
            tool_call_id: None,
        }
    }

    #[test]
    fn a_job_records_steps_runs_and_their_activity() {
        let (s, _dir) = store("record");
        let job = s.begin(ITEM, "start_design", "analyst").unwrap();
        assert!(s.begin(ITEM, "start_design", "analyst").is_none(), "busy");
        s.run_started(ITEM, &start("role:x:analyst:1", 1));
        let outcome = RunOutcome {
            exit_code: Some(0),
            final_message: Some("{}".into()),
            elapsed_ms: 1500,
            ..RunOutcome::default()
        };
        let known = vec!["sekrit-token-123".to_string()];
        s.run_finished(
            ITEM,
            "role:x:analyst:1",
            &outcome,
            &[
                message("a", "thinking", "considering sekrit-token-123"),
                message("b", "text", "done"),
            ],
            &known,
        );
        s.step(ITEM, "architect");
        let done = s.end(ITEM, None).unwrap();

        assert_eq!(done.status, JobStatus::Succeeded);
        let steps: Vec<(&str, JobStatus)> = done
            .steps
            .iter()
            .map(|x| (x.step.as_str(), x.status))
            .collect();
        assert_eq!(
            steps,
            [
                ("analyst", JobStatus::Succeeded),
                ("architect", JobStatus::Succeeded)
            ]
        );
        let run = &done.steps[0].runs[0];
        assert_eq!(run.status, JobStatus::Succeeded);
        assert_eq!(run.logged_messages, 2);
        let detail = run.detail.as_ref().unwrap();
        assert_eq!((detail.elapsed_ms, detail.limit_secs), (1500, 600));

        let log = s.run_log(ITEM, &job.job_id, "role:x:analyst:1").unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0]["kind"], "thinking");
        assert!(
            !log[0]["text"]
                .as_str()
                .unwrap()
                .contains("sekrit-token-123")
        );
        assert_eq!(s.list(ITEM)[0], done);
        assert!(s.run_log(ITEM, &job.job_id, "role:other").is_none());
    }

    #[test]
    fn a_failed_run_keeps_its_evidence_redacted() {
        let (s, _dir) = store("failed");
        s.begin(ITEM, "next_round", "architect").unwrap();
        s.run_started(ITEM, &start("r1", 1));
        let outcome = RunOutcome {
            exit_code: Some(1),
            stderr_tail: Some("auth failed for sekrit-token-123".into()),
            ..RunOutcome::default()
        };
        s.run_finished(ITEM, "r1", &outcome, &[], &["sekrit-token-123".into()]);
        let job = s.latest(ITEM).unwrap();
        let run = job.last_run().unwrap();
        assert_eq!(run.status, JobStatus::Failed);
        let detail = run.detail.as_ref().unwrap();
        assert_eq!(detail.exit_code, Some(1));
        assert!(!detail.stderr_tail.as_ref().unwrap().contains("sekrit"));
    }

    #[test]
    fn the_log_is_capped() {
        let (s, _dir) = store("cap");
        let job = s.begin(ITEM, "start_design", "analyst").unwrap();
        s.run_started(ITEM, &start("r1", 1));
        let big = "x".repeat(MAX_MESSAGE_CHARS);
        let many: Vec<DraftMessage> = (0..40)
            .map(|i| message(&i.to_string(), "text", &big))
            .collect();
        s.run_finished(ITEM, "r1", &RunOutcome::default(), &many, &[]);
        let log = s.run_log(ITEM, &job.job_id, "r1").unwrap();
        assert!(log.len() < 40);
        assert_eq!(log.last().unwrap()["kind"], "truncated");
    }

    #[test]
    fn old_jobs_are_pruned() {
        let (s, _dir) = store("prune");
        for _ in 0..KEEP_JOBS + 3 {
            s.begin(ITEM, "coordinator", "coordinator").unwrap();
            s.end(ITEM, None);
        }
        assert_eq!(s.list(ITEM).len(), KEEP_JOBS);
    }

    // TS-70 (store half): finished and interrupted conversions are ordinary
    // job records: labelled, and pruned with the rest.
    #[test]
    fn convert_jobs_are_labelled_and_pruned_like_the_rest() {
        let (s, dir) = store("convert-prune");
        s.begin_with(ITEM, "convert", "convert", None).unwrap();
        let s = SolutionJobStore::new(&dir);
        s.recover();
        for _ in 0..KEEP_JOBS {
            s.begin_with(ITEM, "convert", "convert", None).unwrap();
            s.end(ITEM, None);
        }
        let jobs = s.list(ITEM);
        assert_eq!(jobs.len(), KEEP_JOBS);
        assert!(jobs.iter().all(|j| j.action == "convert"));
        assert_eq!(step_label("convert"), "worktree conversion");
    }

    // UC-04b: a close's reservation and a running job exclude each other,
    // and the reservation never becomes the item's latest job.
    #[test]
    fn reservation_and_jobs_share_one_slot() {
        let (s, _dir) = store("reserve");
        let r = s.reserve(ITEM).expect("free slot");
        assert!(s.reserve(ITEM).is_none(), "one hold at a time");
        assert!(s.begin(ITEM, "start_design", "analyst").is_none());
        assert!(s.latest(ITEM).is_none(), "a hold is not a job");
        drop(r);
        let target = JobTarget {
            project: "/p".into(),
            branch: "b".into(),
        };
        let job = s
            .begin_with(ITEM, "convert", "convert", Some(target.clone()))
            .expect("slot free after drop");
        assert_eq!(job.target, Some(target));
        assert!(s.reserve(ITEM).is_none(), "a running job holds the slot");
        s.end(ITEM, None);
        assert!(s.reserve(ITEM).is_some());
    }

    // TS-69: an interrupted conversion says a worktree may be partly made.
    #[test]
    fn interrupted_convert_job_gets_the_partial_worktree_hint() {
        let (s, dir) = store("convert-recover");
        s.begin_with(ITEM, "convert", "convert", None).unwrap();
        let fresh = SolutionJobStore::new(&dir);
        let rec = fresh.recover();
        assert_eq!(rec.len(), 1);
        let f = rec[0].failure.as_ref().unwrap();
        assert!(f.hint.as_deref().unwrap().contains("partly created"));
        assert!(f.summary.contains("worktree conversion"));
    }

    fn failed_job(outcome: RunOutcome, attempt: u32) -> SolutionJob {
        let (s, _dir) = store(&format!("failure-{attempt}-{}", outcome.elapsed_ms));
        s.begin(ITEM, "next_round", "reviewer").unwrap();
        s.run_started(ITEM, &start("r1", attempt));
        s.run_finished(ITEM, "r1", &outcome, &[], &[]);
        s.latest(ITEM).unwrap()
    }

    #[test]
    fn failures_say_who_what_and_what_to_do() {
        use crate::services::role_runner::output::OutputError;
        let timeout = failed_job(
            RunOutcome {
                timed_out: true,
                elapsed_ms: 600_400,
                ..RunOutcome::default()
            },
            1,
        );
        let f = failure_for(
            &RoleJobError::Timeout("solution-reviewer", 600),
            Some(&timeout),
        );
        assert_eq!(f.code, "timeout");
        assert_eq!(f.step.as_deref(), Some("reviewer"));
        assert_eq!(
            f.summary,
            "The solution reviewer timed out after 10m 00s (the limit is 10m 00s)."
        );
        assert!(f.hint.unwrap().contains("activity"));

        let auth = failed_job(
            RunOutcome {
                exit_code: Some(1),
                stderr_tail: Some("Invalid API key · Please run /login".into()),
                ..RunOutcome::default()
            },
            1,
        );
        let f = failure_for(
            &RoleJobError::AgentFailed("the CLI exited with status 1".into()),
            Some(&auth),
        );
        assert_eq!(
            f.summary,
            "The solution reviewer failed: the CLI exited with status 1."
        );
        assert!(
            f.hint.as_deref().unwrap().contains("signed in"),
            "{:?}",
            f.hint
        );
        assert_eq!(f.detail.unwrap().exit_code, Some(1));

        let repaired = failed_job(
            RunOutcome {
                exit_code: Some(0),
                final_message: Some("Sure! Here is the review".into()),
                ..RunOutcome::default()
            },
            2,
        );
        let f = failure_for(
            &RoleJobError::InvalidOutput(OutputError::NotJson("no JSON object".into())),
            Some(&repaired),
        );
        assert!(
            f.summary.contains("even after one repair attempt"),
            "{}",
            f.summary
        );
        assert_eq!(
            f.detail.unwrap().reply_excerpt.as_deref(),
            Some("Sure! Here is the review")
        );

        let max_turns = failed_job(
            RunOutcome {
                exit_code: Some(1),
                error: Some("max turns".into()),
                result: Some(crate::adapters::claude_cli::ClaudeResultDetail {
                    subtype: Some("error_max_turns".into()),
                    is_error: true,
                    ..Default::default()
                }),
                ..RunOutcome::default()
            },
            1,
        );
        let f = failure_for(&RoleJobError::AgentFailed("x".into()), Some(&max_turns));
        assert!(f.hint.unwrap().contains("turns"));

        let f = failure_for(
            &RoleJobError::Refused(RoleRefusal::NotInstalled("codex".into())),
            None,
        );
        assert_eq!(f.code, "refused");
        assert!(f.hint.unwrap().contains("Install the codex CLI"));
    }

    #[test]
    fn recovery_marks_running_jobs_interrupted() {
        let (s, dir) = store("recover");
        fs::write(dir.join(format!("{ITEM}.md")), "").unwrap();
        s.begin(ITEM, "next_round", "architect").unwrap();
        s.run_started(ITEM, &start("r1", 1));
        s.step(ITEM, "reviewer");
        // A new daemon: nothing in memory, a running record on disk.
        let fresh = SolutionJobStore::new(&dir);
        let recovered = fresh.recover();
        assert_eq!(recovered.len(), 1);
        let job = &recovered[0];
        assert_eq!(job.status, JobStatus::Interrupted);
        let failure = job.failure.as_ref().unwrap();
        assert_eq!(failure.code, "interrupted");
        assert_eq!(failure.step.as_deref(), Some("reviewer"));
        assert!(
            failure.summary.contains("solution reviewer"),
            "{}",
            failure.summary
        );
        assert_eq!(job.steps[0].runs[0].status, JobStatus::Interrupted);
        assert_eq!(fresh.list(ITEM)[0].status, JobStatus::Interrupted);
        assert!(fresh.recover().is_empty(), "recovery runs once");
    }
}
