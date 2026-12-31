#![allow(dead_code)]

mod adapters;
#[cfg(test)]
mod closure_e2e_tests;
#[cfg(test)]
mod e2e_tests;
mod inbox_routes;
mod inbox_runner;
#[cfg(test)]
mod diagram_chat_e2e_tests;
mod diagram_chat_routes;
mod diagram_routes;
#[cfg(test)]
mod diagram_space_e2e_tests;
#[cfg(test)]
mod library_e2e_tests;
mod library_routes;
#[cfg(test)]
mod opencode_e2e_tests;
#[cfg(test)]
mod opencode_test_support;
mod operator_auth;
#[cfg(test)]
mod operator_e2e_tests;
mod operator_routes;
#[cfg(test)]
mod project_review_e2e_tests;
#[cfg(test)]
mod remote_diagram_e2e_tests;
#[cfg(test)]
mod remote_diagram_gcs_test;
mod remote_diagram_routes;
mod review_run_routes;
mod server;
mod services;
#[cfg(test)]
mod solution_e2e_tests;
mod solution_routes;
mod track_routes;

// Reusable modules live in the `common` crate; alias them at the crate root so
// existing `crate::config` / `crate::domain` / `crate::util` paths keep working.
pub use common::{config, domain, util};

use adapters::projects_registry::ProjectsRegistry;
use adapters::terminal::TerminalManager;
use clap::{Parser, Subcommand};
use server::AppState;
use services::project_manager::ProjectManager;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tracing::Subscriber;
use tracing_subscriber::filter::{EnvFilter, FilterExt, filter_fn};
use tracing_subscriber::layer::{Filter, Layer, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;

#[derive(Parser)]
#[command(name = "sebenza-server", about = "Sebenza backend daemon (Rust)")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the HTTP/WebSocket server.
    Serve {
        /// Port to bind (defaults to $PORT, then 5111).
        #[arg(long)]
        port: Option<u16>,
        /// Host to bind (defaults to $SEBENZA_HOST, then 127.0.0.1).
        ///
        /// Loopback is the default deliberately: most routes are unauthenticated,
        /// so binding all interfaces exposes worktree creation, the terminal PTY,
        /// and agent control to anything that can reach the port. Pass
        /// `--host 0.0.0.0` to opt in explicitly.
        #[arg(long)]
        host: Option<String>,
    },
}

/// Default bind host. Loopback, not `0.0.0.0` — see `Command::Serve::host`.
const DEFAULT_BIND_HOST: &str = "127.0.0.1";

/// Resolve the bind address from the flag, then the environment, then the loopback
/// default. An unparseable host falls back to the default rather than binding
/// something unintended.
fn resolve_bind_addr(host_flag: Option<&str>, host_env: Option<&str>, port: u16) -> SocketAddr {
    let raw = host_flag
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| host_env.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or(DEFAULT_BIND_HOST);

    match raw.parse::<std::net::IpAddr>() {
        Ok(ip) => SocketAddr::new(ip, port),
        Err(_) => {
            tracing::warn!("invalid bind host {raw:?}; falling back to {DEFAULT_BIND_HOST}");
            SocketAddr::new(DEFAULT_BIND_HOST.parse().expect("valid default host"), port)
        }
    }
}

/// `configured`, but never the Google client library or what carries its
/// requests: they can log credentials, lock hashes and holder names.
fn log_filter<S>(configured: EnvFilter) -> impl Filter<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    const SILENT: [&str; 5] = ["google_cloud", "tonic", "h2", "reqwest", "hyper_util"];
    configured.and(filter_fn(|event| {
        !SILENT.iter().any(|lib| event.target().starts_with(lib))
    }))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let configured = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let output = tracing_subscriber::fmt::layer();
    tracing_subscriber::registry()
        .with(output.with_filter(log_filter(configured)))
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Serve { port, host } => serve(port, host).await,
    }
}

async fn serve(port_opt: Option<u16>, host_opt: Option<String>) -> anyhow::Result<()> {
    let port = port_opt
        .or_else(|| std::env::var("PORT").ok().and_then(|p| p.parse().ok()))
        .unwrap_or(5111);
    let host_env = std::env::var("SEBENZA_HOST").ok();
    let addr = resolve_bind_addr(host_opt.as_deref(), host_env.as_deref(), port);

    let cwd = std::env::current_dir()?;
    let project_dir = config::project_root(&cwd.to_string_lossy());

    let control_base_url = format!("http://127.0.0.1:{port}");
    let registry = ProjectsRegistry::new();
    let manager = Arc::new(
        ProjectManager::new(registry, control_base_url).with_opencode(Arc::new(
            services::opencode_service::OpencodeClient::new(Default::default()),
        )),
    );
    // Load persisted projects, then serve the launch cwd for this session only.
    manager.load_persisted();
    let launch = manager.add_ephemeral(&project_dir);

    // Tell the user if a custom-agent entry has been superseded by a built-in. Otherwise
    // this is a silent breaking change: the shipped example config used to define an
    // `opencode:` custom agent, and `list_agent_definitions` now discards that entry in
    // favour of the built-in, so a customised command would just stop taking effect.
    let shadowed = common::services::agent_registry::shadowed_custom_agent_ids(&launch.config());
    if !shadowed.is_empty() {
        tracing::warn!(
            "custom agent(s) {} in {project_dir} are now BUILT IN, so those `agents:` entries \
             are ignored. Delete them, or rename the key (e.g. `{}-custom:`) to keep a \
             divergent command.",
            shadowed.join(", "),
            shadowed[0],
        );
    }

    // An unusable systemAgent block (e.g. `agent: grok`) stops startup rather
    // than silently running without, or with a less restricted, agent (FR-13).
    let system_agent_config = common::config::load_system_agent_config()
        .map_err(|e| anyhow::anyhow!("invalid ~/.ai/sebenza.yaml: {e}"))?;
    tracing::info!(
        enabled = system_agent_config.enabled,
        agent = system_agent_config.agent.as_str(),
        max_concurrent = system_agent_config.max_concurrent,
        timeout_secs = system_agent_config.timeout_secs,
        "inbox system agent configured"
    );

    let terminal = Arc::new(TerminalManager::new(port));
    // Reap orphaned grouped sessions from previous runs before serving.
    terminal.cleanup_stale_sessions();
    let frontend_dist = resolve_frontend_dist(&project_dir);

    let inbox_store = adapters::inbox_store::InboxStore::new();
    match inbox_store.sweep_orphans() {
        Ok(removed) if !removed.is_empty() => {
            tracing::info!(count = removed.len(), "inbox: removed orphaned sidecars")
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("inbox: orphan sweep failed: {e}"),
    }

    let notify_config = common::config::load_notify_config()
        .map_err(|e| anyhow::anyhow!("invalid ~/.ai/sebenza.yaml: {e}"))?;
    let factory = Arc::new(operator_routes::FactorySettings::new(
        std::path::Path::new(&std::env::var("HOME").unwrap_or_default())
            .join(".ai")
            .join("sebenza.yaml"),
    ));
    // Every note write is admitted against the solution roles' briefs
    // (FR-06), so the brief context exists before the inbox does.
    let catalogue = adapters::projects_registry::ProjectsRegistry::new();
    let briefs = Arc::new(services::solution::briefs::SolutionBriefs::new(
        inbox_store.dir().to_path_buf(),
        Arc::new(move || catalogue.list()),
        factory.clone(),
    ));
    let inbox = Arc::new(
        services::inbox_service::InboxService::for_roles(
            inbox_store,
            adapters::projects_registry::ProjectsRegistry::new(),
            Some(briefs),
        )
        .map_err(|e| anyhow::anyhow!("inbox: {e}"))?
        .with_notify(services::inbox_service::NotifySettings {
            max_attempts: notify_config.max_attempts,
            base_delay_secs: notify_config.base_delay_secs,
        }),
    );
    // Backfill before anything serves: one `migrated` event per request that
    // lacks one, so history is complete and restarts append nothing (FR-10).
    match inbox.backfill_migrations() {
        Ok(n) => tracing::info!(appended = n, "inbox: request backfill done"),
        Err(e) => tracing::warn!("inbox: request backfill failed: {e}"),
    }
    // Chat and the system agent share one stream manager: their conversation
    // ids never collide (`system-agent:<ulid>`), and one turn per id holds.
    let agent_stream = Arc::new(services::agent_stream::AgentStreamManager::new());
    let system_agent = services::system_agent::SystemAgentService::new(
        system_agent_config,
        inbox.clone(),
        agent_stream.clone(),
        services::system_agent::SystemAgentOptions::default(),
    );
    // Finished triage jobs set priority and record proposals, advice or a
    // failure flag; nothing a job returns is ever delivered (AA-D2).
    system_agent.set_sink(Arc::new(services::system_agent::apply::TriageApplier::new(
        inbox.clone(),
    )));
    inbox.set_request_observer(system_agent.observer());
    // Requests that arrived while the daemon was down, or whose triage died
    // with it, are triaged now — once each (TD-2).
    let recovered = system_agent.recover_on_startup();
    if recovered > 0 {
        tracing::info!(count = recovered, "inbox: re-queued untriaged requests");
    }

    // Confirmed resolutions reach their origin worktree's agent pane only
    // through this sink, and only from confirm and redeliver (T-02).
    inbox.set_pane_sink(Arc::new(services::pane_delivery::TmuxPaneSink::new(
        manager.clone(),
        terminal.clone(),
    )));

    // Handover chat: no `enabled` switch exists; the zero-tool probe below is
    // the only thing that turns it on, and anything it cannot prove keeps it off.
    let chat_config = common::config::load_chat_config()
        .map_err(|e| anyhow::anyhow!("invalid ~/.ai/sebenza.yaml: {e}"))?;
    let chat_gate = Arc::new(services::chat::gate::ChatGate::new(
        chat_config,
        std::env::temp_dir().join(format!("sebenza-chat-{}", std::process::id())),
    ));
    let operator = Arc::new(operator_auth::OperatorAuth::new());
    let roles = Arc::new(services::role_runner::RoleRunner::new(
        agent_stream.clone(),
        std::env::temp_dir().join(format!("sebenza-roles-{}", std::process::id())),
        system_agent.config().max_concurrent,
    ));
    if let Ok(token) = adapters::control_token::load_control_token() {
        roles.add_known_secret(&token);
    }
    let solution = Arc::new(services::solution::SolutionService::new(
        inbox.clone(),
        roles.clone(),
        factory.clone(),
    ));
    let interrupted = solution.recover_interrupted();
    if interrupted > 0 {
        tracing::warn!(
            "{interrupted} solution job(s) were interrupted by the last shutdown; marked failed"
        );
    }
    let reviews = Arc::new(services::project_review::ProjectReviewService::new(
        inbox.clone(),
        roles.clone(),
        factory.clone(),
        std::env::temp_dir().join(format!("sebenza-review-snapshots-{}", std::process::id())),
    ));
    // Worktrees with their own reviewer/test agent are reviewed in its pane.
    reviews.set_reviewer_panes(Arc::new(services::pane_delivery::TmuxReviewerPanes::new(
        manager.clone(),
        terminal.clone(),
    )));
    let library = Arc::new(common::services::diagram_library::DiagramLibraryService::default());
    let diagrams = Arc::new(common::services::diagram_space::DiagramSpaceService::default());
    let diagram_chat =
        services::diagram_chat::DiagramChatService::new(services::diagram_chat::ChatParts {
            dir: services::diagram_chat::store::default_dir(),
            temp_root: std::env::temp_dir(),
            diagrams: diagrams.clone(),
            library: library.clone(),
            roles,
            factory: factory.clone(),
            host: services::diagram_chat::provider::HelperHost::from_process(),
            audit: Arc::new(services::diagram_chat::audit::TracingChatAudit),
        });
    let state = AppState {
        manager,
        terminal,
        agent_stream,
        project_inits: Arc::new(services::project_init_service::ProjectInitTracker::new()),
        inbox_jobs: Arc::new(services::inbox_jobs::ConversionJobManager::new()),
        inbox,
        system_agent,
        operator,
        factory,
        solution,
        reviews,
        chat_gate: chat_gate.clone(),
        library,
        diagrams,
        diagram_chat: Arc::new(diagram_chat),
        completion: Arc::new(services::track_completion::TrackCompletionService::new(
            common::adapters::review_log::default_review_root(),
        )),
        frontend_dist,
    };

    state
        .solution
        .set_converter(Arc::new(inbox_runner::ServerHandoverConverter::new(
            state.clone(),
        )));
    server::spawn_background_loops(state.clone());
    // Completion repair: at startup, then every five minutes (FR-04).
    services::completion_reconciler::spawn(state.clone());
    state.manager.follow_opencode();
    start_review_workers(&state, port);
    // Dismissal notices: rebuilt from the log now, then retried on a timer.
    services::notice_dispatcher::spawn(state.inbox.clone(), notify_config.poll_secs);
    // The capability probe runs in the background; chat answers 503 until it passes.
    {
        let gate = chat_gate.clone();
        tokio::spawn(async move {
            gate.probe().await;
        });
    }
    let remote = Arc::new(remote_space());
    let app = server::build_router(state).layer(axum::Extension(remote.clone()));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tokio::spawn(async move { remote.reconcile().await });
    tracing::info!(
        "Sebenza serve: http://localhost:{port} (project: {project_dir}, prefix: /{})",
        launch.prefix
    );
    if !addr.ip().is_loopback() {
        tracing::warn!(
            "bound {addr} — NOT loopback. Most routes are unauthenticated, so the dashboard, \
             terminal PTY and agent control are reachable by anything that can reach this port."
        );
    }

    // Self-register as a migration sensor so peer servers (and `sebenza-cli project
    // migrate`) can discover this instance; deregister on graceful shutdown.
    let pid = std::process::id();
    let self_entry = adapters::instance_registry::InstanceEntry {
        port,
        project_dir: project_dir.clone(),
        pid,
    };
    adapters::instance_registry::register(&self_entry);

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    adapters::instance_registry::deregister(port, Some(pid));
    Ok(())
}

/// The remote diagram space the machine's settings ask for. The bucket is
/// first contacted when it is first used.
fn remote_space() -> remote_diagram_routes::RemoteSpace {
    remote_diagram_routes::RemoteSpace::new(
        common::config::load_remote_diagrams(),
        |space| {
            let runtime = tokio::runtime::Handle::current();
            Arc::new(adapters::gcs_store::GcsStore::new(runtime, &space.bucket))
        },
        Default::default(),
    )
}

/// Start the standards-review workers when a conformant launcher exists;
/// otherwise say why once and leave jobs queued (D-04).
fn start_review_workers(state: &AppState, port: u16) {
    use services::standards_review::{launcher, workers};
    match launcher::conformant_launcher(
        state.review_runs(),
        state.agent_stream.clone(),
        port,
        std::env::var_os("PATH"),
    ) {
        Ok(l) => workers::spawn_workers(state.clone(), Arc::new(l), workers::DEFAULT_WORKERS),
        Err(reason) => workers::block_dispatch(reason),
    }
}

/// Resolve when the process receives SIGINT or SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

/// Optional on-disk SPA override. The frontend is embedded in the binary by
/// default (see `server::FrontendAssets`); setting `$SEBENZA_FRONTEND_DIST` to a
/// directory serves from disk instead (handy for iterating on a fresh build
/// without recompiling). `None` → serve the embedded bundle.
fn resolve_frontend_dist(_project_dir: &str) -> Option<PathBuf> {
    let dir = std::env::var("SEBENZA_FRONTEND_DIST").ok()?;
    let path = PathBuf::from(dir);
    path.is_dir().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Written(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Written {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    // TS-77
    #[test]
    fn the_google_library_is_never_logged() {
        let written = Written::default();
        let sink = written.clone();
        let output = tracing_subscriber::fmt::layer().with_writer(move || sink.clone());
        let configured = EnvFilter::new("trace,google_cloud_storage=trace,h2=trace");
        let subscriber =
            tracing_subscriber::registry().with(output.with_filter(log_filter(configured)));
        tracing::subscriber::with_default(subscriber, || {
            tracing::error!(target: "google_cloud_storage::storage", "hidden");
            tracing::error!(target: "google_cloud_gax_internal::grpc", "hidden");
            tracing::error!(target: "google_cloud_auth", "hidden");
            tracing::error!(target: "h2::codec", "hidden");
            let span = tracing::error_span!(target: "google_cloud_storage", "hidden");
            span.in_scope(|| tracing::trace!("shown"));
        });
        let written = String::from_utf8(written.0.lock().unwrap().clone()).unwrap();
        assert!(
            written.contains("shown") && !written.contains("hidden"),
            "{written}"
        );
    }

    #[test]
    fn defaults_to_loopback_when_nothing_is_set() {
        let addr = resolve_bind_addr(None, None, 5111);
        assert_eq!(addr.ip().to_string(), "127.0.0.1");
        assert_eq!(addr.port(), 5111);
        assert!(
            addr.ip().is_loopback(),
            "default bind must not be reachable off-host"
        );
    }

    #[test]
    fn all_interfaces_require_an_explicit_opt_in() {
        let addr = resolve_bind_addr(Some("0.0.0.0"), None, 5111);
        assert_eq!(addr.ip().to_string(), "0.0.0.0");
        assert!(!addr.ip().is_loopback());
    }

    #[test]
    fn env_is_honoured_and_the_flag_wins_over_it() {
        assert_eq!(
            resolve_bind_addr(None, Some("0.0.0.0"), 80)
                .ip()
                .to_string(),
            "0.0.0.0"
        );
        assert_eq!(
            resolve_bind_addr(Some("127.0.0.1"), Some("0.0.0.0"), 80)
                .ip()
                .to_string(),
            "127.0.0.1",
            "an explicit --host must override the environment"
        );
    }

    #[test]
    fn blank_and_invalid_hosts_fall_back_to_loopback() {
        for bad in ["", "   ", "not-an-ip", "example.com"] {
            let addr = resolve_bind_addr(Some(bad), None, 5111);
            assert!(
                addr.ip().is_loopback(),
                "host {bad:?} must fall back to loopback, got {}",
                addr.ip()
            );
        }
    }

    #[test]
    fn ipv6_loopback_is_accepted() {
        let addr = resolve_bind_addr(Some("::1"), None, 5111);
        assert!(addr.ip().is_loopback());
        assert!(addr.is_ipv6());
    }
}
