//! The solution level of the software factory (UC-02..UC-04, FR-15..FR-19).
//!
//! - **Coordinator** — one chat turn per operator message, run as a role job
//!   on the item's coordinator profile. The transcript is persisted beside the
//!   draft; note proposals wait for the operator, and applying one records
//!   `NoteUpserted { by: coordinator }` (the badge). Problem resolutions
//!   become proposals on the problem's request, confirmed through the
//!   existing (operator-gated) confirm route.
//! - **Pipeline** — the operator's *start* runs the analyst, then the
//!   architect and the reviewer, and keeps revising for at most three review
//!   rounds. It stops early when they agree. The operator does not advance
//!   each round. *Review* with a new cycle starts another automatic run of
//!   at most three rounds; without one, it retries a run that stopped on a
//!   failure or a requested revision.
//! - **Review gate** — rounds are counted from the log ([`next_round`]); a 4th
//!   in a cycle is 409 `round_limit`, and a client cannot name a round. The
//!   reviewer must be independent of the designer (422 `not_independent`).
//!   After round 3 without agreement each problem becomes its own request.
//!   A failed or timed-out job records no round.
//!
//! Role output is a proposal: documents are written by the daemon under the
//! item lock with an expected hash, and nothing an agent says is executed.

use crate::operator_routes::FactorySettings;
use crate::services::agent_stream::{DraftMessage, RunOutcome};
use crate::services::inbox_service::InboxService;
use crate::services::role_runner::code_view::CodeSource;
use crate::services::role_runner::output::RoleOutput;
use crate::services::role_runner::{
    Role, RoleJob, RoleJobError, RoleRunner, RunObserver, RunStart,
};
use crate::services::solution_jobs::{SolutionJob, SolutionJobStore, failure_for};
use common::adapters::inbox_store::{EventAuthor, InboxStoreError, NotePatch};
use common::domain::factory::{EffectiveProfiles, IndependenceError, reviewer_for};
use common::domain::inbox_events::{InboxEventKind, Thread, content_hash};
use common::domain::model::InboxDraftView;
use common::domain::note_codec::parse_notes;
use common::domain::solution::{
    AgentProfile, CredentialClass, DraftKind, MAX_REVIEW_ROUNDS, NoteAuthor, ReviewLevel,
    ReviewVerdict, SolutionPhase, SolutionState, fold_solution, next_round,
};
use common::services::brief::{FixedParts, render_brief};
use common::services::content_scan::scan_hits;
use common::services::inbox_convert::{
    ConversionOutcome, ConversionTarget, HANDOVER_WORD_LIMIT, SolutionDoc, SolutionHandover,
    solution_doc_rel_path,
};
use common::services::inbox_service::InboxServiceError;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[cfg(test)]
mod authorise_tests;
#[cfg(test)]
mod brief_tests;
pub mod briefs;
pub mod closure;
pub mod dispatch;
#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod uml_note_tests;
use briefs::{Ask, SolutionBriefs};
use dispatch::{DispatchBook, DispatchMode, authorise};

/// Largest operator chat message (FT-13, TS-47).
pub const MAX_TURN_BYTES: usize = 16 * 1024;
/// Transcript turns replayed to the coordinator each turn (a digest, so an
/// agent switch keeps context: TS-07).
pub const DIGEST_TURNS: usize = 12;

/// The work and reviewer/test agents the operator chose for a handover's
/// worktree. Unset fields default to the item's effective profiles.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoverAgents {
    #[serde(default)]
    pub work: Option<AgentProfile>,
    #[serde(default)]
    pub reviewer: Option<AgentProfile>,
}

#[derive(Debug, thiserror::Error)]
pub enum SolutionError {
    #[error("item {0} is not a solution item")]
    NotSolution(String),
    /// Only a design-approved solution can be closed.
    #[error("solution {0} has no approved design, so it cannot be closed")]
    NotAccepted(String),
    #[error("the solution is {phase:?}; {what}")]
    WrongPhase {
        phase: SolutionPhase,
        what: &'static str,
    },
    #[error("a job is already running for this item")]
    Busy,
    #[error(
        "review round {max} of {max} is done for this cycle; start a new cycle to review again"
    )]
    RoundLimit { max: u8 },
    #[error("the solution reviewer is not independent: {0}")]
    NotIndependent(IndependenceError),
    #[error("the message looks like it contains {0}; confirm to send it anyway")]
    ScanWarning(String),
    #[error("the message is longer than {MAX_TURN_BYTES} bytes")]
    TooLarge,
    #[error("{0}")]
    NotFound(String),
    /// The design (or this project's instruction) is not approved as it now
    /// stands: 409 `approval_required`.
    #[error("{0}")]
    ApprovalRequired(String),
    #[error("{0} already has its worktree; its copy of the handover is now stale")]
    AlreadyConverted(String),
    /// The handover is not in a state this action allows: 409 `handover_state`.
    #[error("{0}")]
    HandoverState(String),
    /// A malformed request: 400.
    #[error("{0}")]
    Invalid(String),
    /// The handover is approved but its worktree could not be created: 502
    /// `conversion_failed`. Approving again retries.
    #[error(
        "approved, but creating the worktree failed: {0}. Fix the cause and approve again to retry"
    )]
    ConversionFailed(String),
    #[error(transparent)]
    Agent(#[from] RoleJobError),
    #[error(transparent)]
    Inbox(#[from] InboxServiceError),
}

impl From<common::adapters::inbox_store::InboxStoreError> for SolutionError {
    fn from(e: common::adapters::inbox_store::InboxStoreError) -> Self {
        SolutionError::Inbox(e.into())
    }
}

/// What the item's background work is doing, for the solution view.
#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct JobState {
    pub running: bool,
    /// `coordinator`, `analyst`, `architect`, `reviewer`, `report`.
    pub step: Option<String>,
    /// The last failure (`timeout`, `invalid_output`, ...), cleared on start.
    pub error_code: Option<String>,
    pub error: Option<String>,
}

/// Creates one project's worktree from its approved handover. The server
/// wires the real git/tmux runner; tests wire one that writes files.
pub trait HandoverConverter: Send + Sync {
    fn convert(
        &self,
        item_id: &str,
        target: &ConversionTarget,
        handover: &SolutionHandover,
    ) -> Result<ConversionOutcome, String>;
}

pub struct SolutionService {
    inbox: Arc<InboxService>,
    roles: Arc<RoleRunner>,
    factory: Arc<FactorySettings>,
    jobs: Arc<SolutionJobStore>,
    converter: Mutex<Option<Arc<dyn HandoverConverter>>>,
    /// Every role job's dispatch, checked before its reply has any effect.
    dispatches: DispatchBook,
    /// Serialises applying coordinator proposals, so the applied check and
    /// the applied marker cannot interleave (TS-33).
    apply_lock: Mutex<()>,
    /// Every role's brief: rendered here for dispatch, and the context the
    /// inbox admits note writes against.
    briefs: Arc<SolutionBriefs>,
}

/// Ends a `convert` job when approval returns or unwinds.
struct ConvertJobGuard<'a> {
    svc: &'a SolutionService,
    id: &'a str,
    failure: Option<RoleJobError>,
}

impl Drop for ConvertJobGuard<'_> {
    fn drop(&mut self) {
        self.svc.end(self.id, self.failure.as_ref());
    }
}

/// The slug a project's handover document and route use: its registered
/// name, lowercased, with anything but letters and digits as `-`.
pub fn project_slug(name: &str) -> String {
    let s: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    s.trim_matches('-').chars().take(64).collect()
}

/// The branch a newly drafted handover proposes: `factory/<slug>-<code>`.
/// The 6-hex-char code keeps worktrees of one project from different
/// solution items apart, so more than one can exist at a time.
pub fn handover_branch(slug: &str) -> String {
    format!("factory/{slug}-{}", common::util::id::random_hex(3))
}

/// One hash over the design document set: what a handover was drafted from.
pub fn design_hash(docs: &BTreeMap<String, String>) -> String {
    let joined: String = docs.iter().map(|(n, h)| format!("{n}={h}\n")).collect();
    common::domain::solution::sha256_hex(&joined)
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Feeds one item's role runs into its job record.
struct JobObserver {
    jobs: Arc<SolutionJobStore>,
    item: String,
    known: Vec<String>,
}

impl RunObserver for JobObserver {
    fn started(&self, start: &RunStart) {
        self.jobs.run_started(&self.item, start);
    }

    fn finished(&self, run_id: &str, outcome: &RunOutcome, messages: &[DraftMessage]) {
        self.jobs
            .run_finished(&self.item, run_id, outcome, messages, &self.known);
    }
}

/// The registered project names a design may cite (name and path basename).
pub fn affected_projects(design: &str) -> Option<Vec<String>> {
    let mut lines = design.lines().skip_while(|l| {
        !(l.trim_start().starts_with('#') && l.to_ascii_lowercase().contains("affected projects"))
    });
    lines.next()?;
    let mut out = Vec::new();
    let mut seen_table = false;
    for l in lines {
        let t = l.trim();
        if t.starts_with('#') {
            break;
        }
        if !t.starts_with('|') {
            if seen_table {
                break;
            }
            continue;
        }
        seen_table = true;
        let cell = t.trim_matches('|').split('|').next().unwrap_or("").trim();
        let cell = cell.trim_matches('`').trim_matches('*').trim();
        let header = cell.eq_ignore_ascii_case("project");
        let rule = !cell.is_empty() && cell.chars().all(|c| c == '-' || c == ':');
        if !cell.is_empty() && !header && !rule {
            out.push(cell.to_string());
        }
    }
    seen_table.then_some(out)
}

impl SolutionService {
    pub fn new(
        inbox: Arc<InboxService>,
        roles: Arc<RoleRunner>,
        factory: Arc<FactorySettings>,
    ) -> Self {
        let jobs = Arc::new(SolutionJobStore::new(inbox.store().dir()));
        let briefs = Arc::new(Self::briefs_for(&inbox, factory.clone()));
        if inbox.brief_context().is_none() {
            inbox.set_brief_context(briefs.clone());
        }
        Self {
            inbox,
            roles,
            factory,
            jobs,
            converter: Mutex::new(None),
            dispatches: DispatchBook::default(),
            apply_lock: Mutex::new(()),
            briefs,
        }
    }

    /// The briefs of `inbox`'s items. The catalogue is read through a weak
    /// handle, so an inbox that owns these briefs is not kept alive by them.
    pub fn briefs_for(inbox: &Arc<InboxService>, factory: Arc<FactorySettings>) -> SolutionBriefs {
        let weak = Arc::downgrade(inbox);
        SolutionBriefs::new(
            inbox.store().dir().to_path_buf(),
            Arc::new(move || {
                weak.upgrade()
                    .map(|i| i.registered_projects())
                    .unwrap_or_default()
            }),
            factory,
        )
    }

    pub fn set_converter(&self, converter: Arc<dyn HandoverConverter>) {
        *self.converter.lock().unwrap_or_else(|e| e.into_inner()) = Some(converter);
    }

    pub fn inbox(&self) -> &Arc<InboxService> {
        &self.inbox
    }

    fn draft(&self, id: &str) -> Result<common::domain::model::InboxDraft, SolutionError> {
        match self.inbox.get(id)?.0 {
            InboxDraftView::Parsed(d) => Ok(d),
            InboxDraftView::Raw { error, .. } => Err(SolutionError::NotFound(format!(
                "draft {id} is not parseable ({error})"
            ))),
        }
    }

    /// A solution that is not closed: new agent work (coordinator turns,
    /// design, review, handover drafting and chat) writes files outside the
    /// event log, so it is refused here rather than in the store (FR-19).
    pub fn require_open_solution(
        &self,
        id: &str,
    ) -> Result<common::domain::model::InboxDraft, SolutionError> {
        let d = self.require_solution(id)?;
        if common::domain::inbox_events::is_closed(&self.inbox.store().read_events(id)?) {
            return Err(InboxStoreError::SolutionClosed(id.to_string()).into());
        }
        Ok(d)
    }

    fn require_solution(
        &self,
        id: &str,
    ) -> Result<common::domain::model::InboxDraft, SolutionError> {
        let d = self.draft(id)?;
        if d.frontmatter.kind() != DraftKind::Solution {
            return Err(SolutionError::NotSolution(id.to_string()));
        }
        Ok(d)
    }

    pub fn profiles(&self, id: &str) -> Result<EffectiveProfiles, SolutionError> {
        let d = self.draft(id)?;
        let global = self
            .factory
            .load()
            .map_err(|e| SolutionError::NotFound(e.message))?;
        Ok(global.resolve(d.frontmatter.factory.as_ref()))
    }

    pub fn fold(&self, id: &str) -> Result<SolutionState, SolutionError> {
        Ok(fold_solution(id, &self.inbox.events(id)?))
    }

    /// Where the item's agent runs stream while they run.
    pub fn streams(&self) -> &Arc<crate::services::agent_stream::AgentStreamManager> {
        self.roles.stream()
    }

    /// The item's job records (live viewers subscribe here).
    pub fn jobs(&self) -> &Arc<SolutionJobStore> {
        &self.jobs
    }

    /// The summary the solution view has always carried, from the latest job.
    pub fn job(&self, id: &str) -> JobState {
        let Some(job) = self.jobs.latest(id) else {
            return JobState::default();
        };
        JobState {
            running: job.running(),
            step: job.current_step().map(|s| s.step.clone()),
            error_code: job.failure.as_ref().map(|f| f.code.clone()),
            error: job.failure.as_ref().map(|f| f.summary.clone()),
        }
    }

    /// Mark `id` busy with `action`, starting at `step`, or refuse if it
    /// already is.
    fn begin(&self, id: &str, action: &str, step: &str) -> Result<(), SolutionError> {
        self.jobs
            .begin(id, action, step)
            .map(|_| ())
            .ok_or(SolutionError::Busy)
    }

    fn step(&self, id: &str, step: &str) {
        self.jobs.step(id, step);
    }

    /// End the job: record the outcome (explained, for a failure) in the job,
    /// the event log and, for a pipeline failure, the coordinator transcript.
    fn end(&self, id: &str, failure: Option<&RoleJobError>) {
        let current = self.jobs.latest(id).filter(SolutionJob::running);
        let explained = failure.map(|e| failure_for(e, current.as_ref()));
        let Some(job) = self.jobs.end(id, explained) else {
            return;
        };
        self.record_job_end(&job);
    }

    /// The log event, and for a pipeline failure the transcript entry, that
    /// mark a job's end.
    fn record_job_end(&self, job: &SolutionJob) {
        let id = &job.item_id;
        let store = self.inbox.store();
        let step = job
            .failure
            .as_ref()
            .and_then(|f| f.step.clone())
            .or_else(|| job.current_step().map(|s| s.step.clone()));
        if let Err(e) = store.append_event(
            id,
            EventAuthor::system_agent(),
            None,
            InboxEventKind::SolutionJobFinished {
                job_id: job.job_id.clone(),
                status: job.status.as_str().to_string(),
                step: step.clone(),
                failure_code: job.failure.as_ref().map(|f| f.code.clone()),
            },
        ) {
            tracing::warn!(item = %id, "recording the end of job {} failed: {e}", job.job_id);
        }
        // A coordinator chat turn writes its own error entry.
        if let Some(f) = &job.failure
            && job.action != "coordinator"
            && let Err(e) = store.append_transcript(
                id,
                &serde_json::json!({
                    "kind": "error", "code": f.code, "error": f.summary, "hint": f.hint,
                    "step": step, "jobId": job.job_id, "at": now(),
                }),
            )
        {
            tracing::warn!(item = %id, "adding job {}'s failure to the transcript failed: {e}", job.job_id);
        }
    }

    /// Keep going after a non-fatal write failed, but say so on the job.
    fn keep<T, E: std::fmt::Display>(&self, id: &str, what: &str, res: Result<T, E>) {
        if let Err(e) = res {
            self.jobs.warn(id, &format!("{what} failed: {e}"));
        }
    }

    /// Run a role job, reporting each attempt to the item's job record.
    async fn run_role(&self, job: RoleJob) -> Result<RoleOutput, RoleJobError> {
        let observer = Arc::new(JobObserver {
            jobs: self.jobs.clone(),
            item: job.item_id.clone(),
            known: self.roles.known_secrets(),
        });
        self.roles.run_observed(job, Some(observer)).await
    }

    /// Finish what a previous daemon left running: each such job is marked
    /// interrupted, and an item stranded in `reviewing` goes back to
    /// `revising` so the operator's next review retries it.
    pub fn recover_interrupted(&self) -> usize {
        let recovered = self.jobs.recover();
        for job in &recovered {
            if self.fold(&job.item_id).map(|s| s.phase).ok() == Some(SolutionPhase::Reviewing) {
                let _ = self.phase_to(&job.item_id, SolutionPhase::Revising);
            }
            self.record_job_end(job);
        }
        recovered.len()
    }

    /// Close a pipeline job. A failure consumed no round; a review step that
    /// failed goes back to `revising` so the operator's next review retries
    /// it (a failed analyst leaves `designing`, which start retries).
    fn after_job(&self, id: &str, failure: Option<&RoleJobError>) {
        if failure.is_some()
            && self.fold(id).map(|s| s.phase).ok() == Some(SolutionPhase::Reviewing)
        {
            let _ = self.phase_to(id, SolutionPhase::Revising);
        }
        self.end(id, failure);
    }

    /// Wait until no job runs for `id` (tests and the CLI's `--wait`).
    pub async fn settle(&self, id: &str) {
        for _ in 0..3000 {
            if !self.job(id).running {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    fn phase_to(&self, id: &str, phase: SolutionPhase) -> Result<(), SolutionError> {
        let cur = self.fold(id)?.phase;
        if cur == phase {
            return Ok(());
        }
        if !cur.can_move_to(phase) {
            return Err(SolutionError::WrongPhase {
                phase: cur,
                what: "that transition is not allowed",
            });
        }
        self.inbox.store().append_event(
            id,
            EventAuthor::system_agent(),
            None,
            InboxEventKind::SolutionPhaseChanged { phase },
        )?;
        Ok(())
    }

    // --- prompts -------------------------------------------------------

    /// Every current note, fenced once, latest only, as the brief renderer
    /// emits them (diagrams in the reversible mode, after its rule).
    fn notes_block(&self, id: &str) -> Result<String, SolutionError> {
        let d = self.draft(id)?;
        let notes = parse_notes(&d.body, d.frontmatter.schema_version);
        Ok(render_brief(&FixedParts::default(), &notes))
    }

    /// A role job and its dispatch id, recording the phase and documents it
    /// starts against.
    fn dispatch(
        &self,
        id: &str,
        role: Role,
        mode: DispatchMode,
        profile: AgentProfile,
        prompt: String,
    ) -> (RoleJob, String) {
        let phase = self.fold(id).map(|s| s.phase).unwrap_or_default();
        let docs = self.design_doc_hashes(id);
        let dispatch_id = self.dispatches.mint(id, role, mode, phase, docs);
        (self.job_for(id, role, profile, prompt), dispatch_id)
    }

    /// The solution documents' hashes, handovers excluded.
    fn design_doc_hashes(&self, id: &str) -> BTreeMap<String, String> {
        self.inbox
            .store()
            .solution_docs(id)
            .unwrap_or_default()
            .into_iter()
            .filter(|(n, _)| !n.starts_with("handover/"))
            .collect()
    }

    /// Check `out` against its dispatch and the item as it is now, holding
    /// the item lock, then run `effect` under the same lock with every
    /// document's current hash. `effect` may append events but must not
    /// write through the store's locked methods.
    fn authorise_reply<T>(
        &self,
        id: &str,
        dispatch_id: &str,
        role: Role,
        out: &RoleOutput,
        effect: impl FnOnce(&BTreeMap<String, String>) -> Result<T, RoleJobError>,
    ) -> Result<T, RoleJobError> {
        let dispatch = self
            .dispatches
            .take(dispatch_id)
            .map_err(|e| RoleJobError::StaleReply(e.to_string()))?;
        self.inbox
            .store()
            .with_item_lock(id, || -> Result<T, RoleJobError> {
                let all = self
                    .inbox
                    .store()
                    .solution_docs(id)
                    .map_err(|e| RoleJobError::AgentFailed(e.to_string()))?;
                let design: BTreeMap<String, String> = all
                    .iter()
                    .filter(|(n, _)| !n.starts_with("handover/"))
                    .map(|(n, h)| (n.clone(), h.clone()))
                    .collect();
                let phase = self
                    .fold(id)
                    .map_err(|e| RoleJobError::AgentFailed(e.to_string()))?
                    .phase;
                authorise(&dispatch, id, role, phase, &design, out)
                    .map_err(|e| RoleJobError::StaleReply(e.to_string()))?;
                effect(&all)
            })
    }

    /// `role`'s prompt for item `id`; a brief that cannot be read fails
    /// the job rather than dropping part of it.
    fn brief(&self, id: &str, role: Role, ask: Ask<'_>) -> Result<String, RoleJobError> {
        self.briefs
            .prompt(id, role, ask)
            .map_err(|e| RoleJobError::AgentFailed(format!("the brief could not be read: {e}")))
    }

    fn job_for(&self, id: &str, role: Role, profile: AgentProfile, prompt: String) -> RoleJob {
        RoleJob {
            // Dispatch re-checks the request against the role's budget.
            budget: Some(self.briefs.role(role)),
            item_id: id.to_string(),
            role,
            profile,
            prompt,
            // The operator chose this profile on an operator-only route,
            // where an unverified agent is labelled; that is the acknowledgement.
            acknowledged_unverified: true,
            cwd: None,
            code: Vec::new(),
        }
    }

    /// Every registered project, for the roles that read code while shaping
    /// requirements (the coordinator and the analyst).
    fn code_sources(&self) -> Vec<CodeSource> {
        self.inbox
            .registered_projects()
            .into_iter()
            .map(|p| CodeSource {
                name: p.name,
                path: p.path.into(),
            })
            .collect()
    }

    // --- coordinator ---------------------------------------------------

    /// Start a coordinator turn. Returns the turn id; the reply lands in the
    /// transcript. Over-size and (unconfirmed) secret/PHI-looking messages are
    /// refused before anything runs.
    pub fn coordinator_turn(
        self: &Arc<Self>,
        id: &str,
        message: &str,
        confirm_warnings: bool,
        credential: CredentialClass,
    ) -> Result<String, SolutionError> {
        self.require_open_solution(id)?;
        if message.len() > MAX_TURN_BYTES {
            return Err(SolutionError::TooLarge);
        }
        if message.trim().is_empty() {
            return Err(SolutionError::Inbox(InboxServiceError::Invalid(
                "a message needs text".into(),
            )));
        }
        let hits = scan_hits(message);
        if !hits.is_empty() && !confirm_warnings {
            return Err(SolutionError::ScanWarning(hits.join(", ")));
        }
        let profile = self.profiles(id)?.coordinator;
        self.begin(id, "coordinator", "coordinator")?;
        let turn_id = common::util::id::random_ulid();
        let entry = serde_json::json!({
            "turnId": turn_id, "kind": "operator", "text": message, "at": now(),
            "credential": credential.as_str(), "warnings": hits,
        });
        if let Err(e) = self.inbox.store().append_transcript(id, &entry) {
            self.end(id, None);
            return Err(e.into());
        }
        let ask = format!("Operator: {message}");
        let this = self.clone();
        let (id, tid) = (id.to_string(), turn_id.clone());
        tokio::spawn(async move {
            let res = this
                .run_coordinator(&id, &tid, profile, &ask, "coordinator")
                .await;
            this.end(&id, res.as_ref().err());
        });
        Ok(turn_id)
    }

    /// One coordinator run (a chat reply or a report), recorded in the
    /// transcript, the log and, for a report, the Overall thread.
    async fn run_coordinator(
        &self,
        id: &str,
        turn_id: &str,
        profile: AgentProfile,
        ask: &str,
        kind: &str,
    ) -> Result<(), RoleJobError> {
        let prompt = self.brief(id, Role::Coordinator, Ask::Coordinator(ask))?;
        // A replace proposal is bound to the note as the coordinator saw it.
        let seen: BTreeMap<String, String> = self
            .inbox
            .notes(id)
            .map(|(notes, _)| notes.iter().map(|n| (n.id.clone(), n.hash())).collect())
            .unwrap_or_default();
        let (mut job, dispatch) = self.dispatch(
            id,
            Role::Coordinator,
            DispatchMode::Chat,
            profile.clone(),
            prompt,
        );
        job.code = self.code_sources();
        let res = self.run_role(job).await.and_then(|out| {
            self.authorise_reply(id, &dispatch, Role::Coordinator, &out, |_| Ok(()))?;
            Ok(out)
        });
        match res {
            Ok(out) => {
                self.record_coordinator(id, turn_id, &profile, &out, kind, &seen);
                Ok(())
            }
            Err(e) => {
                let _ = self.inbox.store().append_transcript(
                    id,
                    &serde_json::json!({
                        "turnId": turn_id, "kind": "error", "agent": profile.agent,
                        "code": e.code(), "error": e.to_string(), "at": now(),
                    }),
                );
                Err(e)
            }
        }
    }

    fn record_coordinator(
        &self,
        id: &str,
        turn_id: &str,
        profile: &AgentProfile,
        out: &RoleOutput,
        kind: &str,
        seen: &BTreeMap<String, String>,
    ) {
        let store = self.inbox.store();
        let base_hashes: BTreeMap<&String, &String> = out
            .note_proposals
            .iter()
            .flatten()
            .filter_map(|p| p.note_id.as_ref())
            .filter_map(|nid| seen.get_key_value(nid))
            .collect();
        let offset = store.read_transcript(id).map(|t| t.len()).unwrap_or(0) as u64;
        let text = if kind == "report" {
            out.report
                .clone()
                .or_else(|| out.reply.clone())
                .unwrap_or_default()
        } else {
            out.reply.clone().unwrap_or_default()
        };
        let _ = store.append_transcript(
            id,
            &serde_json::json!({
                "turnId": turn_id, "kind": kind, "agent": profile.agent, "model": profile.model,
                "text": text, "noteProposals": out.note_proposals, "baseHashes": base_hashes, "problemResolutions": out.problem_resolutions,
                "redactions": out.redactions, "at": now(),
            }),
        );
        let _ = store.append_event(
            id,
            EventAuthor::system_agent(),
            None,
            InboxEventKind::CoordinatorTurn {
                turn_id: turn_id.to_string(),
                agent: profile.agent.clone(),
                model: profile.model.clone(),
                session_id: turn_id.to_string(),
                transcript_offset: offset,
            },
        );
        // A resolution is a proposal on the problem's own request; only the
        // operator's confirm resolves it.
        if let (Some(res), Ok(state)) = (&out.problem_resolutions, self.fold(id)) {
            for r in res {
                if let Some(p) = state.problems.iter().find(|p| p.problem_id == r.problem_id) {
                    let _ = self.inbox.record_proposal(
                        id,
                        &p.request_id,
                        &r.text,
                        "solution coordinator",
                    );
                }
            }
        }
        if kind == "report" && !text.is_empty() {
            let _ = self.inbox.add_comment(
                id,
                EventAuthor::system_agent(),
                Thread::Overall,
                &format!("**Coordinator report**\n\n{text}"),
            );
        }
    }

    /// Apply the `index`th note proposal of coordinator turn `turn_id`: add or
    /// replace the note, then record it as the coordinator's (the badge).
    /// The write goes through the inbox write transaction like any other:
    /// a diagram (or a note retyped to or from one) is validated as its new
    /// type, the content is scanned, and the superseded note is versioned.
    /// A scan hit is refused with `sensitive_content` and can never be
    /// confirmed here, whatever token applies the proposal (Q7).
    pub fn apply_proposal(
        &self,
        id: &str,
        turn_id: &str,
        index: usize,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        self.require_solution(id)?;
        let _applying = self.apply_lock.lock().unwrap_or_else(|e| e.into_inner());
        let transcript = self.inbox.store().read_transcript(id)?;
        if transcript
            .iter()
            .any(|e| e["kind"] == "applied" && e["turnId"] == turn_id && e["index"] == index as u64)
        {
            return Err(SolutionError::WrongPhase {
                phase: self.fold(id)?.phase,
                what: "that proposal was already applied",
            });
        }
        let turn = transcript
            .iter()
            .find(|e| e["turnId"] == turn_id && e["kind"] == "coordinator");
        let proposal = turn
            .and_then(|e| e["noteProposals"].get(index))
            .cloned()
            .ok_or_else(|| {
                SolutionError::NotFound(format!("no proposal {index} on turn {turn_id}"))
            })?;
        let base_hashes = turn.map(|e| e["baseHashes"].clone()).unwrap_or_default();
        let p: crate::services::role_runner::output::NoteProposal =
            serde_json::from_value(proposal).map_err(|e| SolutionError::NotFound(e.to_string()))?;
        let caller = Some(credential.as_str().to_string());
        let (notes, list_hash) = self.inbox.notes(id)?;
        let existing = p
            .note_id
            .as_ref()
            .and_then(|nid| notes.iter().find(|n| &n.id == nid));
        // A replace expects the note as the coordinator saw it (TS-33). Turns
        // recorded before base hashes existed fall back to the current note.
        let base = p
            .note_id
            .as_ref()
            .and_then(|nid| base_hashes[nid.as_str()].as_str().map(str::to_string));
        if existing.is_none() && base.is_some() {
            return Err(InboxStoreError::NoteConflict {
                id: id.to_string(),
                current: None,
                list_hash,
            }
            .into());
        }
        let (note, _) = match existing {
            Some(n) => self.inbox.update_note(
                id,
                &caller,
                &n.id,
                base.as_deref().unwrap_or(&n.hash()),
                NotePatch {
                    note_type: Some(p.note_type.clone()),
                    title: Some(p.title.clone()),
                    body: Some(p.body.clone()),
                },
            )?,
            None => self.inbox.add_note(
                id,
                &caller,
                &list_hash,
                &p.note_type,
                &p.title,
                &p.body,
                None,
            )?,
        };
        let hash = note.hash();
        self.inbox.store().append_event(
            id,
            EventAuthor::system_agent(),
            None,
            InboxEventKind::NoteUpserted {
                note_id: note.id.clone(),
                by: NoteAuthor::Coordinator,
                note_hash: hash.clone(),
            },
        )?;
        self.inbox.store().append_transcript(
            id,
            &serde_json::json!({"turnId": turn_id, "kind": "applied", "index": index, "noteId": note.id, "at": now()}),
        )?;
        self.inbox.record_gated_action(
            id,
            "coordinator.proposal.applied",
            credential,
            Some(&hash),
        )?;
        Ok(serde_json::json!({ "noteId": note.id, "hash": hash }))
    }

    // --- pipeline ------------------------------------------------------

    /// The reviewer for this item, or why it may not run (checked before any
    /// job starts, so a refusal costs nothing).
    fn reviewer(&self, id: &str) -> Result<(AgentProfile, AgentProfile), SolutionError> {
        let p = self.profiles(id)?;
        let reviewer = reviewer_for(&p.designer, p.solution_reviewer.as_ref())
            .map_err(SolutionError::NotIndependent)?;
        Ok((p.designer, reviewer))
    }

    /// The operator's start (UC-03): analyst, then architect, then round 1.
    pub fn start_design(
        self: &Arc<Self>,
        id: &str,
        credential: CredentialClass,
    ) -> Result<(), SolutionError> {
        self.require_open_solution(id)?;
        let state = self.fold(id)?;
        let retry = state.phase == SolutionPhase::Designing && !self.job(id).running;
        if state.phase != SolutionPhase::Requirements && !retry {
            return Err(SolutionError::WrongPhase {
                phase: state.phase,
                what: "design was already started",
            });
        }
        let (designer, reviewer) = self.reviewer(id)?;
        self.begin(id, "start_design", "analyst")?;
        if let Err(e) = self.phase_to(id, SolutionPhase::Designing) {
            self.end(id, None);
            return Err(e);
        }
        self.inbox
            .record_gated_action(id, "solution.design.started", credential, None)?;
        let this = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            let res = this.design_then_review(&id, designer, reviewer, None).await;
            this.after_job(&id, res.as_ref().err());
        });
        Ok(())
    }

    /// The operator's review (UC-04): retry the automatic rounds of this
    /// cycle (a failed run, or a revision the operator asked for), or, with
    /// `new_cycle`, a fresh cycle of at most three rounds after review has
    /// ended. Any client-supplied round number is ignored by construction:
    /// rounds come from the log.
    pub fn review(
        self: &Arc<Self>,
        id: &str,
        new_cycle: bool,
        credential: CredentialClass,
    ) -> Result<(), SolutionError> {
        self.require_open_solution(id)?;
        let events = self.inbox.events(id)?;
        let state = fold_solution(id, &events);
        // A daemon that stopped mid-round (before job records existed to
        // recover it) left the item reviewing with nothing running.
        let stranded = state.phase == SolutionPhase::Reviewing && !self.job(id).running;
        if new_cycle {
            if !matches!(
                state.phase,
                SolutionPhase::Escalated | SolutionPhase::Agreed
            ) {
                return Err(SolutionError::WrongPhase {
                    phase: state.phase,
                    what: "a new cycle starts only after review ends",
                });
            }
            if self.job(id).running {
                return Err(SolutionError::Busy);
            }
            self.inbox.store().append_event_once(
                id,
                EventAuthor::operator(),
                None,
                InboxEventKind::ReviewCycleStarted {
                    level: ReviewLevel::Solution,
                    scope: id.to_string(),
                    cycle: state.cycle + 1,
                },
            )?;
            self.phase_to(id, SolutionPhase::Revising)?;
        } else if stranded {
            self.phase_to(id, SolutionPhase::Revising)?;
        } else if state.phase != SolutionPhase::Revising {
            if state.phase == SolutionPhase::Escalated
                || next_round(&events, ReviewLevel::Solution, id).is_err()
            {
                return Err(SolutionError::RoundLimit {
                    max: MAX_REVIEW_ROUNDS,
                });
            }
            return Err(SolutionError::WrongPhase {
                phase: state.phase,
                what: "a review round follows a round that asked for changes",
            });
        }
        let events = self.inbox.events(id)?;
        if next_round(&events, ReviewLevel::Solution, id).is_err() {
            return Err(SolutionError::RoundLimit {
                max: MAX_REVIEW_ROUNDS,
            });
        }
        let (designer, reviewer) = self.reviewer(id)?;
        self.begin(
            id,
            if new_cycle { "new_cycle" } else { "next_round" },
            "architect",
        )?;
        self.inbox.record_gated_action(
            id,
            if new_cycle {
                "solution.review.new_cycle"
            } else {
                "solution.review.next_round"
            },
            credential,
            None,
        )?;
        let findings = self.last_findings(id);
        let this = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            let res = this
                .design_then_review(&id, designer, reviewer, Some(findings))
                .await;
            this.after_job(&id, res.as_ref().err());
        });
        Ok(())
    }

    fn last_findings(&self, id: &str) -> String {
        let state = match self.fold(id) {
            Ok(s) => s,
            Err(_) => return String::new(),
        };
        let Some(last) = state.rounds.last() else {
            return String::new();
        };
        let text: Vec<String> = self
            .inbox
            .store()
            .read_transcript(id)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| {
                e["kind"] == "review"
                    && e["round"] == last.round.round as u64
                    && e["cycle"] == last.round.cycle as u64
            })
            .flat_map(|e| {
                e["problems"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| {
                        format!(
                            "{}: {} — {}",
                            p["problem_id"].as_str().unwrap_or("?"),
                            p["title"].as_str().unwrap_or(""),
                            p["detail"].as_str().unwrap_or("")
                        )
                    })
            })
            .collect();
        text.join("\n")
    }

    /// Write a reply's documents once it is authorised. Each write expects
    /// the hash seen under the lock, so an edit in between refuses it.
    async fn write_docs(
        &self,
        id: &str,
        dispatch_id: &str,
        role: Role,
        out: &RoleOutput,
    ) -> Result<BTreeMap<String, String>, RoleJobError> {
        let seen = self.authorise_reply(id, dispatch_id, role, out, |docs| Ok(docs.clone()))?;
        let mut written = BTreeMap::new();
        for d in out.documents.iter().flatten() {
            let hash = self
                .inbox
                .store()
                .write_solution_doc(
                    id,
                    &d.name,
                    &d.content,
                    seen.get(&d.name).map(String::as_str),
                )
                .map_err(|e| match e {
                    common::adapters::inbox_store::InboxStoreError::DocConflict { .. } => {
                        RoleJobError::StaleReply(format!("{} changed while the job ran", d.name))
                    }
                    e => RoleJobError::AgentFailed(format!("writing {}: {e}", d.name)),
                })?;
            written.insert(d.name.clone(), hash);
        }
        Ok(written)
    }

    /// Analyst (first design only), then architect and reviewer for at most
    /// three rounds. Stops when they agree, or after round 3.
    async fn design_then_review(
        &self,
        id: &str,
        designer: AgentProfile,
        reviewer: AgentProfile,
        findings: Option<String>,
    ) -> Result<(), RoleJobError> {
        if findings.is_none() {
            self.step(id, "analyst");
            let prompt = self.brief(id, Role::SystemAnalyst, Ask::Analyst)?;
            let (mut job, dispatch) = self.dispatch(
                id,
                Role::SystemAnalyst,
                DispatchMode::Design,
                designer.clone(),
                prompt,
            );
            job.code = self.code_sources();
            let out = self.run_role(job).await?;
            self.write_docs(id, &dispatch, Role::SystemAnalyst, &out)
                .await?;
        }
        let mut findings = findings;
        loop {
            self.step(id, "architect");
            let prompt = self.brief(
                id,
                Role::SolutionsArchitect,
                Ask::Architect(findings.as_deref()),
            )?;
            let (job, dispatch) = self.dispatch(
                id,
                Role::SolutionsArchitect,
                DispatchMode::Design,
                designer.clone(),
                prompt,
            );
            let out = self.run_role(job).await?;
            self.write_docs(id, &dispatch, Role::SolutionsArchitect, &out)
                .await?;
            self.keep(
                id,
                "moving the solution to reviewing",
                self.phase_to(id, SolutionPhase::Reviewing),
            );
            if !self.review_round(id, reviewer.clone()).await? {
                break;
            }
            findings = Some(self.last_findings(id));
        }
        Ok(())
    }

    /// Problems the daemon itself finds: an affected project that is not
    /// registered, or no affected-projects table at all (UC-03a).
    fn validation_problems(
        &self,
        id: &str,
    ) -> Vec<crate::services::role_runner::output::ProblemOut> {
        use crate::services::role_runner::output::ProblemOut;
        let design = self
            .inbox
            .store()
            .read_solution_doc(id, "solution-design.md")
            .ok()
            .flatten()
            .map(|(t, _)| t)
            .unwrap_or_default();
        let registered: Vec<String> = self
            .inbox
            .registered_projects()
            .iter()
            .flat_map(|p| {
                [
                    p.name.to_ascii_lowercase(),
                    std::path::Path::new(&p.path)
                        .file_name()
                        .map(|f| f.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default(),
                ]
            })
            .collect();
        match affected_projects(&design) {
            None => vec![ProblemOut {
                problem_id: Some("P-PROJECTS".into()),
                title: "No affected projects table".into(),
                detail: "solution-design.md must name the affected registered projects in an \"Affected projects\" table.".into(),
                task: None,
            }],
            Some(names) => names
                .into_iter()
                .filter(|n| !registered.contains(&n.to_ascii_lowercase()))
                .map(|n| {
                    let slug: String = n
                        .to_ascii_uppercase()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                        .collect();
                    ProblemOut {
                        problem_id: Some(format!("P-UNREGISTERED-{slug}")),
                        title: format!("Unregistered project: {n}"),
                        detail: format!(
                            "{n} is named as an affected project but is not a registered Sebenza project. Register it, or change the design."
                        ),
                        task: None,
                    }
                })
                .collect(),
        }
    }

    /// One review round. `true` means the same job should revise and review
    /// again; `false` means the cycle has settled (agreed, or escalated).
    async fn review_round(&self, id: &str, reviewer: AgentProfile) -> Result<bool, RoleJobError> {
        self.step(id, "reviewer");
        let events = self
            .inbox
            .events(id)
            .map_err(|e| RoleJobError::AgentFailed(e.to_string()))?;
        let Ok(round) = next_round(&events, ReviewLevel::Solution, id) else {
            return Ok(false);
        };
        // The brief: acceptance criteria the design must cover.
        let findings = self.last_findings(id);
        let prompt = self.brief(
            id,
            Role::SolutionReviewer,
            Ask::Reviewer {
                round: round.round,
                findings: &findings,
            },
        )?;
        let (job, dispatch) = self.dispatch(
            id,
            Role::SolutionReviewer,
            DispatchMode::Review,
            reviewer.clone(),
            prompt,
        );
        let out = self.run_role(job).await?;
        // Only now, with a valid verdict, is the round consumed.
        let mut problems = out.problems.clone().unwrap_or_default();
        problems.extend(self.validation_problems(id));
        for (i, p) in problems.iter_mut().enumerate() {
            if p.problem_id.as_deref().is_none_or(str::is_empty) {
                p.problem_id = Some(format!("P-{}", i + 1));
            }
        }
        let verdict = if problems.is_empty() {
            out.verdict.unwrap_or(ReviewVerdict::Changes)
        } else {
            ReviewVerdict::Changes
        };
        let problem_ids: Vec<String> = problems
            .iter()
            .filter_map(|p| p.problem_id.clone())
            .collect();
        let store = self.inbox.store();
        // The verdict binds to the documents the reviewer was given: if they
        // changed while it ran, it is dropped and no round is consumed.
        // Without this event the round is not counted and its verdict is
        // lost, so it fails the job rather than carrying on.
        self.authorise_reply(id, &dispatch, Role::SolutionReviewer, &out, |docs| {
            let doc_hashes: BTreeMap<String, String> = docs
                .iter()
                .filter(|(n, _)| !n.starts_with("handover/"))
                .map(|(n, h)| (n.clone(), h.clone()))
                .collect();
            store
                .append_event_once(
                    id,
                    EventAuthor::system_agent(),
                    None,
                    InboxEventKind::ReviewRoundRecorded {
                        round: round.clone(),
                        verdict,
                        reviewer,
                        doc_hashes,
                        problem_ids,
                    },
                )
                .map_err(|e| RoleJobError::AgentFailed(format!("recording the review round: {e}")))
        })?;
        self.keep(
            id,
            "adding the review to the transcript",
            store.append_transcript(
                id,
                &serde_json::json!({
                    "kind": "review", "round": round.round, "cycle": round.cycle, "verdict": verdict,
                    "problems": problems, "report": out.report, "at": now(),
                }),
            ),
        );
        let comment = self.inbox.add_comment(
            id,
            EventAuthor::system_agent(),
            Thread::Overall,
            &format!(
                "Solution review round {} of {MAX_REVIEW_ROUNDS}: {}{}",
                round.round,
                if verdict == ReviewVerdict::Agreed {
                    "agreed"
                } else {
                    "changes requested"
                },
                if problems.is_empty() {
                    String::new()
                } else {
                    format!(" ({} problems)", problems.len())
                }
            ),
        );
        self.keep(id, "posting the review comment", comment);
        let designer = self.profiles(id).map(|p| p.coordinator).ok();
        if verdict == ReviewVerdict::Agreed {
            self.keep(
                id,
                "moving the solution to agreed",
                self.phase_to(id, SolutionPhase::Agreed),
            );
        } else if round.round < MAX_REVIEW_ROUNDS {
            // The architect may only write while revising. The job stays
            // running, so the operator is not asked to start this round.
            self.phase_to(id, SolutionPhase::Revising).map_err(|e| {
                RoleJobError::AgentFailed(format!("moving the solution to revising: {e}"))
            })?;
            return Ok(true);
        } else {
            // Round 3 without agreement: one request per problem (FR-18).
            for p in &problems {
                let raised = store.append_event_once(
                    id,
                    EventAuthor::system_agent(),
                    None,
                    InboxEventKind::ProblemRaised {
                        request_id: common::util::id::random_ulid(),
                        problem_id: format!(
                            "c{}-{}",
                            round.cycle,
                            p.problem_id.clone().unwrap_or_default()
                        ),
                        round: round.clone(),
                        title: p.title.clone(),
                        detail: p.detail.clone(),
                        warnings: scan_hits(&p.detail),
                    },
                );
                self.keep(id, "raising an escalated problem", raised);
            }
            self.keep(
                id,
                "moving the solution to escalated",
                self.phase_to(id, SolutionPhase::Escalated),
            );
        }
        // The coordinator reports on agreement or escalation (FR-19).
        if let Some(coordinator) = designer {
            self.step(id, "report");
            let state = self.fold(id).ok();
            let ask = format!(
                "Review has ended ({}). Write the report for the operator in `report`: what was agreed, what is open, which projects are affected. Keep `reply` to one line.",
                state
                    .map(|s| format!("{:?}", s.phase).to_lowercase())
                    .unwrap_or_default()
            );
            let tid = common::util::id::random_ulid();
            if self
                .run_coordinator(id, &tid, coordinator, &ask, "report")
                .await
                .is_err()
            {
                self.jobs.warn(
                    id,
                    "the coordinator's report failed; a fallback comment was posted instead",
                );
                let _ = self.inbox.add_comment(
                    id,
                    EventAuthor::system_agent(),
                    Thread::Overall,
                    &format!(
                        "**Coordinator report** (the coordinator could not be reached)\n\nReview ended after round {} of {MAX_REVIEW_ROUNDS}: {}.",
                        round.round,
                        if verdict == ReviewVerdict::Agreed { "agreed" } else { "escalated; one request per open problem" }
                    ),
                );
            }
        }
        Ok(false)
    }

    // --- hand edits ----------------------------------------------------

    pub fn edit_doc(
        &self,
        id: &str,
        name: &str,
        content: &str,
        expected: &str,
        credential: CredentialClass,
    ) -> Result<String, SolutionError> {
        self.require_solution(id)?;
        if self.job(id).running {
            return Err(SolutionError::Busy);
        }
        let expected = (!expected.is_empty()).then_some(expected);
        let hash = self
            .inbox
            .store()
            .write_solution_doc(id, name, content, expected)?;
        self.inbox
            .record_gated_action(id, "solution.doc.edited", credential, Some(&hash))?;
        Ok(hash)
    }

    /// Resolve an escalated problem by hand (UC-04c): confirms its request
    /// with the operator's note, without touching any other problem.
    /// Resolve one escalated problem. Without `force` the answer goes through
    /// the problem's request (open, or proposed: the note replaces the
    /// coordinator's proposal). With `force` the problem is closed whatever
    /// state its request is in, and a request still waiting is dismissed so
    /// it leaves the queue.
    pub fn resolve_problem(
        &self,
        id: &str,
        problem_id: &str,
        note: &str,
        force: bool,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        use common::domain::inbox_events::{RequestStatus, fold_requests};
        use common::domain::solution::ProblemStatus;
        self.require_solution(id)?;
        let events = self.inbox.events(id)?;
        let state = fold_solution(id, &events);
        let p = state
            .problems
            .iter()
            .find(|p| p.problem_id == problem_id)
            .ok_or_else(|| SolutionError::NotFound(format!("no problem {problem_id}")))?;
        let request = fold_requests(&events)
            .into_iter()
            .find(|r| r.request_id == p.request_id)
            .ok_or_else(|| SolutionError::NotFound(format!("no request for {problem_id}")))?;
        // Resolving twice (a double-click, two tabs) is not an error.
        if p.status == ProblemStatus::Resolved {
            return Ok(serde_json::to_value(request).unwrap_or_default());
        }
        if force {
            return self.force_resolve_problem(id, problem_id, &request, note, credential);
        }
        let text = if note.trim().is_empty() {
            "Resolved by the operator's edit to the design.".to_string()
        } else {
            note.to_string()
        };
        // The hash binds to what the operator was shown: the coordinator's
        // proposal when there is one, otherwise the operator's own text.
        let shown = match (request.status, request.proposal.as_deref()) {
            (RequestStatus::Proposed, Some(proposal)) => content_hash(proposal),
            (RequestStatus::Open | RequestStatus::Proposed, _) => content_hash(&text),
            (status, _) => {
                return Err(SolutionError::Invalid(format!(
                    "the request for {problem_id} is {status:?}, so it cannot take an answer; \
                     force-resolve the problem instead"
                )));
            }
        };
        let request = self.inbox.confirm_resolution(
            id,
            &p.request_id,
            Some(&text),
            &shown,
            Some(credential.as_str().to_string()),
        )?;
        self.inbox.record_gated_action(
            id,
            "solution.problem.resolved",
            credential,
            request.content_hash.as_deref(),
        )?;
        Ok(serde_json::to_value(request).unwrap_or_default())
    }

    /// Close a problem whatever its request's state. Records the operator's
    /// note, then dismisses the request if it is still waiting so it stops
    /// asking for an answer.
    fn force_resolve_problem(
        &self,
        id: &str,
        problem_id: &str,
        request: &common::domain::inbox_events::RequestView,
        note: &str,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        use common::domain::inbox_events::RequestStatus;
        let note = if note.trim().is_empty() {
            "Force-resolved by the operator.".to_string()
        } else {
            note.to_string()
        };
        self.inbox.store().append_event_once(
            id,
            EventAuthor {
                caller: Some(credential.as_str().to_string()),
                ..EventAuthor::operator()
            },
            None,
            InboxEventKind::ProblemForceResolved {
                problem_id: problem_id.to_string(),
                note: note.clone(),
                credential,
            },
        )?;
        let request = if matches!(
            request.status,
            RequestStatus::Open | RequestStatus::Proposed | RequestStatus::DeliveryFailed
        ) {
            self.inbox
                .dismiss_request(id, &request.request_id, credential)?
        } else {
            request.clone()
        };
        self.inbox.record_gated_action(
            id,
            "solution.problem.force_resolved",
            credential,
            Some(&content_hash(&note)),
        )?;
        Ok(serde_json::to_value(request).unwrap_or_default())
    }

    /// The solution view: folded state (approvals voided by later edits
    /// shown as such), document hashes, job and profiles.
    pub fn view(&self, id: &str) -> Result<serde_json::Value, SolutionError> {
        let d = self.draft(id)?;
        let state = self.state_now(id)?;
        let docs = self.inbox.store().solution_docs(id)?;
        let design = self.design_docs(id)?;
        let converted = Self::converted_projects(&d);
        let handovers: Vec<serde_json::Value> = state
            .handovers
            .iter()
            .map(|h| {
                let was_converted = converted.contains(&h.project);
                let slug = self.slug_for(&h.project);
                let words = self
                    .inbox
                    .store()
                    .read_solution_doc(id, &format!("handover/{slug}.md"))
                    .ok()
                    .flatten()
                    .map(|(text, _)| text.split_whitespace().count());
                serde_json::json!({
                    "project": h.project,
                    "slug": slug,
                    "status": h.status,
                    "words": words,
                    "wordLimit": HANDOVER_WORD_LIMIT,
                    "instructionHash": h.instruction_hash,
                    "approvalValid": state.handover_approval_valid(&h.project, &h.instruction_hash),
                    // R-D4: the worktree's copy no longer matches the inbox.
                    "copyStale": was_converted && h.approved_hash.as_deref() != Some(h.instruction_hash.as_str()),
                    "rejection": h.rejection,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "kind": d.frontmatter.kind(),
            "state": state,
            "roundOf": MAX_REVIEW_ROUNDS,
            "documents": docs,
            "designHash": design_hash(&design),
            "designApprovalValid": state.design_approval_valid(&design),
            "handovers": handovers,
            "job": self.job(id),
            // The full record: steps, runs, and an explained failure.
            "jobRecord": self.jobs.latest(id),
            "profiles": self.profiles(id).ok(),
        }))
    }

    // --- approval and handover (UC-06, FR-19..FR-21) ---------------------

    /// The folded state with conversions applied.
    fn state_now(&self, id: &str) -> Result<SolutionState, SolutionError> {
        let d = self.draft(id)?;
        let mut state = self.fold(id)?;
        common::domain::solution::mark_converted(&mut state, &Self::converted_projects(&d));
        Ok(state)
    }

    fn converted_projects(d: &common::domain::model::InboxDraft) -> Vec<String> {
        d.frontmatter
            .conversions
            .iter()
            .filter(|c| c.get("outcome").and_then(|o| o.as_str()) == Some("created"))
            .filter_map(|c| {
                c.get("projectPath")
                    .and_then(|p| p.as_str())
                    .map(str::to_string)
            })
            .collect()
    }

    /// The design documents an approval binds to (everything but handovers).
    fn design_docs(&self, id: &str) -> Result<BTreeMap<String, String>, SolutionError> {
        Ok(self
            .inbox
            .store()
            .solution_docs(id)?
            .into_iter()
            .filter(|(n, _)| !n.starts_with("handover/"))
            .collect())
    }

    fn slug_for(&self, project_path: &str) -> String {
        self.inbox
            .registered_projects()
            .iter()
            .find(|p| p.path == project_path)
            .map(|p| project_slug(&p.name))
            .unwrap_or_else(|| project_slug(project_path.rsplit('/').next().unwrap_or("")))
    }

    fn project_for_slug(
        &self,
        slug: &str,
    ) -> Result<crate::adapters::projects_registry::ProjectEntry, SolutionError> {
        self.inbox
            .registered_projects()
            .into_iter()
            .find(|p| project_slug(&p.name) == slug)
            .ok_or_else(|| SolutionError::NotFound(format!("no registered project {slug}")))
    }

    /// Approve the design as it stands: bound to every document's SHA-256,
    /// recorded once per document set, under the item lock so no edit can
    /// land between hashing and recording (FT-07, TS-24).
    pub fn approve_design(
        &self,
        id: &str,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        self.require_solution(id)?;
        if self.job(id).running {
            return Err(SolutionError::Busy);
        }
        let store = self.inbox.store();
        let (hashes, appended) = store.with_item_lock(id, || -> Result<_, SolutionError> {
            let state = self.fold(id)?;
            if !matches!(
                state.phase,
                SolutionPhase::Agreed
                    | SolutionPhase::Escalated
                    | SolutionPhase::Approved
                    | SolutionPhase::Handover
            ) {
                return Err(SolutionError::WrongPhase {
                    phase: state.phase,
                    what: "the design is approved after review ends",
                });
            }
            if state.open_problems() > 0 {
                return Err(SolutionError::WrongPhase {
                    phase: state.phase,
                    what: "resolve every escalated problem first",
                });
            }
            let hashes = self.design_docs(id)?;
            if hashes.is_empty() {
                return Err(SolutionError::NotFound(
                    "there is no design to approve".into(),
                ));
            }
            let (_, appended) = store.append_event_once(
                id,
                EventAuthor {
                    caller: Some(credential.as_str().to_string()),
                    ..EventAuthor::operator()
                },
                None,
                InboxEventKind::DesignApproved {
                    doc_hashes: hashes.clone(),
                    credential,
                },
            )?;
            Ok((hashes, appended))
        })?;
        if self.fold(id)?.phase != SolutionPhase::Handover {
            let _ = self.phase_to(id, SolutionPhase::Approved);
        }
        let h = design_hash(&hashes);
        if appended {
            self.inbox
                .record_gated_action(id, "solution.design.approved", credential, Some(&h))?;
        }
        Ok(serde_json::json!({ "designHash": h, "docHashes": hashes, "recorded": appended }))
    }

    fn require_design_approved(&self, id: &str) -> Result<BTreeMap<String, String>, SolutionError> {
        let current = self.design_docs(id)?;
        if !self.fold(id)?.design_approval_valid(&current) {
            return Err(SolutionError::ApprovalRequired(
                "the design is not approved as it now stands; approve it again".into(),
            ));
        }
        Ok(current)
    }

    /// Draft one instruction per affected registered project (the architect
    /// in handover mode), each recorded with its SHA-256 (UC-06).
    pub fn draft_handovers(
        self: &Arc<Self>,
        id: &str,
        credential: CredentialClass,
    ) -> Result<(), SolutionError> {
        self.require_open_solution(id)?;
        let docs = self.require_design_approved(id)?;
        let design = self
            .inbox
            .store()
            .read_solution_doc(id, "solution-design.md")?
            .map(|(t, _)| t)
            .unwrap_or_default();
        let registered = self.inbox.registered_projects();
        let projects: Vec<_> = affected_projects(&design)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|n| {
                registered
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(&n))
                    .cloned()
            })
            .collect();
        if projects.is_empty() {
            return Err(SolutionError::NotFound(
                "the design names no registered affected project".into(),
            ));
        }
        let designer = self.profiles(id)?.designer;
        self.begin(id, "draft_handovers", "handover")?;
        self.inbox.record_gated_action(
            id,
            "solution.handover.drafted",
            credential,
            Some(&design_hash(&docs)),
        )?;
        let this = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            let mut failure = None;
            for p in projects {
                if let Err(e) = this.draft_one(&id, &p, designer.clone(), &docs).await {
                    failure = Some(e);
                    break;
                }
            }
            if failure.is_none() {
                let _ = this.phase_to(&id, SolutionPhase::Handover);
            }
            this.end(&id, failure.as_ref());
        });
        Ok(())
    }

    async fn draft_one(
        &self,
        id: &str,
        project: &crate::adapters::projects_registry::ProjectEntry,
        designer: AgentProfile,
        docs: &BTreeMap<String, String>,
    ) -> Result<(), RoleJobError> {
        let slug = project_slug(&project.name);
        let name = format!("handover/{slug}.md");
        let prompt = format!(
            "{}MODE: handover-{slug}\n{}{}\nDesign documents in the project's worktree:\n{}\n\n\
             Handover mode: write {name} for project {} ({}), in at most {HANDOVER_WORD_LIMIT} words. \
             Point to these files by path and heading instead of repeating them.",
            briefs::header(Role::SolutionsArchitect, None),
            self.notes_block(id).unwrap_or_default(),
            self.briefs.docs_block(id).unwrap_or_default(),
            docs.keys()
                .map(|n| format!("- {}", solution_doc_rel_path(n)))
                .collect::<Vec<_>>()
                .join("\n"),
            project.name,
            project.path,
        );
        let (job, dispatch) = self.dispatch(
            id,
            Role::SolutionsArchitect,
            DispatchMode::Handover(slug.clone()),
            designer,
            prompt,
        );
        let out = self.run_role(job).await?;
        out.documents
            .iter()
            .flatten()
            .find(|d| d.name == name)
            .ok_or_else(|| {
                RoleJobError::AgentFailed(format!("the architect did not write {name}"))
            })?;
        let written = self
            .write_docs(id, &dispatch, Role::SolutionsArchitect, &out)
            .await?;
        let hash = written.get(&name).cloned().unwrap_or_default();
        self.record_draft(
            id,
            &project.path,
            &hash,
            &design_hash(docs),
            &handover_branch(&slug),
            None,
        )
        .map_err(|e| RoleJobError::AgentFailed(e.to_string()))
    }

    fn record_draft(
        &self,
        id: &str,
        project: &str,
        instruction_hash: &str,
        design: &str,
        branch: &str,
        base: Option<String>,
    ) -> Result<(), SolutionError> {
        self.inbox.store().append_event(
            id,
            EventAuthor::system_agent(),
            None,
            InboxEventKind::HandoverDrafted {
                project: project.to_string(),
                instruction_hash: instruction_hash.to_string(),
                design_hash: design.to_string(),
                branch: branch.to_string(),
                base,
            },
        )?;
        Ok(())
    }

    /// Edit a project's instruction (and its branch or base). Changed text
    /// voids an approval of the old text.
    #[allow(clippy::too_many_arguments)]
    pub fn edit_handover(
        &self,
        id: &str,
        slug: &str,
        content: Option<&str>,
        expected: &str,
        branch: Option<&str>,
        base: Option<&str>,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        self.require_solution(id)?;
        let project = self.project_for_slug(slug)?;
        let state = self.state_now(id)?;
        let h = state
            .handovers
            .iter()
            .find(|h| h.project == project.path)
            .cloned()
            .ok_or_else(|| SolutionError::NotFound(format!("no handover drafted for {slug}")))?;
        let name = format!("handover/{slug}.md");
        let hash = match content {
            Some(text) => self
                .inbox
                .store()
                .write_solution_doc(id, &name, text, Some(expected))?,
            None => h.instruction_hash.clone(),
        };
        let branch = branch.map(str::to_string).unwrap_or(h.branch.clone());
        let base = base.map(str::to_string).or(h.base.clone());
        self.record_draft(id, &project.path, &hash, &h.design_hash, &branch, base)?;
        self.inbox
            .record_gated_action(id, "solution.handover.edited", credential, Some(&hash))?;
        Ok(serde_json::json!({ "instructionHash": hash, "branch": branch }))
    }

    /// Approve one project's instruction exactly as shown (`expected` is the
    /// hash the operator saw) and create its one worktree with those bytes as
    /// `solution-handover.md`. Recorded once per (item, project, hash): a
    /// repeat creates nothing (FT-08).
    ///
    /// `agents` picks the worktree's work and reviewer/test agents; each unset
    /// one defaults to the item's effective designer and project reviewer. The
    /// pair is checked for independence before anything is recorded.
    pub fn approve_handover(
        &self,
        id: &str,
        slug: &str,
        expected: &str,
        agents: HandoverAgents,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        self.require_solution(id)?;
        let project = self.project_for_slug(slug)?;
        // The conversion holds the item's job slot from before the freeze
        // check until its outcome is recorded, so a close cannot interleave
        // (UC-04b); the guard ends the job on every path, panics included.
        let branch = self
            .state_now(id)?
            .handovers
            .iter()
            .find(|h| h.project == project.path)
            .map(|h| h.branch.clone())
            .unwrap_or_default();
        self.jobs
            .begin_with(
                id,
                "convert",
                "convert",
                Some(crate::services::solution_jobs::JobTarget {
                    project: project.path.clone(),
                    branch,
                }),
            )
            .ok_or(SolutionError::Busy)?;
        let mut guard = ConvertJobGuard {
            svc: self,
            id,
            failure: Some(RoleJobError::AgentFailed("the conversion stopped".into())),
        };
        let res = self.approve_handover_locked(id, slug, &project, expected, agents, credential);
        guard.failure = res
            .as_ref()
            .err()
            .map(|e| RoleJobError::AgentFailed(e.to_string()));
        res
    }

    fn approve_handover_locked(
        &self,
        id: &str,
        slug: &str,
        project: &crate::adapters::projects_registry::ProjectEntry,
        expected: &str,
        agents: HandoverAgents,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        let effective = self.profiles(id)?;
        let work = agents.work.unwrap_or(effective.designer);
        // The item's project reviewer is only a default: one that is not
        // independent of the chosen work agent is dropped, not an error.
        let defaults = common::domain::factory::FactoryConfig {
            project: common::domain::factory::ProjectProfiles {
                reviewer: effective.project_reviewer,
            },
            ..Default::default()
        };
        let reviewer = common::domain::factory::resolve_worktree_reviewer(
            &work,
            agents.reviewer.as_ref(),
            &defaults,
        )
        .map_err(|e| SolutionError::Invalid(e.to_string()))?;
        let name = format!("handover/{slug}.md");
        let store = self.inbox.store();
        let (target, handover, appended) = store.with_item_lock(id, || -> Result<_, SolutionError> {
            let docs = self.require_design_approved(id)?;
            let state = self.state_now(id)?;
            let h = state
                .handovers
                .iter()
                .find(|h| h.project == project.path)
                .cloned()
                .ok_or_else(|| SolutionError::NotFound(format!("no handover drafted for {slug}")))?;
            // A rejected handover is never approved or converted (FR-14).
            if h.status == common::domain::solution::HandoverStatus::Rejected {
                return Err(SolutionError::HandoverState(format!(
                    "the handover for {slug} was rejected; re-draft it before approving"
                )));
            }
            // One worktree per project: once converted, a later edit only
            // makes its copy stale (shown in the view), never a second one.
            if Self::converted_projects(&self.draft(id)?).contains(&project.path) {
                return Err(SolutionError::AlreadyConverted(project.name.clone()));
            }
            let (text, current) = store
                .read_solution_doc(id, &name)?
                .ok_or_else(|| SolutionError::NotFound(format!("no document {name}")))?;
            if current != h.instruction_hash || current != expected {
                return Err(SolutionError::ApprovalRequired(
                    "the instruction changed since it was shown; reload and approve again".into(),
                ));
            }
            // The bytes behind the approved hashes, for the worktree.
            let mut documents = Vec::with_capacity(docs.len());
            for (name, hash) in &docs {
                match store.read_solution_doc(id, name)? {
                    Some((text, now)) if now == *hash => documents.push(SolutionDoc {
                        name: name.clone(),
                        hash: now,
                        text,
                    }),
                    _ => {
                        return Err(SolutionError::ApprovalRequired(format!(
                            "{name} changed since the design was approved; approve it again"
                        )));
                    }
                }
            }
            let design = design_hash(&docs);
            // Already approved as it stands but not converted: an earlier
            // conversion failed. Retry it instead of silently doing nothing.
            // Otherwise record the approval; the state check under the item
            // lock is what stops a double record, so a re-approval after a
            // defer of the same text is not swallowed by the event's key.
            let already = h.status == common::domain::solution::HandoverStatus::Approved
                && h.approved_hash.as_deref() == Some(current.as_str());
            let appended = if already {
                false
            } else {
                store.append_event(
                    id,
                    EventAuthor {
                        caller: Some(credential.as_str().to_string()),
                        ..EventAuthor::operator()
                    },
                    None,
                    InboxEventKind::HandoverApproved {
                        project: project.path.clone(),
                        instruction_hash: current.clone(),
                        design_hash: design.clone(),
                        branch: h.branch.clone(),
                        base: h.base.clone(),
                        credential,
                    },
                )?;
                true
            };
            let target = ConversionTarget {
                agent_model: work.model.clone(),
                reviewer: reviewer.clone(),
                project_path: project.path.clone(),
                branch: h.branch.clone(),
                base_branch: h.base.clone(),
                agent_id: Some(work.agent.clone()),
                prompt: "Implement the approved solution handover in .ai/sebenza/solution-handover.md. It is the operator-approved instruction for this project. The approved requirements and solution design it refers to are in .ai/sebenza/solution/.".into(),
                system_instruction: None,
                architect_first: None,
            };
            let handover = SolutionHandover {
                project: project.path.clone(),
                design_hash: design,
                instruction_hash: current,
                text,
                documents,
            };
            Ok((target, handover, appended))
        })?;
        self.inbox.record_gated_action(
            id,
            if appended {
                "solution.handover.approved"
            } else {
                "solution.handover.conversion_retried"
            },
            credential,
            Some(&handover.instruction_hash),
        )?;
        let converter = self
            .converter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| SolutionError::NotFound("no worktree runner is configured".into()))?;
        let outcome = converter
            .convert(id, &target, &handover)
            .map_err(|e| SolutionError::Agent(RoleJobError::AgentFailed(e)))?;
        // The approval stands; say why the worktree is missing so the
        // operator can fix it and approve again to retry.
        if outcome.outcome != "created" {
            return Err(SolutionError::ConversionFailed(
                outcome
                    .error
                    .clone()
                    .unwrap_or_else(|| "the worktree was not created".into()),
            ));
        }
        Ok(serde_json::json!({
            "recorded": appended,
            "instructionHash": handover.instruction_hash,
            "outcome": outcome,
        }))
    }

    /// One handover as the chat reads it: the stored text and its hash, read
    /// fresh on every turn (FR-20). Fails when the item is not a solution, the
    /// slug names no registered project, or no handover is drafted for it.
    pub fn handover_for_chat(
        &self,
        id: &str,
        slug: &str,
    ) -> Result<(String, String), SolutionError> {
        self.require_solution(id)?;
        let project = self.project_for_slug(slug)?;
        let state = self.state_now(id)?;
        if !state.handovers.iter().any(|h| h.project == project.path) {
            return Err(SolutionError::NotFound(format!(
                "no handover drafted for {slug}"
            )));
        }
        let (text, hash) = self
            .inbox
            .store()
            .read_solution_doc(id, &format!("handover/{slug}.md"))?
            .ok_or_else(|| SolutionError::NotFound(format!("no handover document for {slug}")))?;
        Ok((text, hash))
    }

    pub fn defer_handover(
        &self,
        id: &str,
        slug: &str,
        credential: CredentialClass,
    ) -> Result<(), SolutionError> {
        self.require_solution(id)?;
        let project = self.project_for_slug(slug)?;
        let store = self.inbox.store();
        store.with_item_lock(id, || -> Result<(), SolutionError> {
            let state = self.state_now(id)?;
            if state.handovers.iter().any(|h| {
                h.project == project.path
                    && h.status == common::domain::solution::HandoverStatus::Rejected
            }) {
                return Err(SolutionError::HandoverState(format!(
                    "the handover for {slug} was rejected"
                )));
            }
            store.append_event(
                id,
                EventAuthor {
                    caller: Some(credential.as_str().to_string()),
                    ..EventAuthor::operator()
                },
                None,
                InboxEventKind::HandoverDeferred {
                    project: project.path.clone(),
                    credential,
                },
            )?;
            Ok(())
        })?;
        self.inbox
            .record_gated_action(id, "solution.handover.deferred", credential, None)?;
        Ok(())
    }

    /// Reject one project's handover while it awaits review (FR-12–14).
    /// Drafted or deferred only; anything else is 409. Needs a non-empty
    /// comment. One durable line records the rejection and, for
    /// `wrong_project` only, the design-revision request that moves the
    /// solution to Revising. Runs under the item lock, like approve, so a
    /// racing approve sees the rejection (and refuses) or wins first (and
    /// the reject is then 409). Other projects' handovers are untouched, and
    /// with no dispatch queue (approval converts synchronously), a rejected
    /// handover simply can never be approved or converted.
    pub fn reject_handover(
        &self,
        id: &str,
        slug: &str,
        reason: common::domain::solution::HandoverRejectReason,
        comment: &str,
        credential: CredentialClass,
    ) -> Result<serde_json::Value, SolutionError> {
        use common::domain::solution::{HandoverStatus, design_revision_for};
        let comment = comment.trim();
        if comment.is_empty() {
            return Err(SolutionError::Invalid("a rejection needs a comment".into()));
        }
        if comment.len() > MAX_TURN_BYTES {
            return Err(SolutionError::TooLarge);
        }
        self.require_solution(id)?;
        let project = self.project_for_slug(slug)?;
        let store = self.inbox.store();
        store.with_item_lock(id, || -> Result<(), SolutionError> {
            let state = self.state_now(id)?;
            let h = state
                .handovers
                .iter()
                .find(|h| h.project == project.path)
                .ok_or_else(|| SolutionError::NotFound(format!("no handover drafted for {slug}")))?;
            if !h.status.awaiting_review() {
                let status = match h.status {
                    HandoverStatus::Approved => "approved",
                    HandoverStatus::Converted => "converted",
                    HandoverStatus::Rejected => "already rejected",
                    _ => "not awaiting review",
                };
                return Err(SolutionError::HandoverState(format!(
                    "the handover for {slug} is {status}; only a handover awaiting review can be rejected"
                )));
            }
            let revision = design_revision_for(reason, &project.path);
            if revision.is_some() && !state.phase.can_move_to(SolutionPhase::Revising) {
                return Err(SolutionError::WrongPhase {
                    phase: state.phase,
                    what: "the design cannot go back to revising from here",
                });
            }
            store.append_event_checked::<SolutionError>(
                id,
                EventAuthor {
                    caller: Some(credential.as_str().to_string()),
                    ..EventAuthor::operator()
                },
                None,
                |_| {
                    Ok(InboxEventKind::HandoverRejected {
                        project: project.path.clone(),
                        reason,
                        comment: comment.to_string(),
                        credential,
                        revision,
                    })
                },
            )?;
            Ok(())
        })?;
        self.inbox
            .record_gated_action(id, "solution.handover.rejected", credential, None)?;
        Ok(serde_json::to_value(self.state_now(id)?)
            .map(|s| serde_json::json!({ "ok": true, "solution": s }))
            .unwrap_or_else(|_| serde_json::json!({ "ok": true })))
    }
}

#[cfg(test)]
mod tests {
    use super::{affected_projects, handover_branch};

    // A drafted handover's branch carries a short random code so several
    // worktrees of one project can exist at once; it is a valid git ref.
    #[test]
    fn a_handover_branch_has_a_unique_short_code() {
        let a = handover_branch("gts-sangoma-agent");
        let code = a
            .strip_prefix("factory/gts-sangoma-agent-")
            .unwrap_or_else(|| panic!("unexpected branch {a}"));
        assert_eq!(code.len(), 6, "{a}");
        assert!(
            code.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "{a}"
        );
        assert!(common::domain::policies::is_valid_branch_name(&a), "{a}");
        assert_ne!(a, handover_branch("gts-sangoma-agent"));
    }

    // TS-10 (parser unit): the affected-projects table is read by its first
    // column, header and rule rows skipped; a design without one is `None`.
    #[test]
    fn the_affected_projects_table_is_parsed() {
        let design = "# Design\n\n## Affected projects\n\n| Project | Responsibility |\n|---|---|\n| `acme-billing` | invoices |\n| **portal** | UI |\n\n## Risks\n| x | y |\n";
        assert_eq!(
            affected_projects(design),
            Some(vec!["acme-billing".to_string(), "portal".to_string()])
        );
        assert_eq!(affected_projects("# Design\nno table"), None);
        assert_eq!(
            affected_projects("## 3. Affected Projects\n\n| Project |\n|:--|\n"),
            Some(vec![])
        );
    }
}

#[cfg(test)]
mod proposal_pipeline_tests {
    //! Coordinator proposals go through the inbox write transaction (track
    //! `bpmn_diagram_notes_20261210`, phase 5): TS-33's invalid-diagram and
    //! type-change variants, TS-36's proposal part, and TS-18b's "never in
    //! a role brief". Proposals are recorded straight into the transcript,
    //! as a coordinator turn would leave them, so content that reply parsing
    //! would already stop (likely PHI) can still be offered to `apply`.

    use crate::operator_e2e_tests::{Daemon, TOKEN};
    use serde_json::{Value, json};

    const MINIMAL: &str = include_str!("../../../common/tests/fixtures/bpmn/minimal.bpmn");

    async fn solution_item(d: &Daemon) -> String {
        let mut c = d.spa("POST", "/api/inbox", TOKEN);
        c.body = Some(json!({"title": "Billing", "kind": "solution"}));
        let (code, v) = d.send(c).await;
        assert_eq!(code, 200, "{v}");
        v["id"].as_str().unwrap().to_string()
    }

    fn propose(d: &Daemon, id: &str, turn: &str, proposals: Value, base_hashes: Value) {
        d.store
            .append_transcript(
                id,
                &json!({
                    "turnId": turn, "kind": "coordinator", "agent": "stub", "text": "",
                    "noteProposals": proposals, "baseHashes": base_hashes,
                    "at": "2026-12-11T00:00:00Z",
                }),
            )
            .unwrap();
    }

    async fn apply(d: &Daemon, id: &str, turn: &str, index: usize, body: Value) -> (u16, Value) {
        let op = d.operator_token().await;
        let mut c = d.spa(
            "POST",
            &format!("/api/inbox/{id}/coordinator/proposals/{turn}/{index}/apply"),
            &op,
        );
        c.body = Some(body);
        d.send(c).await
    }

    fn applied(d: &Daemon, id: &str) -> usize {
        d.store
            .read_transcript(id)
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "applied")
            .count()
    }

    fn draft(d: &Daemon, id: &str) -> Vec<u8> {
        std::fs::read(d.base.join("inbox").join(format!("{id}.md"))).unwrap()
    }

    fn add_text(
        d: &Daemon,
        id: &str,
        title: &str,
        body: &str,
    ) -> common::domain::note_codec::InboxNote {
        let (_, lh) = d.state.inbox.notes(id).unwrap();
        d.state
            .inbox
            .add_note(id, &None, &lh, "general", title, body, None)
            .unwrap()
            .0
    }

    fn hash_of(d: &Daemon, id: &str, nid: &str) -> String {
        let (notes, _) = d.state.inbox.notes(id).unwrap();
        notes.iter().find(|n| n.id == nid).unwrap().hash()
    }

    // TS-33: an invalid diagram, and a text→diagram change whose body is not
    // BPMN, are refused with the pipeline's reason; nothing is written and
    // no applied marker is recorded. Valid proposals, including a change
    // back to text, are applied and versioned.
    #[tokio::test]
    async fn ts33_invalid_and_retyped_diagram_proposals_run_the_pipeline() {
        let d = Daemon::start().await;
        let id = solution_item(&d).await;
        let t = add_text(&d, &id, "Flow", "plain text");
        let bad = MINIMAL.replacen("</bpmn:process>", "<bpmn:frobnicate/></bpmn:process>", 1);
        propose(
            &d,
            &id,
            "t1",
            json!([
                {"note_id": null, "type": "diagram", "title": "New flow", "body": bad},
                {"note_id": t.id, "type": "diagram", "title": "Flow", "body": "plain text"},
            ]),
            json!({ t.id.clone(): t.hash() }),
        );
        let before = draft(&d, &id);
        let (code, v) = apply(&d, &id, "t1", 0, json!({})).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (422, Some("schema_invalid")),
            "{v}"
        );
        let (code, v) = apply(&d, &id, "t1", 1, json!({})).await;
        assert_eq!(
            (code, v["code"].as_str()),
            (422, Some("not_xml")),
            "text→diagram: {v}"
        );
        assert_eq!(draft(&d, &id), before, "draft unchanged");
        assert_eq!(applied(&d, &id), 0, "no applied marker");

        propose(
            &d,
            &id,
            "t2",
            json!([{"note_id": t.id, "type": "diagram", "title": "Flow", "body": MINIMAL}]),
            json!({ t.id.clone(): t.hash() }),
        );
        let (code, v) = apply(&d, &id, "t2", 0, json!({})).await;
        assert_eq!(code, 200, "{v}");
        let as_diagram = hash_of(&d, &id, &t.id);
        propose(
            &d,
            &id,
            "t3",
            json!([{"note_id": t.id, "type": "general", "title": "Flow", "body": "back to text"}]),
            json!({ t.id.clone(): as_diagram }),
        );
        let (code, v) = apply(&d, &id, "t3", 0, json!({})).await;
        assert_eq!(code, 200, "diagram→text is validated as text: {v}");
        assert_eq!(applied(&d, &id), 2);
        let versions = d
            .state
            .inbox
            .note_versions(&id, &t.id, None)
            .unwrap()
            .versions;
        assert_eq!(versions.len(), 2, "proposal writes are versioned");
        assert_eq!(versions[0].note_hash, t.hash());
    }

    // A confirmed UML proposal is stored as a `uml` note, byte for byte, and
    // a later proposal can replace it.
    #[tokio::test]
    async fn a_uml_proposal_becomes_a_uml_note() {
        let d = Daemon::start().await;
        let id = solution_item(&d).await;
        let body = "flowchart TB\n  %% sebenza:kind activity\n  %% sebenza:format 1\n  a1(\"«action» Greet\")";
        propose(
            &d,
            &id,
            "t1",
            json!([{"note_id": null, "type": "uml", "title": "Intake", "body": body}]),
            json!({}),
        );
        let (code, v) = apply(&d, &id, "t1", 0, json!({})).await;
        assert_eq!(code, 200, "{v}");
        let nid = v["noteId"].as_str().unwrap().to_string();
        let find = || {
            let (notes, _) = d.state.inbox.notes(&id).unwrap();
            notes.into_iter().find(|n| n.id == nid).unwrap()
        };
        let stored = find();
        assert_eq!((stored.note_type.as_str(), stored.body.trim_end()), ("uml", body));

        let changed = body.replace("Greet", "Welcome");
        propose(
            &d,
            &id,
            "t2",
            json!([{"note_id": nid, "type": "uml", "title": "Intake", "body": changed}]),
            json!({ nid.clone(): stored.hash() }),
        );
        let (code, v) = apply(&d, &id, "t2", 0, json!({})).await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(find().body.trim_end(), changed);
    }

    // TS-36 (proposal part): a proposal whose title or body hits the scan is
    // refused with `sensitive_content`, category and location, never the
    // text; the operator token and a confirm flag do not change that.
    #[tokio::test]
    async fn ts36_a_sensitive_proposal_is_refused_even_for_the_operator() {
        let d = Daemon::start().await;
        let id = solution_item(&d).await;
        let t = add_text(&d, &id, "Brief", "clean");
        let ssn = format!("{}-{}-{}", "000", "00", "0000");
        let token = format!("ghp_{}", "TEST".repeat(10));
        let flow = MINIMAL.replacen("Review request", &format!("Use {token}"), 1);
        propose(
            &d,
            &id,
            "t1",
            json!([
                {"note_id": null, "type": "general", "title": "New", "body": format!("first\npatient {ssn}")},
                {"note_id": t.id, "type": "general", "title": format!("About {ssn}"), "body": "clean"},
                {"note_id": null, "type": "diagram", "title": "Flow", "body": flow},
            ]),
            json!({ t.id.clone(): t.hash() }),
        );
        let before = draft(&d, &id);
        for (index, category, location, probe) in [
            (0, "likely_phi", "body line 2", &ssn),
            (1, "likely_phi", "title line 1", &ssn),
            (2, "secret", "body", &token),
        ] {
            for body in [json!({}), json!({"confirm_sensitive": true})] {
                let (code, v) = apply(&d, &id, "t1", index, body.clone()).await;
                assert_eq!(
                    (code, v["code"].as_str()),
                    (422, Some("sensitive_content")),
                    "{index} {body}: {v}"
                );
                assert_eq!(v["category"], category, "{v}");
                assert!(
                    v["location"].as_str().unwrap_or("").starts_with(location),
                    "{v}"
                );
                assert!(!v.to_string().contains(probe.as_str()), "{v}");
            }
        }
        assert_eq!(draft(&d, &id), before, "nothing stored");
        assert_eq!(applied(&d, &id), 0);
    }

    // TS-18b (brief): a role brief carries each current note's latest body
    // only: never a superseded body and never a deleted note.
    #[tokio::test]
    async fn ts18b_history_never_reaches_a_role_brief() {
        let d = Daemon::start().await;
        let id = solution_item(&d).await;
        let keep = add_text(&d, &id, "Keep", "OLD-TEXT-7f3");
        let gone = add_text(&d, &id, "Gone", "DELETED-TEXT-9c1");
        d.state
            .inbox
            .update_note(
                &id,
                &None,
                &keep.id,
                &keep.hash(),
                common::adapters::inbox_store::NotePatch {
                    body: Some("NEW-TEXT-2b8".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let (_, lh) = d.state.inbox.notes(&id).unwrap();
        d.state
            .inbox
            .delete_note(&id, &None, &gone.id, &lh)
            .unwrap();
        assert_eq!(d.state.inbox.deleted_notes(&id).unwrap().len(), 1);
        let brief = d.state.solution.notes_block(&id).unwrap();
        assert!(brief.contains("NEW-TEXT-2b8"), "{brief}");
        assert!(!brief.contains("OLD-TEXT-7f3"), "no superseded body");
        assert!(!brief.contains("DELETED-TEXT-9c1"), "no deleted note");
    }
}
