//! Unix domain socket NDJSON RPC request, response, and error frame definitions.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoreError;
use crate::mcp::{TetherGetTurnsArgs, TetherSearchArgs};

/// Supported UDS RPC methods between `tether` CLI and `tetherd`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RpcMethod {
    Search,
    GetTurns,
    Head,
    Status,
    Link,
    RegisterWorktree,
    ListSessions,
}

/// Parameters for the `head` RPC method.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// Result payload for the `head` RPC method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadResult {
    pub markdown: String,
}

/// Parameters for the `status` RPC method.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusParams {}

/// Result payload for the `status` RPC method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusResult {
    pub version: String,
    pub uptime_secs: u64,
    pub projects: u64,
    pub sessions: u64,
    pub turns: u64,
}

/// Parameters for the `link` RPC method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkParams {
    pub session_id: String,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
}

/// Rule-projection file registration persisted by `tetherd` for a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectionRegistration {
    pub relative_path: String,
    pub target: String,
}

/// Parameters for the `register_worktree` RPC method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterWorktreeParams {
    pub worktree_path: String,
    #[serde(default)]
    pub projections: Vec<ProjectionRegistration>,
}

/// Result payload for the `register_worktree` RPC method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterWorktreeResult {
    pub registered: bool,
    pub worktree_path: String,
    pub projections: usize,
}

/// Result payload for the `link` RPC method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkResult {
    pub session_id: String,
    pub project_id: String,
    pub linked: bool,
}

/// Parameters for the `list_sessions` RPC method.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSessionsParams {
    #[serde(default)]
    pub unlinked_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Result payload for the `list_sessions` RPC method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSessionsResult {
    pub sessions: Vec<crate::model::SessionSummary>,
}

/// Typed method + parameter payload flattened into an `RpcRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum RpcCall {
    Search(TetherSearchArgs),
    GetTurns(TetherGetTurnsArgs),
    Head(HeadParams),
    Status(StatusParams),
    Link(LinkParams),
    RegisterWorktree(RegisterWorktreeParams),
    ListSessions(ListSessionsParams),
}

impl RpcCall {
    /// Returns the wire method identifier for this call.
    pub const fn method(&self) -> RpcMethod {
        match self {
            Self::Search(_) => RpcMethod::Search,
            Self::GetTurns(_) => RpcMethod::GetTurns,
            Self::Head(_) => RpcMethod::Head,
            Self::Status(_) => RpcMethod::Status,
            Self::Link(_) => RpcMethod::Link,
            Self::RegisterWorktree(_) => RpcMethod::RegisterWorktree,
            Self::ListSessions(_) => RpcMethod::ListSessions,
        }
    }
}

/// Single-line NDJSON RPC request envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcRequest {
    pub id: u64,
    #[serde(flatten)]
    pub call: RpcCall,
}

/// Machine-readable error codes returned over UDS RPC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidRequest,
    NotFound,
    Busy,
    Internal,
}

/// Structured error payload returned when `RpcResponse.ok` is `false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: ErrorCode,
    pub message: String,
}

/// Single-line NDJSON RPC response envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcResponse {
    pub id: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl RpcResponse {
    /// Builds a successful RPC response by serializing `result` into JSON.
    pub fn ok<T: Serialize>(id: u64, result: &T) -> Result<Self, CoreError> {
        Ok(Self {
            id,
            ok: true,
            result: Some(serde_json::to_value(result)?),
            error: None,
        })
    }

    /// Builds a failed RPC response carrying a structured `RpcError`.
    pub fn err(id: u64, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            id,
            ok: false,
            result: None,
            error: Some(RpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

/// Serializes any RPC frame into a single JSON line without embedded newlines.
pub fn encode_frame<T: Serialize>(frame: &T) -> Result<String, CoreError> {
    let encoded = serde_json::to_string(frame)?;
    if encoded.contains('\n') || encoded.contains('\r') {
        return Err(CoreError::InvalidFrame(
            "serialized frame contains an unescaped newline".to_string(),
        ));
    }
    Ok(encoded)
}

/// Deserializes a single NDJSON line into the target RPC frame type.
pub fn decode_frame<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, CoreError> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return Err(CoreError::InvalidFrame("empty frame".to_string()));
    }
    if trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(CoreError::InvalidFrame(
            "input contains multiple lines".to_string(),
        ));
    }
    Ok(serde_json::from_str(trimmed)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_rpc_methods_round_trip_as_single_line_ndjson() -> Result<(), Box<dyn std::error::Error>>
    {
        let requests = [
            RpcRequest {
                id: 1,
                call: RpcCall::Search(TetherSearchArgs {
                    query: "line1\nline2".to_string(),
                    project_path: Some("/workspace/tether".to_string()),
                    branch: Some("main".to_string()),
                    surface: Some("claude-code".to_string()),
                    limit: Some(10),
                }),
            },
            RpcRequest {
                id: 2,
                call: RpcCall::GetTurns(TetherGetTurnsArgs {
                    session_id: "sess-1".to_string(),
                    start_seq: Some(0),
                    end_seq: Some(5),
                    limit: Some(20),
                }),
            },
            RpcRequest {
                id: 3,
                call: RpcCall::Head(HeadParams {
                    project_path: Some("/workspace/tether".to_string()),
                    worktree_path: None,
                    branch: Some("feat/m00".to_string()),
                }),
            },
            RpcRequest {
                id: 4,
                call: RpcCall::Status(StatusParams::default()),
            },
            RpcRequest {
                id: 5,
                call: RpcCall::Link(LinkParams {
                    session_id: "sess-global".to_string(),
                    project_id: "proj-1".to_string(),
                    worktree_path: Some("/workspace/tether".to_string()),
                }),
            },
            RpcRequest {
                id: 6,
                call: RpcCall::RegisterWorktree(RegisterWorktreeParams {
                    worktree_path: "/workspace/tether".to_string(),
                    projections: vec![ProjectionRegistration {
                        relative_path: ".agents/rules/tether-head.md".to_string(),
                        target: "antigravity".to_string(),
                    }],
                }),
            },
        ];

        let expected_methods = [
            RpcMethod::Search,
            RpcMethod::GetTurns,
            RpcMethod::Head,
            RpcMethod::Status,
            RpcMethod::Link,
            RpcMethod::RegisterWorktree,
        ];

        for (request, expected_method) in requests.iter().zip(expected_methods) {
            assert_eq!(request.call.method(), expected_method);
            let line = encode_frame(request)?;
            assert!(!line.contains('\n'));
            assert!(!line.contains('\r'));
            let decoded: RpcRequest = decode_frame(&format!("{line}\n"))?;
            assert_eq!(&decoded, request);
        }
        Ok(())
    }

    #[test]
    fn rpc_responses_round_trip_ok_and_error() -> Result<(), Box<dyn std::error::Error>> {
        let ok_resp = RpcResponse::ok(
            7,
            &HeadResult {
                markdown: "# Tether\nline two".to_string(),
            },
        )?;
        let ok_line = encode_frame(&ok_resp)?;
        assert!(!ok_line.contains('\n'));
        assert_eq!(decode_frame::<RpcResponse>(&ok_line)?, ok_resp);

        let err_resp = RpcResponse::err(8, ErrorCode::NotFound, "session not found");
        let err_line = encode_frame(&err_resp)?;
        assert!(!err_line.contains('\n'));
        assert_eq!(decode_frame::<RpcResponse>(&err_line)?, err_resp);
        Ok(())
    }

    #[test]
    fn decode_frame_rejects_empty_and_multiline_inputs() {
        assert!(matches!(
            decode_frame::<RpcResponse>(""),
            Err(CoreError::InvalidFrame(_))
        ));
        assert!(matches!(
            decode_frame::<RpcResponse>("{\"id\":1}\n{\"id\":2}"),
            Err(CoreError::InvalidFrame(_))
        ));
    }
}
