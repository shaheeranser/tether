//! Stateless read-only MCP stdio server (`tether mcp`) exposing `tether_search` and `tether_get_turns`.

use std::borrow::Cow;
use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResult, Content, ErrorCode as McpErrorCode, ErrorData,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerInfo, Tool,
    ToolAnnotations,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ServerHandler, ServiceExt};
use schemars::JsonSchema;
use serde_json::Value;
use tether_core::{MCP_TOOL_GET_TURNS, MCP_TOOL_SEARCH, TetherGetTurnsArgs, TetherSearchArgs};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::client::{ClientError, DaemonClient};

/// Errors returned while running the `tether mcp` stdio transport loop.
#[derive(Debug, Error)]
pub enum McpServerError {
    #[error("MCP server initialization failed: {0}")]
    Initialize(String),
    #[error("MCP server task failed: {0}")]
    Join(String),
}

/// Read-only MCP `ServerHandler` forwarding lookups over UDS to `tetherd`.
#[derive(Clone)]
pub struct TetherMcpServer {
    client: Arc<DaemonClient>,
}

impl TetherMcpServer {
    /// Creates a new read-only MCP server backed by `client`.
    pub fn new(client: DaemonClient) -> Self {
        Self {
            client: Arc::new(client),
        }
    }

    /// Serves the MCP server over process `stdin`/`stdout` until EOF.
    pub async fn serve_stdio(self) -> Result<(), McpServerError> {
        self.serve_transport(rmcp::transport::stdio()).await
    }

    /// Serves the MCP server over any async byte transport (used by stdio protocol tests).
    pub async fn serve_io<R, W>(self, reader: R, writer: W) -> Result<(), McpServerError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        self.serve_transport((reader, writer)).await
    }

    async fn serve_transport<T, E, A>(self, transport: T) -> Result<(), McpServerError>
    where
        T: rmcp::transport::IntoTransport<RoleServer, E, A>,
        E: std::error::Error + Send + Sync + 'static,
        A: 'static,
    {
        let service = self
            .serve(transport)
            .await
            .map_err(|err| McpServerError::Initialize(err.to_string()))?;
        service
            .waiting()
            .await
            .map_err(|err| McpServerError::Join(err.to_string()))?;
        Ok(())
    }

    /// Returns the exact read-only tool catalog advertised by `tether mcp`.
    pub fn tool_definitions() -> Vec<Tool> {
        let read_only = ToolAnnotations::new()
            .read_only(true)
            .destructive(false)
            .idempotent(true)
            .open_world(false);

        let search_tool = Tool::new(
            Cow::Borrowed(MCP_TOOL_SEARCH),
            Cow::Borrowed(
                "Search indexed local and linked web/desktop conversation turns using BM25 full-text search with branch-lineage filtering.",
            ),
            schema_object::<TetherSearchArgs>(),
        )
        .annotate(read_only.clone());

        let get_turns_tool = Tool::new(
            Cow::Borrowed(MCP_TOOL_GET_TURNS),
            Cow::Borrowed(
                "Fetch bounded, ordered turns for a specific session ID obtained from .tether/HEAD.md or tether_search.",
            ),
            schema_object::<TetherGetTurnsArgs>(),
        )
        .annotate(read_only);

        vec![search_tool, get_turns_tool]
    }
}

impl ServerHandler for TetherMcpServer {
    fn get_info(&self) -> ServerInfo {
        let mut info = ServerInfo::default();
        info.server_info.name = "tether".to_string();
        info.server_info.version = env!("CARGO_PKG_VERSION").to_string();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info.instructions = Some(
            "Read-only lookup interface for Tether project context. Use tether_search and tether_get_turns to retrieve historical sessions; capture happens passively via tetherd."
                .to_string(),
        );
        info
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + Send + '_ {
        std::future::ready(Ok(ListToolsResult {
            tools: Self::tool_definitions(),
            next_cursor: None,
            meta: None,
        }))
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResult, ErrorData>> + Send + '_ {
        let client = Arc::clone(&self.client);
        async move {
            let args_value = Value::Object(request.arguments.unwrap_or_default());
            match request.name.as_ref() {
                MCP_TOOL_SEARCH => {
                    let args: TetherSearchArgs =
                        serde_json::from_value(args_value).map_err(|err| {
                            ErrorData::new(
                                McpErrorCode::INVALID_PARAMS,
                                format!("invalid tether_search arguments: {err}"),
                                None,
                            )
                        })?;
                    match client.search_async(args).await {
                        Ok(result) => json_tool_success(&result),
                        Err(err) => Ok(daemon_tool_error(&err)),
                    }
                }
                MCP_TOOL_GET_TURNS => {
                    let args: TetherGetTurnsArgs =
                        serde_json::from_value(args_value).map_err(|err| {
                            ErrorData::new(
                                McpErrorCode::INVALID_PARAMS,
                                format!("invalid tether_get_turns arguments: {err}"),
                                None,
                            )
                        })?;
                    match client.get_turns_async(args).await {
                        Ok(result) => json_tool_success(&result),
                        Err(err) => Ok(daemon_tool_error(&err)),
                    }
                }
                unknown => Err(ErrorData::new(
                    McpErrorCode::METHOD_NOT_FOUND,
                    format!("unknown or unsupported tool '{unknown}' (tether mcp is read-only)"),
                    None,
                )),
            }
        }
    }
}

fn schema_object<T: JsonSchema>() -> Arc<JsonObject> {
    let schema = schemars::schema_for!(T);
    let map = serde_json::to_value(schema)
        .ok()
        .and_then(|value| match value {
            Value::Object(obj) => Some(obj),
            _ => None,
        })
        .unwrap_or_default();
    Arc::new(map)
}

fn json_tool_success<T: serde::Serialize>(payload: &T) -> Result<CallToolResult, ErrorData> {
    let rendered = serde_json::to_string_pretty(payload).map_err(|err| {
        ErrorData::new(
            McpErrorCode::INTERNAL_ERROR,
            format!("failed to serialize tool response: {err}"),
            None,
        )
    })?;
    Ok(CallToolResult::success(vec![Content::text(rendered)]))
}

fn daemon_tool_error(err: &ClientError) -> CallToolResult {
    let message = if err.is_daemon_unavailable() {
        format!("tetherd is not running ({err}). Start `tetherd` to query indexed project context.")
    } else {
        format!("tetherd lookup failed: {err}")
    };
    tracing::warn!(error = %err, "mcp tool call failed");
    CallToolResult::error(vec![Content::text(message)])
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    use serde_json::json;
    use tether_core::{
        Role, RpcCall, RpcRequest, RpcResponse, TetherGetTurnsResult, TetherSearchHit,
        TetherSearchResult, Turn, decode_frame, encode_frame,
    };
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as AsyncBufReader};

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-cli-mcp-{prefix}-{}-{seq}",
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

    #[tokio::test]
    async fn stdio_mcp_protocol_exposes_only_read_only_tools_and_preserves_stdout_purity()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("stdio")?;
        let sock = dir.path().join("tetherd.sock");
        let listener = UnixListener::bind(&sock)?;

        let daemon = thread::spawn(move || {
            for _ in 0..2 {
                let Ok((stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok()
                    && let Ok(req) = decode_frame::<RpcRequest>(&line)
                {
                    let resp = match req.call {
                        RpcCall::Search(_) => RpcResponse::ok(
                            req.id,
                            &TetherSearchResult {
                                hits: vec![TetherSearchHit {
                                    session_id: "sess-42".to_string(),
                                    seq: 1,
                                    surface: "claude-code".to_string(),
                                    branch: Some("main".to_string()),
                                    timestamp: 1_760_000_000,
                                    snippet: "mcp stdio purity test".to_string(),
                                    score: -2.0,
                                }],
                            },
                        ),
                        RpcCall::GetTurns(args) => RpcResponse::ok(
                            req.id,
                            &TetherGetTurnsResult {
                                session_id: args.session_id.clone(),
                                turns: vec![Turn {
                                    turn_id: Some(1),
                                    session_id: args.session_id,
                                    seq: 1,
                                    role: Role::Assistant,
                                    content: "verified read-only mcp".to_string(),
                                    tool_name: None,
                                    tool_status: None,
                                    files_touched: vec![],
                                    timestamp: 1_760_000_001,
                                }],
                                truncated: false,
                            },
                        ),
                        _ => continue,
                    };
                    if let Ok(resp) = resp
                        && let Ok(encoded) = encode_frame(&resp)
                    {
                        let mut stream = reader.into_inner();
                        let _ = stream.write_all(encoded.as_bytes());
                        let _ = stream.write_all(b"\n");
                        let _ = stream.flush();
                    }
                }
            }
        });

        let (mut client_to_server, server_stdin) = tokio::io::duplex(64 * 1024);
        let (server_stdout, client_from_server) = tokio::io::duplex(64 * 1024);

        let server = TetherMcpServer::new(DaemonClient::new(&sock));
        let server_task = tokio::spawn(server.serve_io(server_stdin, server_stdout));
        let mut reader = AsyncBufReader::new(client_from_server);

        async fn send_and_recv<W: AsyncWriteExt + Unpin, R: AsyncBufReadExt + Unpin>(
            writer: &mut W,
            reader: &mut R,
            msg: &Value,
        ) -> Result<Value, Box<dyn std::error::Error>> {
            let line = serde_json::to_string(msg)?;
            writer.write_all(line.as_bytes()).await?;
            writer.write_all(b"\n").await?;
            writer.flush().await?;

            let mut resp_line = String::new();
            let read = reader.read_line(&mut resp_line).await?;
            assert!(read > 0, "expected JSON-RPC response on stdout");
            // Stdout purity: every single line emitted must be a valid JSON-RPC object.
            let parsed: Value = serde_json::from_str(resp_line.trim())?;
            assert_eq!(parsed["jsonrpc"], "2.0");
            Ok(parsed)
        }

        // 1. initialize
        let init_resp = send_and_recv(
            &mut client_to_server,
            &mut reader,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": { "name": "test-client", "version": "0.1.0" }
                }
            }),
        )
        .await?;
        assert_eq!(init_resp["id"], 1);
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "tether");

        // Send notifications/initialized
        let notif = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }))?;
        client_to_server.write_all(notif.as_bytes()).await?;
        client_to_server.write_all(b"\n").await?;
        client_to_server.flush().await?;

        // 2. tools/list — must contain ONLY tether_search and tether_get_turns.
        let list_resp = send_and_recv(
            &mut client_to_server,
            &mut reader,
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/list",
                "params": {}
            }),
        )
        .await?;
        let tools = list_resp["result"]["tools"]
            .as_array()
            .ok_or("missing tools array")?;
        let tool_names: Vec<&str> = tools
            .iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str))
            .collect();
        assert_eq!(tool_names, vec![MCP_TOOL_SEARCH, MCP_TOOL_GET_TURNS]);

        // 3. tools/call tether_search
        let search_resp = send_and_recv(
            &mut client_to_server,
            &mut reader,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "tether_search",
                    "arguments": { "query": "purity", "limit": 5 }
                }
            }),
        )
        .await?;
        assert_ne!(search_resp["result"]["isError"], json!(true));
        let search_text = search_resp["result"]["content"][0]["text"]
            .as_str()
            .ok_or("missing search text")?;
        assert!(search_text.contains("sess-42"));

        // 4. tools/call tether_get_turns
        let turns_resp = send_and_recv(
            &mut client_to_server,
            &mut reader,
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "tether_get_turns",
                    "arguments": { "session_id": "sess-42", "start_seq": 0, "limit": 10 }
                }
            }),
        )
        .await?;
        assert_ne!(turns_resp["result"]["isError"], json!(true));
        let turns_text = turns_resp["result"]["content"][0]["text"]
            .as_str()
            .ok_or("missing turns text")?;
        assert!(turns_text.contains("verified read-only mcp"));

        drop(client_to_server);
        server_task.await??;
        daemon.join().map_err(|_| "daemon thread panicked")?;
        Ok(())
    }

    #[tokio::test]
    async fn offline_daemon_returns_structured_mcp_tool_error_without_crashing()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("offline")?;
        let missing_sock = dir.path().join("offline.sock");

        let (mut client_to_server, server_stdin) = tokio::io::duplex(64 * 1024);
        let (server_stdout, client_from_server) = tokio::io::duplex(64 * 1024);

        let server = TetherMcpServer::new(DaemonClient::new(&missing_sock));
        let server_task = tokio::spawn(server.serve_io(server_stdin, server_stdout));
        let mut reader = AsyncBufReader::new(client_from_server);

        let init = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "test-client", "version": "0.1.0" }
            }
        }))?;
        client_to_server.write_all(init.as_bytes()).await?;
        client_to_server.write_all(b"\n").await?;
        client_to_server.flush().await?;
        let mut line = String::new();
        reader.read_line(&mut line).await?;

        let notif = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }))?;
        client_to_server.write_all(notif.as_bytes()).await?;
        client_to_server.write_all(b"\n").await?;

        let call = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "tether_search",
                "arguments": { "query": "anything" }
            }
        }))?;
        client_to_server.write_all(call.as_bytes()).await?;
        client_to_server.write_all(b"\n").await?;
        client_to_server.flush().await?;

        line.clear();
        reader.read_line(&mut line).await?;
        let parsed: Value = serde_json::from_str(line.trim())?;
        assert_eq!(parsed["result"]["isError"], json!(true));
        let msg = parsed["result"]["content"][0]["text"]
            .as_str()
            .ok_or("missing error text")?;
        assert!(msg.contains("tetherd is not running"));

        drop(client_to_server);
        server_task.await??;
        Ok(())
    }
}
