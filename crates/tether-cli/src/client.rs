//! Unix domain socket NDJSON RPC client for talking to `tetherd`.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::de::DeserializeOwned;
use tether_core::{
    CoreError, ErrorCode, HeadParams, HeadResult, LinkParams, LinkResult, RpcCall, RpcRequest,
    RpcResponse, StatusParams, StatusResult, TetherGetTurnsArgs, TetherGetTurnsResult,
    TetherSearchArgs, TetherSearchResult, decode_frame, encode_frame,
};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as AsyncBufReader};
use tokio::net::UnixStream as AsyncUnixStream;

/// Default read/write timeout for UDS RPC round-trips.
pub const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(5);

/// Hard upper bound on a single UDS NDJSON response frame (4 MiB).
const MAX_RESPONSE_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Errors returned while communicating with `tetherd` over the UDS RPC socket.
#[derive(Debug, Error)]
pub enum ClientError {
    #[error("tetherd is not available at {path}: {source}")]
    DaemonUnavailable { path: PathBuf, source: io::Error },
    #[error("UDS I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("RPC protocol error: {0}")]
    Protocol(#[from] CoreError),
    #[error("JSON decode error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("RPC error ({code:?}): {message}")]
    Rpc { code: ErrorCode, message: String },
    #[error("RPC response missing result payload")]
    MissingResult,
    #[error("RPC response id mismatch: expected {expected}, got {actual}")]
    ResponseIdMismatch { expected: u64, actual: u64 },
    #[error("RPC response frame exceeded {MAX_RESPONSE_LINE_BYTES} bytes")]
    FrameTooLarge,
}

impl ClientError {
    /// Returns `true` when the failure indicates `tetherd` is offline or unreachable.
    pub fn is_daemon_unavailable(&self) -> bool {
        matches!(self, Self::DaemonUnavailable { .. })
    }
}

/// Resolves the default UDS socket path (`$XDG_RUNTIME_DIR/tether/tetherd.sock` or `~/.tether/tetherd.sock`).
pub fn default_socket_path() -> Option<PathBuf> {
    let xdg_runtime = std::env::var("XDG_RUNTIME_DIR").ok();
    let home = std::env::var("HOME").ok();
    resolve_socket_path(xdg_runtime.as_deref(), home.as_deref())
}

/// Pure resolver for the default UDS socket path.
pub fn resolve_socket_path(xdg_runtime_dir: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    if let Some(runtime_dir) = xdg_runtime_dir
        && !runtime_dir.is_empty()
    {
        return Some(
            PathBuf::from(runtime_dir)
                .join("tether")
                .join("tetherd.sock"),
        );
    }
    let home = home.filter(|h| !h.is_empty())?;
    Some(PathBuf::from(home).join(".tether").join("tetherd.sock"))
}

/// Thin NDJSON RPC client communicating with `tetherd` over a Unix domain socket.
#[derive(Debug)]
pub struct DaemonClient {
    socket_path: PathBuf,
    next_id: AtomicU64,
    timeout: Duration,
}

impl DaemonClient {
    /// Creates a client targeting `socket_path` with [`DEFAULT_RPC_TIMEOUT`].
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
            next_id: AtomicU64::new(1),
            timeout: DEFAULT_RPC_TIMEOUT,
        }
    }

    /// Overrides the per-request I/O timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Returns the configured Unix domain socket path.
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Calls `status` synchronously over UDS.
    pub fn status(&self) -> Result<StatusResult, ClientError> {
        self.call_sync(RpcCall::Status(StatusParams::default()))
    }

    /// Calls `head` synchronously over UDS.
    pub fn head(&self, params: HeadParams) -> Result<HeadResult, ClientError> {
        self.call_sync(RpcCall::Head(params))
    }

    /// Calls `link` synchronously over UDS.
    pub fn link(&self, params: LinkParams) -> Result<LinkResult, ClientError> {
        self.call_sync(RpcCall::Link(params))
    }

    /// Calls `register_worktree` synchronously over UDS.
    pub fn register_worktree(
        &self,
        params: tether_core::RegisterWorktreeParams,
    ) -> Result<tether_core::RegisterWorktreeResult, ClientError> {
        self.call_sync(RpcCall::RegisterWorktree(params))
    }

    /// Calls `list_sessions` synchronously over UDS.
    pub fn list_sessions(
        &self,
        params: tether_core::ListSessionsParams,
    ) -> Result<tether_core::ListSessionsResult, ClientError> {
        self.call_sync(RpcCall::ListSessions(params))
    }

    /// Calls `search` synchronously over UDS.
    pub fn search(&self, args: TetherSearchArgs) -> Result<TetherSearchResult, ClientError> {
        self.call_sync(RpcCall::Search(args))
    }

    /// Calls `get_turns` synchronously over UDS.
    pub fn get_turns(&self, args: TetherGetTurnsArgs) -> Result<TetherGetTurnsResult, ClientError> {
        self.call_sync(RpcCall::GetTurns(args))
    }

    /// Calls `search` asynchronously over UDS (for the `rmcp` stdio server).
    pub async fn search_async(
        &self,
        args: TetherSearchArgs,
    ) -> Result<TetherSearchResult, ClientError> {
        self.call_async(RpcCall::Search(args)).await
    }

    /// Calls `get_turns` asynchronously over UDS (for the `rmcp` stdio server).
    pub async fn get_turns_async(
        &self,
        args: TetherGetTurnsArgs,
    ) -> Result<TetherGetTurnsResult, ClientError> {
        self.call_async(RpcCall::GetTurns(args)).await
    }

    /// Executes a single synchronous NDJSON RPC round-trip.
    pub fn call_sync<T: DeserializeOwned>(&self, call: RpcCall) -> Result<T, ClientError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let encoded = encode_frame(&RpcRequest { id, call })?;

        let mut stream = StdUnixStream::connect(&self.socket_path).map_err(|source| {
            ClientError::DaemonUnavailable {
                path: self.socket_path.clone(),
                source,
            }
        })?;
        stream.set_read_timeout(Some(self.timeout))?;
        stream.set_write_timeout(Some(self.timeout))?;

        stream.write_all(encoded.as_bytes())?;
        stream.write_all(b"\n")?;
        stream.flush()?;

        let mut reader = BufReader::new(stream);
        let line = read_bounded_line_sync(&mut reader, MAX_RESPONSE_LINE_BYTES)?;
        parse_rpc_result(id, &line)
    }

    /// Executes a single asynchronous NDJSON RPC round-trip.
    pub async fn call_async<T: DeserializeOwned>(&self, call: RpcCall) -> Result<T, ClientError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let encoded = encode_frame(&RpcRequest { id, call })?;

        let stream =
            tokio::time::timeout(self.timeout, AsyncUnixStream::connect(&self.socket_path))
                .await
                .map_err(|_| ClientError::DaemonUnavailable {
                    path: self.socket_path.clone(),
                    source: io::Error::new(io::ErrorKind::TimedOut, "connect timed out"),
                })?
                .map_err(|source| ClientError::DaemonUnavailable {
                    path: self.socket_path.clone(),
                    source,
                })?;

        let (read_half, mut write_half) = stream.into_split();
        tokio::time::timeout(self.timeout, async {
            write_half.write_all(encoded.as_bytes()).await?;
            write_half.write_all(b"\n").await?;
            write_half.flush().await
        })
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "write timed out"))??;

        let mut reader = AsyncBufReader::new(read_half);
        let line = tokio::time::timeout(
            self.timeout,
            read_bounded_line_async(&mut reader, MAX_RESPONSE_LINE_BYTES),
        )
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "read timed out"))??;

        parse_rpc_result(id, &line)
    }
}

fn parse_rpc_result<T: DeserializeOwned>(expected_id: u64, line: &str) -> Result<T, ClientError> {
    let response: RpcResponse = decode_frame(line)?;
    if response.id != expected_id {
        return Err(ClientError::ResponseIdMismatch {
            expected: expected_id,
            actual: response.id,
        });
    }
    if !response.ok {
        let (code, message) = match response.error {
            Some(err) => (err.code, err.message),
            None => (ErrorCode::Internal, "unknown daemon error".to_string()),
        };
        return Err(ClientError::Rpc { code, message });
    }
    let result = response.result.ok_or(ClientError::MissingResult)?;
    Ok(serde_json::from_value(result)?)
}

fn read_bounded_line_sync<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<String, ClientError> {
    let mut buf = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            break;
        }
        let newline_pos = available.iter().position(|byte| *byte == b'\n');
        let take = newline_pos.map_or(available.len(), |pos| pos + 1);
        if buf.len() + take > max_bytes {
            return Err(ClientError::FrameTooLarge);
        }
        buf.extend_from_slice(&available[..take]);
        reader.consume(take);
        if newline_pos.is_some() {
            break;
        }
    }
    String::from_utf8(buf)
        .map_err(|_| ClientError::Protocol(CoreError::InvalidFrame("non-UTF-8 response".into())))
}

async fn read_bounded_line_async<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<String, ClientError> {
    let mut buf = Vec::new();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            break;
        }
        let newline_pos = available.iter().position(|byte| *byte == b'\n');
        let take = newline_pos.map_or(available.len(), |pos| pos + 1);
        if buf.len() + take > max_bytes {
            return Err(ClientError::FrameTooLarge);
        }
        buf.extend_from_slice(&available[..take]);
        reader.consume(take);
        if newline_pos.is_some() {
            break;
        }
    }
    String::from_utf8(buf)
        .map_err(|_| ClientError::Protocol(CoreError::InvalidFrame("non-UTF-8 response".into())))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::net::UnixListener as StdUnixListener;
    use std::thread;

    use tether_core::{Role, TetherSearchHit, Turn};

    use super::*;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-cli-client-{prefix}-{}-{seq}",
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

    fn spawn_mock_server(
        socket_path: &Path,
        expected_calls: usize,
    ) -> Result<thread::JoinHandle<()>, Box<dyn std::error::Error>> {
        let listener = StdUnixListener::bind(socket_path)?;
        Ok(thread::spawn(move || {
            for _ in 0..expected_calls {
                let Ok((stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line.is_empty() {
                    continue;
                }
                let response = match decode_frame::<RpcRequest>(&line) {
                    Ok(req) => match req.call {
                        RpcCall::Status(_) => RpcResponse::ok(
                            req.id,
                            &StatusResult {
                                version: "0.1.0".to_string(),
                                uptime_secs: 42,
                                projects: 2,
                                sessions: 5,
                                turns: 120,
                            },
                        )
                        .unwrap_or_else(|e| {
                            RpcResponse::err(req.id, ErrorCode::Internal, e.to_string())
                        }),
                        RpcCall::Head(_) => RpcResponse::ok(
                            req.id,
                            &HeadResult {
                                markdown: "# Tether HEAD\n".to_string(),
                            },
                        )
                        .unwrap_or_else(|e| {
                            RpcResponse::err(req.id, ErrorCode::Internal, e.to_string())
                        }),
                        RpcCall::Link(params) => RpcResponse::ok(
                            req.id,
                            &LinkResult {
                                session_id: params.session_id,
                                project_id: params.project_id,
                                linked: true,
                            },
                        )
                        .unwrap_or_else(|e| {
                            RpcResponse::err(req.id, ErrorCode::Internal, e.to_string())
                        }),
                        RpcCall::Search(args) => {
                            if args.query == "trigger-error" {
                                RpcResponse::err(req.id, ErrorCode::NotFound, "no matching index")
                            } else {
                                RpcResponse::ok(
                                    req.id,
                                    &TetherSearchResult {
                                        hits: vec![TetherSearchHit {
                                            session_id: "sess-1".to_string(),
                                            seq: 0,
                                            surface: "claude-code".to_string(),
                                            branch: Some("main".to_string()),
                                            timestamp: 1_760_000_000,
                                            snippet: "mock hit".to_string(),
                                            score: -1.5,
                                        }],
                                    },
                                )
                                .unwrap_or_else(|e| {
                                    RpcResponse::err(req.id, ErrorCode::Internal, e.to_string())
                                })
                            }
                        }
                        RpcCall::GetTurns(args) => RpcResponse::ok(
                            req.id,
                            &TetherGetTurnsResult {
                                session_id: args.session_id.clone(),
                                turns: vec![Turn {
                                    turn_id: Some(1),
                                    session_id: args.session_id,
                                    seq: 0,
                                    role: Role::User,
                                    content: "hello".to_string(),
                                    tool_name: None,
                                    tool_status: None,
                                    files_touched: vec![],
                                    timestamp: 1_760_000_000,
                                }],
                                truncated: false,
                            },
                        )
                        .unwrap_or_else(|e| {
                            RpcResponse::err(req.id, ErrorCode::Internal, e.to_string())
                        }),
                        RpcCall::RegisterWorktree(params) => RpcResponse::ok(
                            req.id,
                            &tether_core::RegisterWorktreeResult {
                                registered: true,
                                worktree_path: params.worktree_path,
                                projections: params.projections.len(),
                            },
                        )
                        .unwrap_or_else(|e| {
                            RpcResponse::err(req.id, ErrorCode::Internal, e.to_string())
                        }),
                        RpcCall::ListSessions(_) => RpcResponse::ok(
                            req.id,
                            &tether_core::ListSessionsResult {
                                sessions: Vec::new(),
                            },
                        )
                        .unwrap_or_else(|e| {
                            RpcResponse::err(req.id, ErrorCode::Internal, e.to_string())
                        }),
                    },
                    Err(err) => RpcResponse::err(0, ErrorCode::InvalidRequest, err.to_string()),
                };

                if let Ok(encoded) = encode_frame(&response) {
                    let mut stream = reader.into_inner();
                    let _ = stream.write_all(encoded.as_bytes());
                    let _ = stream.write_all(b"\n");
                    let _ = stream.flush();
                }
            }
        }))
    }

    #[test]
    fn resolve_socket_path_prefers_xdg_runtime_and_falls_back_to_home() {
        assert_eq!(
            resolve_socket_path(Some("/run/user/1000"), Some("/workspace/acct")),
            Some(PathBuf::from("/run/user/1000/tether/tetherd.sock"))
        );
        assert_eq!(
            resolve_socket_path(Some(""), Some("/workspace/acct")),
            Some(PathBuf::from("/workspace/acct/.tether/tetherd.sock"))
        );
        assert_eq!(resolve_socket_path(None, None), None);
    }

    #[test]
    fn sync_client_round_trips_all_rpc_methods_and_propagates_rpc_errors()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("sync")?;
        let sock = dir.path().join("tetherd.sock");
        let server = spawn_mock_server(&sock, 6)?;
        let client = DaemonClient::new(&sock);

        let status = client.status()?;
        assert_eq!(status.projects, 2);
        assert_eq!(status.sessions, 5);
        assert_eq!(status.turns, 120);

        let head = client.head(HeadParams {
            project_path: Some("/workspace/repo".to_string()),
            worktree_path: None,
            branch: None,
        })?;
        assert_eq!(head.markdown, "# Tether HEAD\n");

        let link = client.link(LinkParams {
            session_id: "sess-1".to_string(),
            project_id: "proj-1".to_string(),
            worktree_path: None,
        })?;
        assert!(link.linked);

        let search = client.search(TetherSearchArgs {
            query: "mock".to_string(),
            project_path: None,
            branch: None,
            surface: None,
            limit: Some(5),
        })?;
        assert_eq!(search.hits.len(), 1);
        assert_eq!(search.hits[0].session_id, "sess-1");

        let turns = client.get_turns(TetherGetTurnsArgs {
            session_id: "sess-1".to_string(),
            start_seq: Some(0),
            end_seq: Some(5),
            limit: Some(10),
        })?;
        assert_eq!(turns.turns.len(), 1);

        let rpc_err = client.search(TetherSearchArgs {
            query: "trigger-error".to_string(),
            project_path: None,
            branch: None,
            surface: None,
            limit: None,
        });
        assert!(matches!(
            rpc_err,
            Err(ClientError::Rpc {
                code: ErrorCode::NotFound,
                ..
            })
        ));

        server.join().map_err(|_| "mock server panicked")?;
        Ok(())
    }

    #[tokio::test]
    async fn async_client_round_trips_search_and_get_turns()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("async")?;
        let sock = dir.path().join("tetherd.sock");
        let server = spawn_mock_server(&sock, 2)?;
        let client = DaemonClient::new(&sock);

        let search = client
            .search_async(TetherSearchArgs {
                query: "mock".to_string(),
                project_path: None,
                branch: None,
                surface: None,
                limit: Some(5),
            })
            .await?;
        assert_eq!(search.hits.len(), 1);

        let turns = client
            .get_turns_async(TetherGetTurnsArgs {
                session_id: "sess-1".to_string(),
                start_seq: None,
                end_seq: None,
                limit: None,
            })
            .await?;
        assert_eq!(turns.turns.len(), 1);

        server.join().map_err(|_| "mock server panicked")?;
        Ok(())
    }

    #[tokio::test]
    async fn offline_daemon_returns_daemon_unavailable_error()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("offline")?;
        let missing_sock = dir.path().join("missing.sock");
        let client = DaemonClient::new(&missing_sock);

        let sync_err = client.status().err().ok_or("expected offline error")?;
        assert!(sync_err.is_daemon_unavailable());

        let async_err = client
            .search_async(TetherSearchArgs {
                query: "hello".to_string(),
                project_path: None,
                branch: None,
                surface: None,
                limit: None,
            })
            .await
            .err()
            .ok_or("expected offline error")?;
        assert!(async_err.is_daemon_unavailable());
        Ok(())
    }
}
