//! Owner-only (`0600`) Unix domain socket listener and NDJSON RPC dispatcher.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tether_compiler::compile_head;
use tether_core::{
    ErrorCode, HeadParams, HeadResult, LinkParams, LinkResult, ListSessionsParams,
    ListSessionsResult, RegisterWorktreeParams, RegisterWorktreeResult, RpcCall, RpcRequest,
    RpcResponse, StatusResult, TetherGetTurnsArgs, TetherSearchArgs, TetherSearchResult,
    TokenBudget, decode_frame, encode_frame,
};
use tether_store::{
    BranchLineage, DEFAULT_GET_TURNS_LIMIT, DEFAULT_RECENT_TURNS_LIMIT, DEFAULT_SEARCH_LIMIT,
    DEFAULT_SESSIONS_LIMIT, HeadSnapshotQuery, SearchQuery, Store,
};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;

use crate::config::{ProjectionSpec, WorktreeWatchConfig, parse_projection_target, save_worktrees};
use crate::git::inspect_worktree;
use crate::pipeline::Pipeline;

/// Hard upper bound on a single incoming UDS NDJSON frame (1 MiB).
const MAX_RPC_LINE_BYTES: usize = 1024 * 1024;

/// Errors returned while binding or serving the daemon Unix domain socket.
#[derive(Debug, Error)]
pub enum UdsError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("daemon socket is already held by a live process: {0}")]
    SocketInUse(PathBuf),
}

/// Shared state passed to UDS RPC handlers.
pub struct RpcContext {
    pub store: Arc<Mutex<Store>>,
    pub started_at: Instant,
    pub version: String,
    pub pipeline: Option<Arc<Pipeline>>,
    pub worktrees_path: Option<PathBuf>,
}

impl RpcContext {
    /// Creates a new RPC context backed by `store`.
    pub fn new(store: Arc<Mutex<Store>>) -> Self {
        Self {
            store,
            started_at: Instant::now(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            pipeline: None,
            worktrees_path: None,
        }
    }

    /// Attaches a live [`Pipeline`] and optional persistence file for `register_worktree` RPCs.
    pub fn with_pipeline(
        mut self,
        pipeline: Arc<Pipeline>,
        worktrees_path: Option<PathBuf>,
    ) -> Self {
        self.pipeline = Some(pipeline);
        self.worktrees_path = worktrees_path;
        self
    }
}

/// Binds a `0600` Unix domain socket at `socket_path`, removing any stale socket first.
///
/// Refuses to unlink the socket if another live daemon accepts a connection on it.
pub fn bind_uds_listener(socket_path: &Path) -> Result<UnixListener, UdsError> {
    if let Some(parent) = socket_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    if socket_path.exists() {
        match StdUnixStream::connect(socket_path) {
            Ok(_) => return Err(UdsError::SocketInUse(socket_path.to_path_buf())),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                ) =>
            {
                fs::remove_file(socket_path)?;
            }
            Err(err) => return Err(UdsError::Io(err)),
        }
    }

    let listener = UnixListener::bind(socket_path)?;
    fs::set_permissions(socket_path, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Accepts UDS client connections until `shutdown` signals `true`.
pub async fn serve_uds(
    listener: UnixListener,
    ctx: Arc<RpcContext>,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(), UdsError> {
    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _addr)) => {
                        let conn_ctx = Arc::clone(&ctx);
                        let conn_shutdown = shutdown.clone();
                        tokio::spawn(async move {
                            if let Err(err) = handle_connection(stream, conn_ctx, conn_shutdown).await {
                                tracing::warn!(error = %err, "uds client connection ended with error");
                            }
                        });
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "uds accept failed");
                    }
                }
            }
        }
    }
    Ok(())
}

async fn handle_connection(
    stream: UnixStream,
    ctx: Arc<RpcContext>,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut buf = Vec::new();

    loop {
        buf.clear();
        let read_bytes = tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
                continue;
            }
            result = read_bounded_line(&mut reader, &mut buf, MAX_RPC_LINE_BYTES) => {
                result?
            }
        };

        if read_bytes == 0 {
            break;
        }

        let response = match std::str::from_utf8(&buf) {
            Ok(line) => match decode_frame::<RpcRequest>(line) {
                Ok(request) => dispatch_request(&ctx, request),
                Err(err) => RpcResponse::err(0, ErrorCode::InvalidRequest, err.to_string()),
            },
            Err(_) => RpcResponse::err(0, ErrorCode::InvalidRequest, "request is not valid UTF-8"),
        };

        let encoded = match encode_frame(&response) {
            Ok(line) => line,
            Err(err) => {
                let fallback = RpcResponse::err(response.id, ErrorCode::Internal, err.to_string());
                encode_frame(&fallback).unwrap_or_else(|_| {
                    "{\"id\":0,\"ok\":false,\"error\":{\"code\":\"internal\",\"message\":\"encode error\"}}".to_string()
                })
            }
        };

        write_half.write_all(encoded.as_bytes()).await?;
        write_half.write_all(b"\n").await?;
        write_half.flush().await?;
    }

    Ok(())
}

async fn read_bounded_line<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<usize> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(total);
        }
        let newline_pos = available.iter().position(|byte| *byte == b'\n');
        let take = newline_pos.map_or(available.len(), |pos| pos + 1);
        if total + take > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "RPC frame exceeds maximum size",
            ));
        }
        buf.extend_from_slice(&available[..take]);
        reader.consume(take);
        total += take;
        if newline_pos.is_some() {
            return Ok(total);
        }
    }
}

/// Synchronously dispatches a single decoded `RpcRequest` against `ctx`.
pub fn dispatch_request(ctx: &RpcContext, request: RpcRequest) -> RpcResponse {
    let id = request.id;
    match request.call {
        RpcCall::Status(_) => handle_status(ctx, id),
        RpcCall::Search(args) => handle_search(ctx, id, args),
        RpcCall::GetTurns(args) => handle_get_turns(ctx, id, args),
        RpcCall::Head(params) => handle_head(ctx, id, params),
        RpcCall::Link(params) => handle_link(ctx, id, params),
        RpcCall::RegisterWorktree(params) => handle_register_worktree(ctx, id, params),
        RpcCall::ListSessions(params) => handle_list_sessions(ctx, id, params),
    }
}

fn handle_status(ctx: &RpcContext, id: u64) -> RpcResponse {
    let Ok(store) = ctx.store.lock() else {
        return RpcResponse::err(id, ErrorCode::Internal, "store lock poisoned");
    };
    match store.counts() {
        Ok(counts) => {
            let result = StatusResult {
                version: ctx.version.clone(),
                uptime_secs: ctx.started_at.elapsed().as_secs(),
                projects: counts.projects,
                sessions: counts.sessions,
                turns: counts.turns,
            };
            encode_ok(id, &result)
        }
        Err(err) => RpcResponse::err(id, ErrorCode::Internal, err.to_string()),
    }
}

fn handle_search(ctx: &RpcContext, id: u64, args: TetherSearchArgs) -> RpcResponse {
    let Ok(store) = ctx.store.lock() else {
        return RpcResponse::err(id, ErrorCode::Internal, "store lock poisoned");
    };

    let lineage = resolve_search_lineage(&store, &args);
    let query = SearchQuery {
        query: args.query,
        lineage,
        surface: args.surface,
        limit: args.limit.map_or(DEFAULT_SEARCH_LIMIT, |n| n as usize),
    };

    match store.search_turns(&query) {
        Ok(hits) => encode_ok(id, &TetherSearchResult { hits }),
        Err(err) => RpcResponse::err(id, ErrorCode::Internal, err.to_string()),
    }
}

fn resolve_search_lineage(store: &Store, args: &TetherSearchArgs) -> BranchLineage {
    let Some(project_path) = args.project_path.as_deref() else {
        return BranchLineage {
            project_id: None,
            current_branch: args.branch.clone().unwrap_or_default(),
            default_branch: String::new(),
            merged_ancestors: Vec::new(),
        };
    };

    if let Ok(info) = inspect_worktree(Path::new(project_path)) {
        let project_id = store
            .find_project_by_git_common_dir(&info.git_common_dir.to_string_lossy())
            .ok()
            .flatten()
            .map_or(info.project_id, |project| project.project_id);
        return BranchLineage {
            project_id: Some(project_id),
            current_branch: args.branch.clone().unwrap_or(info.git_state.branch),
            default_branch: info.default_branch,
            merged_ancestors: info.merged_ancestors,
        };
    }

    BranchLineage {
        project_id: Some(project_path.to_string()),
        current_branch: args.branch.clone().unwrap_or_default(),
        default_branch: "main".to_string(),
        merged_ancestors: Vec::new(),
    }
}

fn handle_get_turns(ctx: &RpcContext, id: u64, args: TetherGetTurnsArgs) -> RpcResponse {
    let Ok(store) = ctx.store.lock() else {
        return RpcResponse::err(id, ErrorCode::Internal, "store lock poisoned");
    };
    let limit = args.limit.map_or(DEFAULT_GET_TURNS_LIMIT, |n| n as usize);
    match store.get_turns(&args.session_id, args.start_seq, args.end_seq, limit) {
        Ok(result) => encode_ok(id, &result),
        Err(err) => RpcResponse::err(id, ErrorCode::Internal, err.to_string()),
    }
}

fn handle_head(ctx: &RpcContext, id: u64, params: HeadParams) -> RpcResponse {
    let target_path = params.worktree_path.or(params.project_path);
    let Some(path_str) = target_path else {
        return RpcResponse::err(
            id,
            ErrorCode::InvalidRequest,
            "head RPC requires 'worktree_path' or 'project_path'",
        );
    };

    let info = match inspect_worktree(Path::new(&path_str)) {
        Ok(info) => info,
        Err(err) => return RpcResponse::err(id, ErrorCode::InvalidRequest, err.to_string()),
    };

    let mut git_state = info.git_state;
    if let Some(branch_override) = params.branch {
        git_state.branch = branch_override;
    }

    let Ok(mut store) = ctx.store.lock() else {
        return RpcResponse::err(id, ErrorCode::Internal, "store lock poisoned");
    };

    let project_id =
        match store.find_project_by_git_common_dir(&info.git_common_dir.to_string_lossy()) {
            Ok(Some(project)) => project.project_id,
            _ => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
                let _ = store.upsert_project(&tether_core::Project {
                    project_id: info.project_id.clone(),
                    name: info.repo_name.clone(),
                    repo_root: Some(info.git_common_dir.to_string_lossy().into_owned()),
                    default_branch: info.default_branch.clone(),
                    created_at: now,
                });
                info.project_id
            }
        };

    let query = HeadSnapshotQuery {
        lineage: BranchLineage {
            project_id: Some(project_id),
            current_branch: git_state.branch.clone(),
            default_branch: info.default_branch,
            merged_ancestors: info.merged_ancestors,
        },
        current_worktree_path: Some(info.worktree_root.to_string_lossy().into_owned()),
        current_dirty_files: git_state.dirty_files.clone(),
        recent_turns_limit: DEFAULT_RECENT_TURNS_LIMIT,
        sessions_limit: DEFAULT_SESSIONS_LIMIT,
    };

    match store.load_head_snapshot(&query) {
        Ok(snapshot) => {
            let markdown = compile_head(&snapshot, &git_state, TokenBudget::default());
            encode_ok(id, &HeadResult { markdown })
        }
        Err(err) => RpcResponse::err(id, ErrorCode::Internal, err.to_string()),
    }
}

fn handle_link(ctx: &RpcContext, id: u64, params: LinkParams) -> RpcResponse {
    let Ok(mut store) = ctx.store.lock() else {
        return RpcResponse::err(id, ErrorCode::Internal, "store lock poisoned");
    };
    let mut project_id = params.project_id.clone();
    if let Some(wt_path) = params.worktree_path.as_deref()
        && let Ok(info) = inspect_worktree(Path::new(wt_path))
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let _ = store.upsert_project(&tether_core::Project {
            project_id: info.project_id.clone(),
            name: info.repo_name,
            repo_root: Some(info.git_common_dir.to_string_lossy().into_owned()),
            default_branch: info.default_branch,
            created_at: now,
        });
        project_id = info.project_id;
    }
    match store.link_session(&params.session_id, &project_id) {
        Ok(linked) => encode_ok(
            id,
            &LinkResult {
                session_id: params.session_id,
                project_id,
                linked,
            },
        ),
        Err(err) => RpcResponse::err(id, ErrorCode::Internal, err.to_string()),
    }
}

fn handle_list_sessions(ctx: &RpcContext, id: u64, params: ListSessionsParams) -> RpcResponse {
    let Ok(store) = ctx.store.lock() else {
        return RpcResponse::err(id, ErrorCode::Internal, "store lock poisoned");
    };
    let limit = params.limit.map_or(DEFAULT_SESSIONS_LIMIT, |n| n as usize);
    match store.list_sessions(params.unlinked_only, limit) {
        Ok(sessions) => encode_ok(id, &ListSessionsResult { sessions }),
        Err(err) => RpcResponse::err(id, ErrorCode::Internal, err.to_string()),
    }
}

fn handle_register_worktree(
    ctx: &RpcContext,
    id: u64,
    params: RegisterWorktreeParams,
) -> RpcResponse {
    let wt_path = PathBuf::from(&params.worktree_path);
    if !wt_path.is_dir() {
        return RpcResponse::err(
            id,
            ErrorCode::InvalidRequest,
            format!("worktree path does not exist: {}", params.worktree_path),
        );
    }
    let projections: Vec<ProjectionSpec> = params
        .projections
        .into_iter()
        .map(|p| ProjectionSpec {
            relative_path: p.relative_path,
            target: parse_projection_target(&p.target),
        })
        .collect();
    let count = projections.len();
    let cfg = WorktreeWatchConfig {
        worktree_path: wt_path,
        projections,
    };

    if let Some(pipeline) = &ctx.pipeline {
        if let Err(err) = pipeline.register_worktree(cfg.clone()) {
            return RpcResponse::err(id, ErrorCode::Internal, err.to_string());
        }
        if let Some(path) = &ctx.worktrees_path
            && let Err(err) = save_worktrees(path, &pipeline.worktrees())
        {
            tracing::warn!(path = %path.display(), error = %err, "failed to persist worktrees.json");
        }
        if let Err(err) = pipeline.refresh_worktree(&cfg) {
            return RpcResponse::err(id, ErrorCode::Internal, err.to_string());
        }
    }

    encode_ok(
        id,
        &RegisterWorktreeResult {
            registered: true,
            worktree_path: params.worktree_path,
            projections: count,
        },
    )
}

fn encode_ok<T: serde::Serialize>(id: u64, result: &T) -> RpcResponse {
    match RpcResponse::ok(id, result) {
        Ok(resp) => resp,
        Err(err) => RpcResponse::err(id, ErrorCode::Internal, err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    use tether_core::{Project, Role, Session, StatusParams, Turn};

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-daemon-uds-{prefix}-{}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&path)?;
            Ok(Self { path })
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn git(cwd: &Path, args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
        let output = Command::new("git")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .arg("-C")
            .arg(cwd)
            .env("GIT_AUTHOR_NAME", "Tether Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Tether Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .args(args)
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        Ok(())
    }

    async fn send_rpc(
        stream: &mut UnixStream,
        line: &str,
    ) -> Result<RpcResponse, Box<dyn std::error::Error>> {
        stream.write_all(line.as_bytes()).await?;
        stream.write_all(b"\n").await?;
        stream.flush().await?;

        let mut reader = BufReader::new(stream);
        let mut resp_line = String::new();
        reader.read_line(&mut resp_line).await?;
        Ok(decode_frame(&resp_line)?)
    }

    #[tokio::test]
    async fn bind_uds_enforces_0600_cleans_stale_socket_and_rejects_live_socket()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("bind")?;
        let sock = dir.path().join("tetherd.sock");

        // Create a stale socket by binding and immediately dropping it.
        {
            let _stale = std::os::unix::net::UnixListener::bind(&sock)?;
        }
        assert!(sock.exists());

        // Parallel tests spawn `git` subprocesses; wait briefly if a sibling `fork()`
        // transiently inherited the listener fd before `SOCK_CLOEXEC` closes it on `exec()`.
        for _ in 0..20 {
            if matches!(
                StdUnixStream::connect(&sock),
                Err(ref err) if err.kind() == io::ErrorKind::ConnectionRefused
            ) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        let listener = bind_uds_listener(&sock)?;
        let mode = fs::metadata(&sock)?.permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        // Binding a second time while the first listener is live must fail with SocketInUse.
        let second = bind_uds_listener(&sock);
        assert!(matches!(second, Err(UdsError::SocketInUse(_))));
        drop(listener);
        Ok(())
    }

    #[tokio::test]
    async fn uds_server_dispatches_all_five_rpc_methods_over_ndjson()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("rpc")?;
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo)?;
        git(&repo, &["init", "-b", "main"])?;
        fs::write(repo.join("README.md"), "tether\n")?;
        git(&repo, &["add", "README.md"])?;
        git(&repo, &["commit", "-m", "init"])?;

        let worktree = inspect_worktree(&repo)?;
        let mut store = Store::open(dir.path().join("tether.db"))?;
        store.upsert_project(&Project {
            project_id: worktree.project_id.clone(),
            name: worktree.repo_name.clone(),
            repo_root: Some(worktree.git_common_dir.to_string_lossy().into_owned()),
            default_branch: worktree.default_branch.clone(),
            created_at: 1_760_000_000,
        })?;
        store.ingest_turns_with_cursor(
            &Session {
                session_id: "sess-web".to_string(),
                project_id: None,
                surface: "chatgpt-web".to_string(),
                external_id: "web-1".to_string(),
                branch: None,
                worktree_path: None,
                title: Some("Architecture notes".to_string()),
                created_at: 1_760_000_010,
                updated_at: 1_760_000_020,
            },
            &[Turn {
                turn_id: None,
                session_id: "sess-web".to_string(),
                seq: 0,
                role: Role::User,
                content: "Design unix domain socket framing".to_string(),
                tool_name: None,
                tool_status: None,
                files_touched: vec![],
                timestamp: 1_760_000_015,
            }],
            None,
        )?;

        let sock = dir.path().join("tetherd.sock");
        let listener = bind_uds_listener(&sock)?;
        let ctx = Arc::new(RpcContext::new(Arc::new(Mutex::new(store))));
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let server = tokio::spawn(serve_uds(listener, ctx, shutdown_rx));

        let mut client = UnixStream::connect(&sock).await?;

        // 1. status
        let status_req = encode_frame(&RpcRequest {
            id: 1,
            call: RpcCall::Status(StatusParams {}),
        })?;
        let status_resp = send_rpc(&mut client, &status_req).await?;
        assert!(status_resp.ok);
        let status: StatusResult = serde_json::from_value(status_resp.result.ok_or("missing")?)?;
        assert_eq!(status.projects, 1);
        assert_eq!(status.sessions, 1);
        assert_eq!(status.turns, 1);

        // 2. link
        let link_req = encode_frame(&RpcRequest {
            id: 2,
            call: RpcCall::Link(LinkParams {
                session_id: "sess-web".to_string(),
                project_id: worktree.project_id.clone(),
                worktree_path: None,
            }),
        })?;
        let link_resp = send_rpc(&mut client, &link_req).await?;
        assert!(link_resp.ok);
        let link_res: LinkResult = serde_json::from_value(link_resp.result.ok_or("missing")?)?;
        assert!(link_res.linked);

        // 3. search (now visible in project scope!)
        let search_req = encode_frame(&RpcRequest {
            id: 3,
            call: RpcCall::Search(TetherSearchArgs {
                query: "unix domain socket".to_string(),
                project_path: Some(repo.to_string_lossy().into_owned()),
                branch: None,
                surface: None,
                limit: Some(5),
            }),
        })?;
        let search_resp = send_rpc(&mut client, &search_req).await?;
        assert!(search_resp.ok);
        let search_res: TetherSearchResult =
            serde_json::from_value(search_resp.result.ok_or("missing")?)?;
        assert_eq!(search_res.hits.len(), 1);
        assert_eq!(search_res.hits[0].session_id, "sess-web");

        // 4. get_turns
        let turns_req = encode_frame(&RpcRequest {
            id: 4,
            call: RpcCall::GetTurns(TetherGetTurnsArgs {
                session_id: "sess-web".to_string(),
                start_seq: Some(0),
                end_seq: Some(5),
                limit: Some(10),
            }),
        })?;
        let turns_resp = send_rpc(&mut client, &turns_req).await?;
        assert!(turns_resp.ok);
        let turns_res: tether_core::TetherGetTurnsResult =
            serde_json::from_value(turns_resp.result.ok_or("missing")?)?;
        assert_eq!(turns_res.turns.len(), 1);

        // 5. head
        let head_req = encode_frame(&RpcRequest {
            id: 5,
            call: RpcCall::Head(HeadParams {
                project_path: Some(repo.to_string_lossy().into_owned()),
                worktree_path: None,
                branch: None,
            }),
        })?;
        let head_resp = send_rpc(&mut client, &head_req).await?;
        assert!(head_resp.ok);
        let head_res: HeadResult = serde_json::from_value(head_resp.result.ok_or("missing")?)?;
        assert!(head_res.markdown.contains("Architecture notes"));
        assert!(head_res.markdown.contains("main"));

        // 6. invalid JSON yields structured InvalidRequest
        let bad_resp = send_rpc(&mut client, "{not-valid-json").await?;
        assert!(!bad_resp.ok);
        assert_eq!(
            bad_resp.error.as_ref().map(|e| e.code),
            Some(ErrorCode::InvalidRequest)
        );

        let _ = shutdown_tx.send(true);
        drop(client);
        server.await??;
        Ok(())
    }
}
