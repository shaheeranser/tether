//! Localhost-only (`127.0.0.1`) `axum` HTTP server for `POST /ingest` and `GET /health`.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tether_core::Session;
use tether_parsers::http_ingest::{MAX_INGEST_PAYLOAD_BYTES, parse_ingest_payload};
use tether_store::Store;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};

use crate::git::inspect_worktree;

/// Allowed browser-extension `Origin` prefixes per `OD-06`.
const ALLOWED_ORIGIN_PREFIXES: &[&str] = &[
    "chrome-extension://",
    "moz-extension://",
    "safari-web-extension://",
    "extension://",
];

/// Shared state for the localhost HTTP ingest server.
#[derive(Clone)]
pub struct HttpState {
    pub store: Arc<Mutex<Store>>,
    pub bearer_token: Arc<String>,
    pub version: String,
    pub ingest_notify: Option<mpsc::Sender<()>>,
}

impl HttpState {
    /// Creates HTTP server state with an optional bounded notification sender.
    pub fn new(
        store: Arc<Mutex<Store>>,
        bearer_token: String,
        ingest_notify: Option<mpsc::Sender<()>>,
    ) -> Self {
        Self {
            store,
            bearer_token: Arc::new(bearer_token),
            version: env!("CARGO_PKG_VERSION").to_string(),
            ingest_notify,
        }
    }
}

/// Minimal readiness payload returned by `GET /health` without leaking local data (`M04-R6`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

/// Summary returned by `POST /ingest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestResponse {
    pub session_id: String,
    pub turns_written: usize,
}

/// Structured HTTP error body returned for auth, origin, or validation failures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpErrorBody {
    pub error: String,
}

/// Builds the `axum` router enforcing body size limits, bearer auth, and `Origin` checks.
pub fn build_router(state: HttpState) -> Router {
    Router::new()
        .route("/health", get(handle_health))
        .route("/ingest", post(handle_ingest))
        .layer(DefaultBodyLimit::max(MAX_INGEST_PAYLOAD_BYTES))
        .with_state(state)
}

/// Binds a TCP listener strictly to `127.0.0.1:<port>` (`OD-06`).
pub async fn bind_http_listener(port: u16) -> io::Result<TcpListener> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpListener::bind(addr).await
}

/// Serves the HTTP router until `shutdown` signals `true`.
pub async fn serve_http(
    listener: TcpListener,
    router: Router,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            while !*shutdown.borrow() {
                if shutdown.changed().await.is_err() {
                    break;
                }
            }
        })
        .await
}

async fn handle_health(State(state): State<HttpState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        version: state.version,
    })
}

async fn handle_ingest(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<IngestResponse>, (StatusCode, Json<HttpErrorBody>)> {
    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin_str = origin.to_str().unwrap_or("");
        if !is_allowed_origin(origin_str) {
            return Err(http_error(
                StatusCode::FORBIDDEN,
                "disallowed Origin header; only local browser extensions are permitted",
            ));
        }
    }

    let provided_token = headers
        .get(header::AUTHORIZATION)
        .and_then(|val| val.to_str().ok())
        .and_then(|val| val.strip_prefix("Bearer "));

    match provided_token {
        Some(token) if constant_time_eq(token.as_bytes(), state.bearer_token.as_bytes()) => {}
        _ => {
            return Err(http_error(
                StatusCode::UNAUTHORIZED,
                "missing or invalid bearer token",
            ));
        }
    }

    let batch = parse_ingest_payload(&body)
        .map_err(|err| http_error(StatusCode::BAD_REQUEST, &err.to_string()))?;

    let external_id = batch
        .session_meta
        .external_id
        .clone()
        .ok_or_else(|| http_error(StatusCode::BAD_REQUEST, "missing external_id"))?;
    let now = unix_now_secs();
    let created_at = batch.session_meta.created_at.unwrap_or(now);
    let updated_at = batch.session_meta.updated_at.unwrap_or(created_at);

    let summary = {
        let mut store = state
            .store
            .lock()
            .map_err(|_| http_error(StatusCode::INTERNAL_SERVER_ERROR, "store lock poisoned"))?;

        let project_id = batch
            .session_meta
            .worktree_path
            .as_deref()
            .and_then(|wt| inspect_worktree(Path::new(wt)).ok())
            .and_then(|info| {
                store
                    .find_project_by_git_common_dir(&info.git_common_dir.to_string_lossy())
                    .ok()
                    .flatten()
                    .map(|project| project.project_id)
            });

        let session = Session {
            session_id: format!("{}:{external_id}", batch.session_meta.surface),
            project_id,
            surface: batch.session_meta.surface,
            external_id,
            branch: batch.session_meta.branch,
            worktree_path: batch.session_meta.worktree_path,
            title: batch.session_meta.title,
            created_at,
            updated_at,
        };

        store
            .ingest_turns_with_cursor(&session, &batch.turns, None)
            .map_err(|err| http_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()))?
    };

    if let Some(tx) = &state.ingest_notify {
        let _ = tx.try_send(());
    }

    Ok(Json(IngestResponse {
        session_id: summary.session_id,
        turns_written: summary.turns_written,
    }))
}

fn is_allowed_origin(origin: &str) -> bool {
    ALLOWED_ORIGIN_PREFIXES
        .iter()
        .any(|prefix| origin.starts_with(prefix))
}

/// Constant-time byte slice equality to prevent timing side channels on bearer tokens.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&lhs, &rhs) in a.iter().zip(b.iter()) {
        diff |= lhs ^ rhs;
    }
    diff == 0
}

fn http_error(status: StatusCode, message: &str) -> (StatusCode, Json<HttpErrorBody>) {
    (
        status,
        Json(HttpErrorBody {
            error: message.to_string(),
        }),
    )
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-daemon-http-{prefix}-{}-{seq}",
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

    async fn send_raw_http(
        addr: SocketAddr,
        request: &[u8],
    ) -> Result<(u16, String), Box<dyn std::error::Error>> {
        let mut stream = TcpStream::connect(addr).await?;
        // Hyper may immediately reply with 413 and close the connection before a >4 MiB
        // request finishes writing, so tolerate BrokenPipe/ConnectionReset on the write side.
        if let Err(err) = stream.write_all(request).await
            && !matches!(
                err.kind(),
                io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
            )
        {
            return Err(err.into());
        }
        let _ = stream.flush().await;

        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await?;
        let text = String::from_utf8_lossy(&raw).into_owned();
        let status_line = text.lines().next().ok_or("missing HTTP status line")?;
        let status_code: u16 = status_line
            .split_whitespace()
            .nth(1)
            .ok_or("missing status code")?
            .parse()?;
        let body = text
            .split_once("\r\n\r\n")
            .map_or_else(String::new, |(_, b)| b.to_string());
        Ok((status_code, body))
    }

    #[tokio::test]
    async fn http_router_enforces_health_auth_origin_size_limit_and_idempotency()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("router")?;
        let store = Arc::new(Mutex::new(Store::open(dir.path().join("tether.db"))?));
        let token = "0123456789abcdef0123456789abcdef".to_string();
        let state = HttpState::new(Arc::clone(&store), token.clone(), None);

        let listener = bind_http_listener(0).await?;
        let addr = listener.local_addr()?;
        assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let server = tokio::spawn(serve_http(listener, build_router(state), shutdown_rx));

        // 1. GET /health returns status + version without leaking any local data.
        let (code, body) = send_raw_http(
            addr,
            b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await?;
        assert_eq!(code, 200);
        let health: HealthResponse = serde_json::from_str(&body)?;
        assert_eq!(health.status, "ok");
        assert!(!health.version.is_empty());

        let valid_payload = r#"{
            "surface": "chatgpt-web",
            "external_id": "conv-99",
            "title": "HTTP ingest test",
            "turns": [
                {"role": "user", "content": "Hello from browser bridge", "timestamp": 1797498000}
            ]
        }"#;

        // 2. Missing Authorization -> 401
        let req_no_auth = format!(
            "POST /ingest HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            valid_payload.len(),
            valid_payload
        );
        let (code, _) = send_raw_http(addr, req_no_auth.as_bytes()).await?;
        assert_eq!(code, 401);

        // 3. Disallowed web Origin -> 403
        let req_bad_origin = format!(
            "POST /ingest HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            valid_payload.len(),
            valid_payload
        );
        let (code, _) = send_raw_http(addr, req_bad_origin.as_bytes()).await?;
        assert_eq!(code, 403);

        // 4. Valid bearer token + extension Origin -> 200 and idempotent on replay
        let req_valid = format!(
            "POST /ingest HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://tetherbridge\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            valid_payload.len(),
            valid_payload
        );
        let (code, body) = send_raw_http(addr, req_valid.as_bytes()).await?;
        assert_eq!(code, 200);
        let first: IngestResponse = serde_json::from_str(&body)?;
        assert_eq!(first.turns_written, 1);

        let (code, body) = send_raw_http(addr, req_valid.as_bytes()).await?;
        assert_eq!(code, 200);
        let second: IngestResponse = serde_json::from_str(&body)?;
        assert_eq!(second.session_id, first.session_id);
        assert_eq!(second.turns_written, 0);

        // 5. Malformed JSON -> 400
        let bad_json = "{not json";
        let req_bad_json = format!(
            "POST /ingest HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            bad_json.len(),
            bad_json
        );
        let (code, _) = send_raw_http(addr, req_bad_json.as_bytes()).await?;
        assert_eq!(code, 400);

        // 6. Oversized body (> 4 MiB) -> 413
        let oversized = vec![b'a'; MAX_INGEST_PAYLOAD_BYTES + 16];
        let mut req_oversized = format!(
            "POST /ingest HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            oversized.len()
        )
        .into_bytes();
        req_oversized.extend_from_slice(&oversized);
        let (code, _) = send_raw_http(addr, &req_oversized).await?;
        assert_eq!(code, 413);

        let _ = shutdown_tx.send(true);
        server.await??;
        Ok(())
    }
}
