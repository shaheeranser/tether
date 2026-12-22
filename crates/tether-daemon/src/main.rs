//! Background daemon binary (`tetherd`) owning watchers, HTTP ingest, UDS RPC, and atomic writes.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clap::Parser;
use tether_daemon::config::{
    DEFAULT_DEBOUNCE_MS, DEFAULT_HTTP_PORT, DaemonConfig, WatchRootConfig, WorktreeWatchConfig,
    load_or_create_ingest_token, load_worktrees, render_systemd_user_unit,
};
use tether_daemon::http::{HttpState, bind_http_listener, build_router, serve_http};
use tether_daemon::pipeline::Pipeline;
use tether_daemon::uds::{RpcContext, bind_uds_listener, serve_uds};
use tether_daemon::watcher::run_watcher;
use tether_store::Store;
use tokio::sync::{mpsc, watch};
use tracing_subscriber::EnvFilter;

/// Bounded notification queue from HTTP `/ingest` to the debounced watcher loop.
const INGEST_NOTIFY_CAPACITY: usize = 64;

#[derive(Debug, Parser)]
#[command(
    name = "tetherd",
    version,
    about = "Tether background context engine daemon"
)]
struct Cli {
    /// Path to the SQLite database file (defaults to XDG data dir).
    #[arg(long)]
    db: Option<PathBuf>,

    /// Path to the owner-only (`0600`) Unix domain socket.
    #[arg(long)]
    socket: Option<PathBuf>,

    /// Localhost TCP port for `POST /ingest` and `GET /health` (bound strictly to 127.0.0.1).
    #[arg(long)]
    http_port: Option<u16>,

    /// Path to the `0600` bearer token file for `POST /ingest`.
    #[arg(long)]
    token_path: Option<PathBuf>,

    /// Debounce window in milliseconds for filesystem and git events.
    #[arg(long)]
    debounce_ms: Option<u64>,

    /// Git worktree paths to watch and compile `.tether/HEAD.md` for (repeatable).
    #[arg(long = "worktree")]
    worktrees: Vec<PathBuf>,

    /// Custom harness watch roots as `SURFACE=PATH` (repeatable; replaces default roots when set).
    #[arg(long = "watch-root")]
    watch_roots: Vec<String>,

    /// Print the `systemd --user` unit template (`OD-07`) to stdout and exit.
    #[arg(long)]
    print_systemd_unit: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();

    if cli.print_systemd_unit {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("tetherd"));
        print!("{}", render_systemd_user_unit(&exe));
        return ExitCode::SUCCESS;
    }

    init_stderr_tracing();

    let config = match build_config(cli) {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(error = %err, "invalid daemon configuration");
            return ExitCode::FAILURE;
        }
    };

    if let Err(err) = run_daemon(config).await {
        tracing::error!(error = %err, "tetherd exited with error");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

fn init_stderr_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .with_target(false)
        .try_init();
}

fn build_config(cli: Cli) -> Result<DaemonConfig, String> {
    let mut cfg = DaemonConfig::from_env().unwrap_or_else(|| DaemonConfig {
        db_path: PathBuf::from("tether.db"),
        socket_path: PathBuf::from("tetherd.sock"),
        http_port: DEFAULT_HTTP_PORT,
        ingest_token_path: PathBuf::from("ingest.token"),
        debounce_ms: DEFAULT_DEBOUNCE_MS,
        worktrees: Vec::new(),
        watch_roots: Vec::new(),
    });

    if let Some(db) = cli.db {
        cfg.db_path = db;
    }
    if let Some(socket) = cli.socket {
        cfg.socket_path = socket;
    }
    if let Some(port) = cli.http_port {
        cfg.http_port = port;
    }
    if let Some(token_path) = cli.token_path {
        cfg.ingest_token_path = token_path;
    }
    if let Some(debounce_ms) = cli.debounce_ms {
        cfg.debounce_ms = debounce_ms;
    }
    if !cli.worktrees.is_empty() {
        cfg.worktrees = cli
            .worktrees
            .into_iter()
            .map(|worktree_path| WorktreeWatchConfig {
                worktree_path,
                projections: Vec::new(),
            })
            .collect();
    }
    if !cli.watch_roots.is_empty() {
        let mut parsed_roots = Vec::with_capacity(cli.watch_roots.len());
        for spec in cli.watch_roots {
            let Some((surface, root)) = spec.split_once('=') else {
                return Err(format!("expected --watch-root SURFACE=PATH, got '{spec}'"));
            };
            parsed_roots.push(WatchRootConfig {
                surface_id: surface.trim().to_string(),
                root: PathBuf::from(root.trim()),
            });
        }
        cfg.watch_roots = parsed_roots;
    }

    Ok(cfg)
}

async fn run_daemon(config: DaemonConfig) -> Result<(), Box<dyn std::error::Error>> {
    let store = Arc::new(Mutex::new(Store::open(&config.db_path)?));
    let bearer_token = load_or_create_ingest_token(&config.ingest_token_path)?;

    let uds_listener = bind_uds_listener(&config.socket_path)?;
    let http_listener = bind_http_listener(config.http_port).await?;
    let http_addr = http_listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (ingest_tx, ingest_rx) = mpsc::channel::<()>(INGEST_NOTIFY_CAPACITY);

    let worktrees_path = Some(config.ingest_token_path.with_file_name("worktrees.json"));
    let mut initial_worktrees = worktrees_path
        .as_deref()
        .map(load_worktrees)
        .unwrap_or_default();
    for wt in &config.worktrees {
        if !initial_worktrees
            .iter()
            .any(|existing| existing.worktree_path == wt.worktree_path)
        {
            initial_worktrees.push(wt.clone());
        }
    }

    let pipeline = Arc::new(Pipeline::new(Arc::clone(&store), initial_worktrees));
    let rpc_ctx = Arc::new(
        RpcContext::new(Arc::clone(&store)).with_pipeline(Arc::clone(&pipeline), worktrees_path),
    );
    let http_state = HttpState::new(Arc::clone(&store), bearer_token, Some(ingest_tx));

    let uds_task = tokio::spawn(serve_uds(uds_listener, rpc_ctx, shutdown_rx.clone()));
    let http_task = tokio::spawn(serve_http(
        http_listener,
        build_router(http_state),
        shutdown_rx.clone(),
    ));
    let watcher_task = tokio::spawn(run_watcher(
        pipeline,
        config.watch_roots.clone(),
        Duration::from_millis(config.debounce_ms),
        ingest_rx,
        shutdown_rx,
    ));

    tracing::info!(
        socket = %config.socket_path.display(),
        http_addr = %http_addr,
        debounce_ms = config.debounce_ms,
        worktrees = config.worktrees.len(),
        "tetherd listening"
    );

    wait_for_shutdown_signal().await;
    tracing::info!("shutdown signal received; stopping tasks");
    let _ = shutdown_tx.send(true);

    let _ = uds_task.await;
    let _ = http_task.await;
    let _ = watcher_task.await;

    if let Err(err) = fs::remove_file(&config.socket_path)
        && err.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(
            socket = %config.socket_path.display(),
            error = %err,
            "failed to remove UDS socket on shutdown"
        );
    }

    tracing::info!("tetherd stopped cleanly");
    Ok(())
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut stream) = sigterm {
                    let _ = stream.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
