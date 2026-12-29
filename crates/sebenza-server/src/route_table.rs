//! Every route the daemon serves, in one table that both builds the router
//! and can be enumerated by tests (A-R4). Each inbox-item mutation says how a
//! closed solution treats it, so a new route cannot skip the freeze unseen.

use super::*;
use axum::extract::Request;
use axum::http::Method;
use axum::middleware::Next;
use axum::routing::{MethodFilter, MethodRouter, on};
use std::collections::BTreeMap;

/// How a closed solution treats a route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freeze {
    /// Not a change to one inbox item.
    Open,
    /// Changes the item: refused with 409 `solution_closed` while closed.
    Frozen,
    /// Changes the item but stays allowed while closed, for this reason.
    Exempt(&'static str),
}

#[derive(Clone, Debug)]
pub struct RouteSpec {
    pub method: Method,
    pub path: &'static str,
    pub freeze: Freeze,
}

pub struct Route {
    pub spec: RouteSpec,
    handler: MethodRouter<AppState>,
}

const GET: Method = Method::GET;
const POST: Method = Method::POST;
const PUT: Method = Method::PUT;
const PATCH: Method = Method::PATCH;
const DELETE: Method = Method::DELETE;

fn r<H, T>(method: Method, path: &'static str, freeze: Freeze, handler: H) -> Route
where
    H: Handler<T, AppState>,
    T: 'static,
{
    let filter = MethodFilter::try_from(method.clone()).expect("a routable method");
    Route {
        spec: RouteSpec {
            method,
            path,
            freeze,
        },
        handler: on(filter, handler),
    }
}

use Freeze::{Exempt, Frozen, Open};

pub fn routes() -> Vec<Route> {
    vec![
        r(GET, "/api/projects", Open, list_projects),
        r(POST, "/api/projects", Open, add_project),
        r(GET, "/api/projects/init", Open, list_project_inits),
        r(POST, "/api/projects/migrate", Open, migrate_projects),
        r(DELETE, "/api/projects/{prefix}", Open, remove_project),
        r(GET, "/api/instances", Open, fetch_instances),
        r(GET, "/api/active-worktrees", Open, get_active_worktrees),
        r(GET, "/api/registry", Open, fetch_registry),
        r(GET, "/api/registry/file", Open, fetch_registry_file),
        r(POST, "/api/runtime/events", Open, runtime_event),
        r(
            POST,
            "/api/runtime/review",
            Open,
            crate::solution_routes::start_review,
        ),
        r(
            GET,
            "/api/runtime/review/{job}",
            Open,
            crate::solution_routes::poll_review,
        ),
        r(
            POST,
            "/api/runtime/review/{job}/verdict",
            Open,
            crate::solution_routes::submit_review_verdict,
        ),
        r(
            POST,
            "/api/tracks/{id}/complete",
            Open,
            crate::track_routes::complete_track,
        ),
        r(
            POST,
            "/api/tracks/{id}/plan/approve",
            Open,
            crate::track_routes::approve_track_plan,
        ),
        r(
            POST,
            "/api/tracks/{id}/signoff",
            Open,
            crate::track_routes::sign_off_track,
        ),
        r(
            POST,
            "/api/review/tracks/{id}/existing-checks",
            Open,
            crate::track_routes::record_existing_checks,
        ),
        r(
            POST,
            "/api/review-runs/claim",
            Open,
            crate::review_run_routes::claim_run,
        ),
        r(
            POST,
            "/api/review-runs/{id}/submit",
            Open,
            crate::review_run_routes::submit_run,
        ),
        r(
            POST,
            "/api/findings/{id}/decision",
            Open,
            crate::review_run_routes::decide_finding,
        ),
        r(
            GET,
            "/api/inbox/session",
            Open,
            crate::inbox_routes::inbox_session,
        ),
        r(
            POST,
            "/api/operator/session",
            Open,
            crate::operator_routes::operator_session,
        ),
        r(
            POST,
            "/api/operator/login",
            Open,
            crate::operator_routes::start_login,
        ),
        r(
            GET,
            "/api/operator/login/{id}",
            Open,
            crate::operator_routes::poll_login,
        ),
        r(
            GET,
            "/api/operator/logins",
            Open,
            crate::operator_routes::list_logins,
        ),
        r(
            POST,
            "/api/operator/logins/{id}/{decision}",
            Open,
            crate::operator_routes::decide_login,
        ),
        r(
            GET,
            "/api/factory/config",
            Open,
            crate::operator_routes::get_factory_config,
        ),
        r(
            PUT,
            "/api/factory/config",
            Open,
            crate::operator_routes::put_factory_config,
        ),
        r(
            GET,
            "/api/factory/agents",
            Open,
            crate::solution_routes::factory_agents,
        ),
        r(
            GET,
            "/api/inbox/{id}/solution",
            Open,
            crate::solution_routes::get_solution,
        ),
        r(
            GET,
            "/api/inbox/solutions",
            Open,
            crate::solution_routes::list_solutions,
        ),
        r(
            GET,
            "/api/inbox/{id}/solution/workspace",
            Open,
            crate::solution_routes::get_workspace,
        ),
        r(
            GET,
            "/api/inbox/{id}/solution/closure-check",
            Open,
            crate::solution_routes::closure_check,
        ),
        r(
            POST,
            "/api/inbox/{id}/solution/close",
            Exempt("closing again is a no-op that keeps the first note"),
            crate::solution_routes::close_solution,
        ),
        r(
            POST,
            "/api/inbox/{id}/solution/reopen",
            Exempt("reopening is what lifts the freeze"),
            crate::solution_routes::reopen_solution,
        ),
        r(
            POST,
            "/api/inbox/{id}/coordinator/turn",
            Frozen,
            crate::solution_routes::coordinator_turn,
        ),
        r(
            GET,
            "/api/inbox/{id}/coordinator/transcript",
            Open,
            crate::solution_routes::coordinator_transcript,
        ),
        r(
            POST,
            "/api/inbox/{id}/coordinator/proposals/{turn}/{index}/apply",
            Frozen,
            crate::solution_routes::apply_proposal,
        ),
        r(
            POST,
            "/api/inbox/{id}/solution/start-design",
            Frozen,
            crate::solution_routes::start_design,
        ),
        r(
            POST,
            "/api/inbox/{id}/solution/review",
            Frozen,
            crate::solution_routes::review,
        ),
        r(
            GET,
            "/api/inbox/{id}/solution/stream",
            Open,
            crate::solution_routes::ws_solution_stream,
        ),
        r(
            GET,
            "/api/inbox/{id}/solution/jobs",
            Open,
            crate::solution_routes::list_jobs,
        ),
        r(
            GET,
            "/api/inbox/{id}/solution/jobs/{job}/runs/{run}",
            Open,
            crate::solution_routes::run_log,
        ),
        r(
            GET,
            "/api/inbox/{id}/solution/docs/{*name}",
            Open,
            crate::solution_routes::get_doc,
        ),
        r(
            PUT,
            "/api/inbox/{id}/solution/docs/{*name}",
            Frozen,
            crate::solution_routes::put_doc,
        ),
        r(
            POST,
            "/api/inbox/{id}/solution/approve-design",
            Frozen,
            crate::solution_routes::approve_design,
        ),
        r(
            POST,
            "/api/inbox/{id}/handover/draft",
            Frozen,
            crate::solution_routes::draft_handovers,
        ),
        r(
            PUT,
            "/api/inbox/{id}/handover/{project}",
            Frozen,
            crate::solution_routes::edit_handover,
        ),
        r(
            POST,
            "/api/inbox/{id}/handover/{project}/approve",
            Frozen,
            crate::solution_routes::approve_handover,
        ),
        r(
            POST,
            "/api/inbox/{id}/handover/{project}/defer",
            Frozen,
            crate::solution_routes::defer_handover,
        ),
        r(
            POST,
            "/api/inbox/{id}/handover/{project}/reject",
            Frozen,
            crate::solution_routes::reject_handover,
        ),
        r(
            GET,
            "/api/inbox/{id}/handover/{project}/chat",
            Open,
            crate::solution_routes::get_chat,
        ),
        r(
            POST,
            "/api/inbox/{id}/handover/{project}/chat/messages",
            Frozen,
            crate::solution_routes::post_chat_message,
        ),
        r(
            POST,
            "/api/inbox/{id}/solution/problems/{pid}/resolve",
            Frozen,
            crate::solution_routes::resolve_problem,
        ),
        r(
            GET,
            "/api/inbox/{id}/factory/agents",
            Open,
            crate::operator_routes::get_item_agents,
        ),
        r(
            PUT,
            "/api/inbox/{id}/factory/agents",
            Frozen,
            crate::operator_routes::put_item_agents,
        ),
        r(GET, "/api/inbox", Open, crate::inbox_routes::list_drafts),
        r(POST, "/api/inbox", Open, crate::inbox_routes::create_draft),
        r(
            GET,
            "/api/inbox/summary",
            Open,
            crate::inbox_routes::inbox_summary,
        ),
        r(GET, "/api/inbox/{id}", Open, crate::inbox_routes::get_draft),
        r(
            PATCH,
            "/api/inbox/{id}",
            Frozen,
            crate::inbox_routes::patch_draft,
        ),
        r(
            DELETE,
            "/api/inbox/{id}",
            Exempt("the operator may still delete a closed solution"),
            crate::inbox_routes::delete_draft,
        ),
        r(
            GET,
            "/api/inbox/{id}/graph",
            Open,
            crate::inbox_routes::get_graph,
        ),
        r(
            GET,
            "/api/inbox/{id}/notes",
            Open,
            crate::inbox_routes::list_notes,
        ),
        r(
            POST,
            "/api/inbox/{id}/notes",
            Frozen,
            crate::inbox_routes::add_note.layer(note_body_limit()),
        ),
        r(
            POST,
            "/api/inbox/{id}/notes/reorder",
            Frozen,
            crate::inbox_routes::reorder_notes,
        ),
        r(
            POST,
            "/api/inbox/{id}/notes/diagram/validate",
            Exempt("a dry run that writes nothing"),
            crate::inbox_routes::validate_diagram.layer(note_body_limit()),
        ),
        r(
            PUT,
            "/api/inbox/{id}/notes/{nid}",
            Frozen,
            crate::inbox_routes::update_note.layer(note_body_limit()),
        ),
        r(
            DELETE,
            "/api/inbox/{id}/notes/{nid}",
            Frozen,
            crate::inbox_routes::delete_note,
        ),
        r(
            GET,
            "/api/inbox/{id}/notes/{nid}/versions",
            Open,
            crate::inbox_routes::list_note_versions,
        ),
        r(
            GET,
            "/api/inbox/{id}/notes/{nid}/versions/{n}",
            Open,
            crate::inbox_routes::get_note_version,
        ),
        r(
            GET,
            "/api/inbox/{id}/deleted-notes",
            Open,
            crate::inbox_routes::list_deleted_notes,
        ),
        r(
            PUT,
            "/api/inbox/{id}/body",
            Frozen,
            crate::inbox_routes::save_draft_body,
        ),
        r(
            POST,
            "/api/inbox/{id}/convert",
            Frozen,
            crate::inbox_routes::convert_draft,
        ),
        r(
            GET,
            "/api/inbox/jobs/{id}",
            Open,
            crate::inbox_routes::get_conversion_job,
        ),
        r(
            GET,
            "/api/inbox/jobs/{id}/stream",
            Open,
            crate::inbox_routes::ws_conversion_job,
        ),
        r(
            GET,
            "/api/inbox/{id}/conversions",
            Open,
            crate::inbox_routes::get_draft_conversions,
        ),
        r(
            PATCH,
            "/api/inbox/{id}/priority",
            Frozen,
            crate::inbox_routes::patch_priority,
        ),
        r(
            GET,
            "/api/inbox/{id}/comments",
            Open,
            crate::inbox_routes::list_comments,
        ),
        r(
            POST,
            "/api/inbox/{id}/comments",
            Frozen,
            crate::inbox_routes::post_comment,
        ),
        r(
            GET,
            "/api/inbox/{id}/requests",
            Open,
            crate::inbox_routes::list_requests,
        ),
        r(
            POST,
            "/api/inbox/{id}/requests/{rid}/confirm",
            Frozen,
            crate::inbox_routes::confirm_request,
        ),
        r(
            POST,
            "/api/inbox/{id}/requests/{rid}/reject",
            Frozen,
            crate::inbox_routes::reject_request,
        ),
        r(
            POST,
            "/api/inbox/{id}/requests/{rid}/redeliver",
            Frozen,
            crate::inbox_routes::redeliver_request,
        ),
        r(
            POST,
            "/api/inbox/{id}/requests/{rid}/retry-triage",
            Frozen,
            crate::inbox_routes::retry_triage,
        ),
        r(
            POST,
            "/api/inbox/{id}/requests/{rid}/dismiss",
            Frozen,
            crate::inbox_routes::dismiss_request,
        ),
        r(
            POST,
            "/api/inbox/{id}/requests/{rid}/archive",
            Frozen,
            crate::inbox_routes::archive_request,
        ),
        r(
            POST,
            "/api/inbox/{id}/requests/{rid}/notice/retry",
            Frozen,
            crate::inbox_routes::retry_notice,
        ),
        r(
            GET,
            "/api/inbox/{id}/requests/{rid}/history",
            Open,
            crate::inbox_routes::request_history,
        ),
        r(
            GET,
            "/api/inbox/{id}/agent/jobs/{job_id}",
            Open,
            crate::inbox_routes::get_agent_job,
        ),
        r(
            GET,
            "/api/inbox/{id}/agent/stream",
            Open,
            crate::inbox_routes::ws_agent_jobs,
        ),
        r(
            POST,
            "/api/inbox/{id}/agent/draft-help",
            Frozen,
            crate::inbox_routes::draft_help,
        ),
        r(
            POST,
            "/api/inbox/{id}/convert/instructions",
            Frozen,
            crate::inbox_routes::convert_instructions,
        ),
        r(
            POST,
            "/api/inbox/{id}/comments/{event_id}/redeliver",
            Frozen,
            crate::inbox_routes::redeliver_comment,
        ),
        r(
            POST,
            "/api/inbox/{id}/comments/{event_id}/redact",
            Exempt("redaction must reach a closed record"),
            crate::inbox_routes::redact_comment,
        ),
        r(
            GET,
            "/api/diagram-library",
            Open,
            crate::library_routes::list_components,
        ),
        r(
            POST,
            "/api/diagram-library",
            Open,
            crate::library_routes::create_component.layer(crate::library_routes::body_limit()),
        ),
        r(
            GET,
            "/api/diagram-library/{id}",
            Open,
            crate::library_routes::get_component,
        ),
        r(
            PUT,
            "/api/diagram-library/{id}",
            Open,
            crate::library_routes::update_component.layer(crate::library_routes::body_limit()),
        ),
        r(
            DELETE,
            "/api/diagram-library/{id}",
            Open,
            crate::library_routes::delete_component,
        ),
        r(
            GET,
            "/api/diagrams",
            Open,
            crate::diagram_routes::list_diagrams,
        ),
        r(
            POST,
            "/api/diagrams",
            Open,
            crate::diagram_routes::create_diagram.layer(note_body_limit()),
        ),
        r(
            POST,
            "/api/diagrams/validate",
            Open,
            crate::diagram_routes::validate_diagram.layer(note_body_limit()),
        ),
        r(
            GET,
            "/api/diagrams/{id}",
            Open,
            crate::diagram_routes::get_diagram,
        ),
        r(
            PUT,
            "/api/diagrams/{id}",
            Open,
            crate::diagram_routes::update_diagram.layer(note_body_limit()),
        ),
        r(
            DELETE,
            "/api/diagrams/{id}",
            Open,
            crate::diagram_routes::delete_diagram,
        ),
        r(
            GET,
            "/api/remote-diagrams",
            Open,
            crate::remote_diagram_routes::list,
        ),
        r(
            POST,
            "/api/remote-diagrams",
            Open,
            crate::remote_diagram_routes::create.layer(note_body_limit()),
        ),
        r(
            GET,
            "/api/remote-diagrams/status",
            Open,
            crate::remote_diagram_routes::status,
        ),
        r(
            POST,
            "/api/remote-diagrams/copies",
            Open,
            crate::remote_diagram_routes::copy.layer(note_body_limit()),
        ),
        r(
            GET,
            "/api/remote-diagrams/{id}",
            Open,
            crate::remote_diagram_routes::get,
        ),
        r(
            PUT,
            "/api/remote-diagrams/{id}",
            Open,
            crate::remote_diagram_routes::update.layer(note_body_limit()),
        ),
        r(
            DELETE,
            "/api/remote-diagrams/{id}",
            Open,
            crate::remote_diagram_routes::delete,
        ),
        r(
            POST,
            "/api/remote-diagrams/{id}/lock",
            Open,
            crate::remote_diagram_routes::lock,
        ),
        r(
            DELETE,
            "/api/remote-diagrams/{id}/lock",
            Open,
            crate::remote_diagram_routes::release,
        ),
        r(
            POST,
            "/api/remote-diagrams/{id}/force-unlock",
            Open,
            crate::remote_diagram_routes::force_unlock.layer(note_body_limit()),
        ),
        r(
            GET,
            "/api/diagram-chat",
            Open,
            crate::diagram_chat_routes::get_conversation,
        ),
        r(
            DELETE,
            "/api/diagram-chat",
            Open,
            crate::diagram_chat_routes::clear_chat,
        ),
        r(
            POST,
            "/api/diagram-chat/messages",
            Open,
            crate::diagram_chat_routes::send_message
                .layer(crate::diagram_chat_routes::body_limit()),
        ),
        r(
            POST,
            "/api/diagram-chat/grants",
            Open,
            crate::diagram_chat_routes::allow_item.layer(crate::diagram_chat_routes::body_limit()),
        ),
        r(
            DELETE,
            "/api/diagram-chat/grants/{id}",
            Open,
            crate::diagram_chat_routes::revoke_grant,
        ),
        r(
            POST,
            "/api/diagram-chat/proposals/{id}/apply",
            Open,
            crate::diagram_chat_routes::apply_proposal
                .layer(crate::diagram_chat_routes::body_limit()),
        ),
        r(
            POST,
            "/api/diagram-chat/proposals/{id}/ignore",
            Open,
            crate::diagram_chat_routes::ignore_proposal,
        ),
        r(GET, "/{prefix}/api/config", Open, get_config),
        r(GET, "/{prefix}/api/branches", Open, get_branches),
        r(GET, "/{prefix}/api/base-branches", Open, get_base_branches),
        r(GET, "/{prefix}/api/project", Open, get_project),
        r(
            GET,
            "/{prefix}/api/review/tracks/{id}",
            Open,
            crate::review_run_routes::review_status,
        ),
        r(
            GET,
            "/{prefix}/api/review/tracks/{id}/findings",
            Open,
            crate::review_run_routes::review_findings,
        ),
        r(
            GET,
            "/{prefix}/api/project/auto-name",
            Open,
            fetch_auto_name_config,
        ),
        r(GET, "/{prefix}/api/worktrees", Open, get_worktrees),
        r(POST, "/{prefix}/api/worktrees", Open, create_worktree),
        r(
            DELETE,
            "/{prefix}/api/worktrees/{name}",
            Open,
            remove_worktree,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/merge",
            Open,
            merge_worktree,
        ),
        r(
            PUT,
            "/{prefix}/api/worktrees/{name}/label",
            Open,
            set_worktree_label,
        ),
        r(
            PUT,
            "/{prefix}/api/worktrees/{name}/archive",
            Open,
            set_worktree_archived,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/close",
            Open,
            close_worktree,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/open",
            Open,
            open_worktree,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/launch",
            Open,
            launch_worktree,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/send",
            Open,
            send_worktree_prompt,
        ),
        r(
            GET,
            "/{prefix}/api/worktrees/{name}/diff",
            Open,
            fetch_worktree_diff,
        ),
        r(
            GET,
            "/{prefix}/api/worktrees/{name}/tracks",
            Open,
            fetch_tracks,
        ),
        r(
            GET,
            "/{prefix}/api/worktrees/{name}/track-file",
            Open,
            fetch_track_file,
        ),
        r(
            PUT,
            "/{prefix}/api/worktrees/{name}/track-file",
            Open,
            save_track_file,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/tabs",
            Open,
            create_worktree_tab,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/shell",
            Open,
            create_worktree_shell_tab,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/agent-tabs",
            Open,
            create_worktree_agent_tab,
        ),
        r(
            PUT,
            "/{prefix}/api/worktrees/{name}/reviewer",
            Open,
            set_worktree_reviewer,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/tabs/{tabId}/select",
            Open,
            select_worktree_tab,
        ),
        r(
            DELETE,
            "/{prefix}/api/worktrees/{name}/tabs/{tabId}",
            Open,
            delete_worktree_tab,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/agent-terminal/refresh",
            Open,
            refresh_agent_terminal,
        ),
        r(
            POST,
            "/{prefix}/api/worktrees/{name}/sync-prs",
            Open,
            sync_worktree_prs,
        ),
        r(POST, "/{prefix}/api/pull-main", Open, pull_main),
        r(GET, "/{prefix}/api/ci-logs/{runId}", Open, fetch_ci_logs),
        r(
            POST,
            "/{prefix}/api/agents/worktrees/{name}/attach",
            Open,
            agents_attach,
        ),
        r(
            GET,
            "/{prefix}/api/agents/worktrees/{name}/history",
            Open,
            agents_history,
        ),
        r(
            POST,
            "/{prefix}/api/agents/worktrees/{name}/messages",
            Open,
            agents_send,
        ),
        r(
            POST,
            "/{prefix}/api/agents/worktrees/{name}/interrupt",
            Open,
            agents_interrupt,
        ),
        r(
            GET,
            "/{prefix}/ws/agents/worktrees/{name}",
            Open,
            ws_agents_stream,
        ),
        r(
            POST,
            "/{prefix}/api/notifications/{id}/dismiss",
            Open,
            dismiss_notification,
        ),
        r(GET, "/{prefix}/api/agents", Open, list_agents),
        r(POST, "/{prefix}/api/agents", Open, create_agent),
        r(POST, "/{prefix}/api/agents/validate", Open, validate_agent),
        r(PUT, "/{prefix}/api/agents/{id}", Open, update_agent),
        r(DELETE, "/{prefix}/api/agents/{id}", Open, delete_agent),
        r(
            PUT,
            "/{prefix}/api/github/auto-remove-on-merge",
            Open,
            set_auto_remove_on_merge,
        ),
        r(GET, "/{prefix}/ws/{worktree}", Open, ws_terminal),
    ]
}

/// The table without its handlers, for tests and audits.
pub fn specs() -> Vec<RouteSpec> {
    routes().into_iter().map(|r| r.spec).collect()
}

/// Build the router from the table. Inbox routes refuse a foreign `Host`
/// (S-07), WebSocket upgrades a foreign `Origin` (S-01), and frozen routes a
/// closed solution (S-04), before any handler runs.
pub fn build(state: &AppState) -> Router<AppState> {
    let mut by_path: BTreeMap<&'static str, MethodRouter<AppState>> = BTreeMap::new();
    for Route { spec, handler } in routes() {
        let mut handler = handler;
        if spec.freeze == Freeze::Frozen {
            handler = handler.route_layer(axum::middleware::from_fn_with_state(
                state.clone(),
                freeze_guard,
            ));
        }
        if spec.path.starts_with("/api/inbox") {
            handler = handler.route_layer(axum::middleware::from_fn(host_guard));
        }
        if is_upgrade(spec.path) {
            handler = handler.route_layer(axum::middleware::from_fn(upgrade_guard));
        }
        let merged = match by_path.remove(spec.path) {
            Some(existing) => existing.merge(handler),
            None => handler,
        };
        by_path.insert(spec.path, merged);
    }
    by_path
        .into_iter()
        .fold(Router::new(), |router, (path, handler)| {
            router.route(path, handler)
        })
}

/// The terminal and agent-stream sockets; the inbox streams check their own
/// credentials.
fn is_upgrade(path: &str) -> bool {
    path.contains("/ws/")
}

fn header_value(req: &Request, name: header::HeaderName) -> Option<String> {
    req.headers().get(name)?.to_str().ok().map(str::to_string)
}

async fn host_guard(req: Request, next: Next) -> Response {
    let host = header_value(&req, header::HOST).unwrap_or_default();
    match crate::inbox_routes::check_host(&host) {
        Ok(()) => next.run(req).await,
        Err(e) => e.into_response(),
    }
}

/// A browser always sends `Origin` on an upgrade; a page elsewhere must not
/// reach a PTY. Clients without one (the CLI) are not a browser.
async fn upgrade_guard(req: Request, next: Next) -> Response {
    let host = header_value(&req, header::HOST).unwrap_or_default();
    if let Err(e) = crate::inbox_routes::check_host(&host) {
        return e.into_response();
    }
    let origin = header_value(&req, header::ORIGIN);
    let same = |o: &str| o == format!("http://{host}") || o == format!("https://{host}");
    if origin.as_deref().is_some_and(|o| !same(o)) {
        return ApiError::new(403, "Cross-origin upgrade refused".to_string()).into_response();
    }
    next.run(req).await
}

/// Refuse a frozen route on a closed solution. An unauthenticated caller
/// passes through to the handler's own 401/403, so closure is never revealed
/// to it.
async fn freeze_guard(
    State(state): State<AppState>,
    Path(params): Path<std::collections::HashMap<String, String>>,
    req: Request,
    next: Next,
) -> Response {
    let Some(id) = params.get("id") else {
        return next.run(req).await;
    };
    if !authenticated(&state, req.headers(), req.method().as_str()) {
        return next.run(req).await;
    }
    let closed = state
        .inbox
        .store()
        .read_events(id)
        .is_ok_and(|events| common::domain::inbox_events::is_closed(&events));
    if closed {
        return ApiError::coded(
            409,
            "solution_closed",
            format!("solution {id} is closed; reopen it to change it"),
        )
        .into_response();
    }
    next.run(req).await
}

fn authenticated(state: &AppState, headers: &axum::http::HeaderMap, method: &str) -> bool {
    if crate::inbox_routes::check(headers, method).is_ok() {
        return true;
    }
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    state.operator.classify(token).is_some()
}
