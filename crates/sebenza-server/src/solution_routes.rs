//! Solution-level routes (application-architecture.md, Interfaces). Reads
//! need the inbox token; every action that runs an agent, edits a document or
//! decides a problem is operator-only ([`require_operator`]).

use crate::inbox_routes::check;
use crate::operator_routes::require_operator;
use crate::server::AgentsStreamSession;
use crate::server::{ApiError, AppState};
use crate::services::agent_stream::StreamEvent;
use crate::services::solution::SolutionError;
use crate::services::solution_jobs::{JobStatus, SolutionJob};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;

impl From<SolutionError> for ApiError {
    fn from(e: SolutionError) -> Self {
        use crate::services::role_runner::RoleJobError;
        match e {
            SolutionError::NotSolution(_) => ApiError::coded(409, "not_solution", e.to_string()),
            SolutionError::NotAccepted(_) => ApiError::coded(409, "not_accepted", e.to_string()),
            SolutionError::WrongPhase { .. } => ApiError::coded(409, "wrong_phase", e.to_string()),
            SolutionError::Busy => ApiError::coded(409, "busy", e.to_string()),
            SolutionError::RoundLimit { .. } => ApiError::coded(409, "round_limit", e.to_string()),
            SolutionError::NotIndependent(_) => {
                ApiError::coded(422, "not_independent", e.to_string())
            }
            SolutionError::ScanWarning(_) => ApiError::coded(422, "scan_warning", e.to_string()),
            SolutionError::TooLarge => ApiError::coded(413, "too_large", e.to_string()),
            SolutionError::NotFound(_) => ApiError::new(404, e.to_string()),
            SolutionError::ApprovalRequired(_) => {
                ApiError::coded(409, "approval_required", e.to_string())
            }
            SolutionError::AlreadyConverted(_) => {
                ApiError::coded(409, "already_converted", e.to_string())
            }
            SolutionError::HandoverState(_) => {
                ApiError::coded(409, "handover_state", e.to_string())
            }
            SolutionError::Invalid(_) => ApiError::new(400, e.to_string()),
            SolutionError::ConversionFailed(_) => {
                ApiError::coded(502, "conversion_failed", e.to_string())
            }
            SolutionError::Agent(RoleJobError::Refused(_)) => {
                ApiError::coded(422, "agent_refused", e.to_string())
            }
            SolutionError::Agent(_) => ApiError::coded(502, "agent_failed", e.to_string()),
            SolutionError::Inbox(i) => i.into(),
        }
    }
}

/// `GET /api/inbox/{id}/solution`
pub async fn get_solution(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "GET")?;
    Ok(Json(state.solution.view(&id)?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnBody {
    pub message: String,
    /// Send even though the scan flagged the message (warn-and-confirm).
    #[serde(default)]
    pub confirm_warnings: bool,
}

/// `POST /api/inbox/{id}/coordinator/turn` — operator only; 202 with the
/// turn id. The reply lands in the transcript.
pub async fn coordinator_turn(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<TurnBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let class = require_operator(&state, &headers, "coordinator.turn", Some(&id))?;
    let turn_id =
        state
            .solution
            .coordinator_turn(&id, &body.message, body.confirm_warnings, class)?;
    Ok((
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "turnId": turn_id })),
    ))
}

/// `GET /api/inbox/{id}/coordinator/transcript`
pub async fn coordinator_transcript(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "GET")?;
    let svc = &state.solution;
    let entries =
        svc.inbox().store().read_transcript(&id).map_err(|e| {
            ApiError::from(crate::services::inbox_service::InboxServiceError::from(e))
        })?;
    Ok(Json(
        serde_json::json!({ "entries": entries, "job": svc.job(&id) }),
    ))
}

/// `POST /api/inbox/{id}/coordinator/proposals/{turn}/{index}/apply`
pub async fn apply_proposal(
    State(state): State<AppState>,
    Path((id, turn, index)): Path<(String, String, usize)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "coordinator.proposal.applied", Some(&id))?;
    Ok(Json(
        state.solution.apply_proposal(&id, &turn, index, class)?,
    ))
}

/// `POST /api/inbox/{id}/solution/start-design` — operator only (UC-03).
pub async fn start_design(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let class = require_operator(&state, &headers, "solution.design.started", Some(&id))?;
    state.solution.start_design(&id, class)?;
    Ok((StatusCode::ACCEPTED, Json(state.solution.view(&id)?)))
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReviewBody {
    #[serde(default)]
    pub new_cycle: bool,
    // Any other field (a client-chosen `round`, say) is ignored: rounds come
    // from the log, never the client (TS-44).
}

/// `POST /api/inbox/{id}/solution/review` — operator only (UC-04).
pub async fn review(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Option<Json<ReviewBody>>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let class = require_operator(&state, &headers, "solution.review", Some(&id))?;
    let body = body.map(|Json(b)| b).unwrap_or_default();
    state.solution.review(&id, body.new_cycle, class)?;
    Ok((StatusCode::ACCEPTED, Json(state.solution.view(&id)?)))
}

/// `GET /api/inbox/{id}/solution/docs/{*name}`
pub async fn get_doc(
    State(state): State<AppState>,
    Path((id, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "GET")?;
    let doc = state
        .solution
        .inbox()
        .store()
        .read_solution_doc(&id, &name)
        .map_err(|e| ApiError::from(crate::services::inbox_service::InboxServiceError::from(e)))?
        .ok_or_else(|| ApiError::new(404, format!("no document {name}")))?;
    Ok(Json(
        serde_json::json!({ "name": name, "content": doc.0, "hash": doc.1 }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocBody {
    pub content: String,
    /// The SHA-256 last read; empty creates a new document.
    #[serde(default)]
    pub expected_hash: String,
}

/// `PUT /api/inbox/{id}/solution/docs/{*name}` — operator only; a stale hash
/// is 409 `doc_conflict` and nothing is written.
pub async fn put_doc(
    State(state): State<AppState>,
    Path((id, name)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<DocBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.doc.edited", Some(&id))?;
    let hash = state
        .solution
        .edit_doc(&id, &name, &body.content, &body.expected_hash, class)?;
    Ok(Json(serde_json::json!({ "name": name, "hash": hash })))
}

#[derive(Debug, Deserialize, Default)]
pub struct ResolveBody {
    #[serde(default)]
    pub note: String,
    /// Close the problem whatever state its request is in.
    #[serde(default)]
    pub force: bool,
}

/// `POST /api/inbox/{id}/solution/problems/{pid}/resolve {note?, force?}` —
/// operator only.
pub async fn resolve_problem(
    State(state): State<AppState>,
    Path((id, pid)): Path<(String, String)>,
    headers: HeaderMap,
    body: Option<Json<ResolveBody>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.problem.resolved", Some(&id))?;
    let (note, force) = body.map(|Json(b)| (b.note, b.force)).unwrap_or_default();
    Ok(Json(serde_json::json!({
        "request": state.solution.resolve_problem(&id, &pid, &note, force, class)?
    })))
}

/// `POST /api/inbox/{id}/solution/approve-design` — operator only.
pub async fn approve_design(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.design.approved", Some(&id))?;
    let svc = state.solution.clone();
    Ok(Json(
        tokio::task::spawn_blocking(move || svc.approve_design(&id, class))
            .await
            .map_err(|_| ApiError::new(500, "task panicked".into()))??,
    ))
}

/// `POST /api/inbox/{id}/handover/draft` — operator only.
pub async fn draft_handovers(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let class = require_operator(&state, &headers, "solution.handover.drafted", Some(&id))?;
    state.solution.draft_handovers(&id, class)?;
    Ok((StatusCode::ACCEPTED, Json(state.solution.view(&id)?)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoverEditBody {
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub expected_hash: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
}

/// `PUT /api/inbox/{id}/handover/{project}` — operator only.
pub async fn edit_handover(
    State(state): State<AppState>,
    Path((id, project)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<HandoverEditBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.handover.edited", Some(&id))?;
    Ok(Json(state.solution.edit_handover(
        &id,
        &project,
        body.content.as_deref(),
        &body.expected_hash,
        body.branch.as_deref(),
        body.base.as_deref(),
        class,
    )?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApproveBody {
    /// The instruction hash the operator was shown.
    pub instruction_hash: String,
    /// The worktree's work agent; defaults to the item's designer.
    #[serde(default)]
    pub work: Option<common::domain::solution::AgentProfile>,
    /// The worktree's reviewer/test agent; defaults to the project reviewer.
    #[serde(default)]
    pub reviewer: Option<common::domain::solution::AgentProfile>,
}

/// `POST /api/inbox/{id}/handover/{project}/approve` — operator only;
/// creates that project's one worktree.
pub async fn approve_handover(
    State(state): State<AppState>,
    Path((id, project)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<ApproveBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.handover.approved", Some(&id))?;
    let svc = state.solution.clone();
    Ok(Json(
        tokio::task::spawn_blocking(move || {
            let agents = crate::services::solution::HandoverAgents {
                work: body.work,
                reviewer: body.reviewer,
            };
            svc.approve_handover(&id, &project, &body.instruction_hash, agents, class)
        })
        .await
        .map_err(|_| ApiError::new(500, "task panicked".into()))??,
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RejectHandoverBody {
    pub reason: common::domain::solution::HandoverRejectReason,
    #[serde(default)]
    pub comment: String,
}

/// `POST /api/inbox/{id}/handover/{project}/reject` — operator only. The
/// actor is the presented credential; `reason` is `wrong_project | other`
/// and `comment` is required.
pub async fn reject_handover(
    State(state): State<AppState>,
    Path((id, project)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<RejectHandoverBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.handover.rejected", Some(&id))?;
    let svc = state.solution.clone();
    Ok(Json(
        tokio::task::spawn_blocking(move || {
            svc.reject_handover(&id, &project, body.reason, &body.comment, class)
        })
        .await
        .map_err(|_| ApiError::new(500, "task panicked".into()))??,
    ))
}

impl From<crate::services::chat::service::ChatError> for ApiError {
    fn from(e: crate::services::chat::service::ChatError) -> Self {
        use crate::services::chat::service::ChatError as C;
        match e {
            C::Unavailable(reason) => ApiError::coded(
                503,
                "chat_unavailable",
                format!("chat unavailable: {reason}"),
            ),
            C::HandoverTooLarge => ApiError::coded(
                413,
                "handover_too_large",
                "the handover is too large for chat; it is never truncated".into(),
            ),
            C::Full => ApiError::coded(413, "chat_full", "chat full".into()),
            C::Invalid(m) => ApiError::new(400, m),
            C::Solution(s) => s.into(),
            C::Failed(m) => ApiError::coded(502, "chat_failed", m),
            C::Store(s) => crate::services::inbox_service::InboxServiceError::from(s).into(),
        }
    }
}

/// `GET /api/inbox/{id}/handover/{project}/chat` — operator only; the
/// handover's shared thread. 503 while chat is off. Read-only.
pub async fn get_chat(
    State(state): State<AppState>,
    Path((id, project)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    require_operator(&state, &headers, "solution.chat.read", Some(&id))?;
    let thread = crate::services::chat::service::thread(
        &state.chat_gate,
        &state.inbox,
        &state.solution,
        &id,
        &project,
    )?;
    Ok(Json(serde_json::json!({ "chat": thread })))
}

#[derive(Debug, Deserialize)]
pub struct ChatMessageBody {
    pub text: String,
}

/// `POST /api/inbox/{id}/handover/{project}/chat/messages {text}` — operator
/// only; one question and its answer. Changes nothing outside the chat.
pub async fn post_chat_message(
    State(state): State<AppState>,
    Path((id, project)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<ChatMessageBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.chat.message", Some(&id))?;
    state.solution.require_open_solution(&id)?;
    let thread = crate::services::chat::service::post_message(
        &state.chat_gate,
        &state.agent_stream,
        &state.inbox,
        &state.solution,
        &id,
        &project,
        &body.text,
        class,
    )
    .await?;
    Ok(Json(serde_json::json!({ "chat": thread })))
}

/// `POST /api/inbox/{id}/handover/{project}/defer` — operator only.
pub async fn defer_handover(
    State(state): State<AppState>,
    Path((id, project)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.handover.deferred", Some(&id))?;
    state.solution.defer_handover(&id, &project, class)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

impl From<crate::services::project_review::ReviewError> for ApiError {
    fn from(e: crate::services::project_review::ReviewError) -> Self {
        use crate::services::project_review::ReviewError as R;
        match e {
            R::BadLevel | R::BadTrack => ApiError::new(400, e.to_string()),
            R::RoundLimit => ApiError::coded(409, "round_limit", e.to_string()),
            R::NotIndependent(_) => ApiError::coded(422, "not_independent", e.to_string()),
            R::Busy => ApiError::coded(409, "busy", e.to_string()),
            R::Inbox(i) => i.into(),
            R::Internal(_) => ApiError::new(500, e.to_string()),
        }
    }
}

/// Accept only the shared control token (agentctl routes).
pub(crate) fn control_only(headers: &HeaderMap) -> Result<(), ApiError> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let expected =
        crate::adapters::control_token::load_control_token().map_err(|e| ApiError::new(500, e))?;
    if token != Some(expected.as_str()) {
        return Err(ApiError::new(401, "Unauthorized".to_string()));
    }
    Ok(())
}

/// `POST /api/runtime/review` — `sebenza-agentctl review`: the control token
/// plus a worktree that is a recorded conversion of the item.
pub async fn start_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<crate::services::project_review::ReviewRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    control_only(&headers)?;
    let job = state.reviews.start(req)?;
    Ok((
        StatusCode::ACCEPTED,
        Json(serde_json::to_value(job).unwrap_or_default()),
    ))
}

/// `GET /api/runtime/review/{job}` — poll a review job.
pub async fn poll_review(
    State(state): State<AppState>,
    Path(job): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    control_only(&headers)?;
    let job = state
        .reviews
        .job(&job)
        .ok_or_else(|| ApiError::new(404, format!("no review job {job}")))?;
    Ok(Json(serde_json::to_value(job).unwrap_or_default()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerdictBody {
    pub worktree_path: String,
    pub branch: String,
    /// The reviewer's JSON verdict object, as text.
    pub verdict: String,
}

/// `POST /api/runtime/review/{job}/verdict` — `sebenza-agentctl
/// review-verdict`: a worktree's reviewer pane answers a pane-mode review.
pub async fn submit_review_verdict(
    State(state): State<AppState>,
    Path(job): Path<String>,
    headers: HeaderMap,
    Json(body): Json<VerdictBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    use crate::services::project_review::VerdictError as V;
    control_only(&headers)?;
    let reviews = state.reviews.clone();
    let done = tokio::task::spawn_blocking(move || {
        reviews.submit_verdict(&job, &body.worktree_path, &body.branch, &body.verdict)
    })
    .await
    .map_err(|_| ApiError::new(500, "task panicked".into()))?
    .map_err(|e| match e {
        V::NotWaiting(_) => ApiError::coded(409, "not_waiting", e.to_string()),
        V::WrongWorktree(_) => ApiError::coded(403, "wrong_worktree", e.to_string()),
        V::Invalid(_) => ApiError::coded(400, "invalid_verdict", e.to_string()),
    })?;
    Ok(Json(serde_json::to_value(done).unwrap_or_default()))
}

/// `GET /api/factory/agents` — agents for the pickers: installed, and how
/// far their read-only enforcement is proven.
pub async fn factory_agents(headers: HeaderMap) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "GET")?;
    use crate::services::role_runner::conformance::TABLE;
    let path = std::env::var_os("PATH");
    let agents: Vec<serde_json::Value> = TABLE
        .iter()
        .map(|(agent, enforcement, _)| {
            let installed = path
                .as_ref()
                .is_some_and(|p| std::env::split_paths(p).any(|d| d.join(agent).is_file()));
            serde_json::json!({
                "agent": agent,
                "installed": installed,
                "enforcement": enforcement,
                "canReview": *enforcement == crate::services::role_runner::Enforcement::Verified,
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "agents": agents })))
}

/// `GET /api/inbox/{id}/solution/jobs`: the item's job records, newest first.
pub async fn list_jobs(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "GET")?;
    state.solution.inbox().get(&id)?;
    Ok(Json(
        serde_json::json!({ "jobs": state.solution.jobs().list(&id) }),
    ))
}

/// `GET /api/inbox/{id}/solution/jobs/{job}/runs/{run}`: one finished run's
/// activity (reasoning, text, tool calls), as persisted when it ended.
pub async fn run_log(
    State(state): State<AppState>,
    Path((id, job, run)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "GET")?;
    state.solution.inbox().get(&id)?;
    let messages = state
        .solution
        .jobs()
        .run_log(&id, &job, &run)
        .ok_or_else(|| ApiError::new(404, format!("no run {run} in job {job}")))?;
    Ok(Json(serde_json::json!({ "messages": messages })))
}

/// `GET /api/inbox/{id}/solution/stream`: a WebSocket that follows the item's
/// jobs. It sends `solution.job` with the latest record on connect and on
/// every change, and `run.event` frames (the worktree chat's frame shapes,
/// tagged with `runId`) for the agent run in progress: reasoning, text and
/// tool calls as they happen.
pub async fn ws_solution_stream(
    ws: axum::extract::ws::WebSocketUpgrade,
    Path(id): Path<String>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if let Err(e) = crate::inbox_routes::check_read(&headers) {
        return e.into_response();
    }
    let solution = state.solution.clone();
    let streams = state.solution.streams().clone();
    ws.on_upgrade(move |socket| solution_socket(socket, solution, streams, id))
}

/// The run a viewer should be watching: the job's latest, while it runs.
fn live_run(job: Option<&SolutionJob>) -> Option<String> {
    let job = job.filter(|j| j.running())?;
    job.last_run()
        .filter(|r| r.status == JobStatus::Running)
        .map(|r| r.run_id.clone())
}

struct Watch {
    run_id: String,
    receiver: tokio::sync::broadcast::Receiver<StreamEvent>,
    session: AgentsStreamSession,
}

fn run_frame(run_id: &str, session: &mut AgentsStreamSession, event: StreamEvent) -> String {
    serde_json::json!({
        "type": "run.event",
        "runId": run_id,
        "event": session.frame_for(event),
    })
    .to_string()
}

async fn solution_socket(
    mut socket: axum::extract::ws::WebSocket,
    solution: std::sync::Arc<crate::services::solution::SolutionService>,
    streams: std::sync::Arc<crate::services::agent_stream::AgentStreamManager>,
    id: String,
) {
    use axum::extract::ws::Message;
    use tokio::sync::broadcast::error::RecvError;

    let job_frame = |job: &Option<SolutionJob>| {
        serde_json::json!({ "type": "solution.job", "job": job }).to_string()
    };
    // Subscribe before the snapshot, so a change between the two is not lost.
    let mut jobs = solution.jobs().subscribe();
    let mut latest = solution.jobs().latest(&id);
    if socket
        .send(Message::Text(job_frame(&latest).into()))
        .await
        .is_err()
    {
        return;
    }
    let mut watch: Option<Watch> = None;
    // A run is recorded just before its process starts, so the first
    // subscribe can be early; retry until the run exists.
    let mut retry = tokio::time::interval(std::time::Duration::from_millis(250));
    loop {
        // Follow the job's live run: replay what it has so far, then stream.
        let wanted = live_run(latest.as_ref());
        if wanted.as_deref() != watch.as_ref().map(|w| w.run_id.as_str()) {
            watch = None;
            if let Some(run_id) = wanted
                && let Some(sub) = streams.subscribe(&run_id)
            {
                let mut session = AgentsStreamSession::new(run_id.clone(), 0);
                for event in sub.replay {
                    let text = run_frame(&run_id, &mut session, event);
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
                watch = Some(Watch {
                    run_id,
                    receiver: sub.receiver,
                    session,
                });
            }
        }
        let waiting = watch.is_none() && live_run(latest.as_ref()).is_some();
        tokio::select! {
            update = jobs.recv() => match update {
                Ok(job) if job.item_id == id => {
                    latest = Some(job);
                    if socket.send(Message::Text(job_frame(&latest).into())).await.is_err() {
                        return;
                    }
                }
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => {
                    latest = solution.jobs().latest(&id);
                    if socket.send(Message::Text(job_frame(&latest).into())).await.is_err() {
                        return;
                    }
                }
                Err(RecvError::Closed) => return,
            },
            event = async {
                match watch.as_mut() {
                    Some(w) => w.receiver.recv().await,
                    None => std::future::pending().await,
                }
            } => match event {
                Ok(event) => {
                    let w = watch.as_mut().expect("watching");
                    let text = run_frame(&w.run_id, &mut w.session, event);
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
                // Lagged: the viewer missed events; the run log has them all.
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => watch = None,
            },
            _ = retry.tick(), if waiting => {}
            incoming = socket.recv() => {
                if !matches!(incoming, Some(Ok(_))) {
                    return;
                }
            }
        }
    }
}

// --- Solution workspaces: lists, workspace, close and reopen (UC-01..06) ----

fn workspaces(state: &AppState) -> crate::services::solution_workspace::SolutionWorkspaces {
    crate::services::solution_workspace::SolutionWorkspaces::new(
        state.solution.clone(),
        state.manager.clone(),
    )
}

#[derive(Debug, Deserialize)]
pub struct SolutionListQuery {
    #[serde(default)]
    pub state: Option<String>,
}

/// `GET /api/inbox/solutions?state=active|closed` — the rail and the archive.
pub async fn list_solutions(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<SolutionListQuery>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    use crate::services::solution::closure::SolutionListState;
    check(&headers, "GET")?;
    let which = match q.state.as_deref() {
        None | Some("active") => SolutionListState::Active,
        Some("closed") => SolutionListState::Closed,
        Some(other) => return Err(ApiError::new(400, format!("unknown state {other:?}"))),
    };
    let svc = state.solution.clone();
    let list = tokio::task::spawn_blocking(move || svc.solutions(which))
        .await
        .map_err(|_| ApiError::new(500, "task panicked".into()))?;
    Ok(Json(serde_json::json!({ "solutions": list })))
}

/// `GET /api/inbox/{id}/solution/workspace`
pub async fn get_workspace(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    check(&headers, "GET")?;
    let ws = workspaces(&state);
    Ok(Json(
        tokio::task::spawn_blocking(move || ws.workspace(&id))
            .await
            .map_err(|_| ApiError::new(500, "task panicked".into()))??,
    ))
}

/// `GET /api/inbox/{id}/solution/closure-check` — operator only.
pub async fn closure_check(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    require_operator(&state, &headers, "solution.closure_check", Some(&id))?;
    let ws = workspaces(&state);
    let warnings = tokio::task::spawn_blocking(move || ws.closure_check(&id))
        .await
        .map_err(|_| ApiError::new(500, "task panicked".into()))??;
    Ok(Json(serde_json::json!({ "warnings": warnings })))
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CloseBody {
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub confirm_warnings: bool,
}

/// `POST /api/inbox/{id}/solution/close` — operator only.
pub async fn close_solution(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Option<Json<CloseBody>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.closed", Some(&id))?;
    let body = body.map(|b| b.0).unwrap_or_default();
    let svc = state.solution.clone();
    Ok(Json(
        tokio::task::spawn_blocking(move || {
            svc.close(&id, body.note, body.confirm_warnings, class)
        })
        .await
        .map_err(|_| ApiError::new(500, "task panicked".into()))??,
    ))
}

/// `POST /api/inbox/{id}/solution/reopen` — operator only.
pub async fn reopen_solution(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let class = require_operator(&state, &headers, "solution.reopened", Some(&id))?;
    let svc = state.solution.clone();
    Ok(Json(
        tokio::task::spawn_blocking(move || svc.reopen(&id, class))
            .await
            .map_err(|_| ApiError::new(500, "task panicked".into()))??,
    ))
}
