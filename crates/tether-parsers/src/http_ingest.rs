//! Boundary validator and converter for normalized HTTP `POST /ingest` bridge payloads.

use serde::{Deserialize, Serialize};
use tether_core::{Role, ToolStatus, Turn};

use crate::error::ParseError;
use crate::{
    CursorStrategy, HarnessIngestAdapter, IngestCapability, ParseBatch, SessionMeta, StorageFormat,
};

/// Default surface identifier for the generic HTTP ingest adapter.
pub const SURFACE_ID: &str = "http-ingest";

/// Maximum accepted raw JSON payload size (4 MiB) enforced at the parser boundary.
pub const MAX_INGEST_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

/// Single turn inside an HTTP `POST /ingest` conversation payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestTurnInput {
    #[serde(default)]
    pub seq: Option<u64>,
    pub role: Role,
    pub content: String,
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub tool_status: Option<ToolStatus>,
    #[serde(default)]
    pub files_touched: Vec<String>,
    #[serde(default)]
    pub timestamp: Option<i64>,
}

/// Normalized conversation payload submitted to `tetherd` via `POST /ingest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestPayload {
    pub surface: String,
    pub external_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub created_at: Option<i64>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    pub turns: Vec<IngestTurnInput>,
}

/// Capability-driven adapter for normalized `POST /ingest` bridge payloads.
#[derive(Debug, Default, Clone, Copy)]
pub struct HttpIngestAdapter;

impl HarnessIngestAdapter for HttpIngestAdapter {
    fn capability(&self) -> IngestCapability {
        IngestCapability {
            surface_id: SURFACE_ID,
            discovery_roots: &[],
            format: StorageFormat::HttpIngest,
            cursor_strategy: CursorStrategy::StatelessPush,
        }
    }

    fn parse_bytes(
        &self,
        data: &[u8],
        _start_offset: u64,
        _start_seq: u64,
    ) -> Result<ParseBatch, ParseError> {
        parse_ingest_payload(data)
    }
}

/// Validates and converts raw `POST /ingest` JSON bytes into a [`ParseBatch`].
pub fn parse_ingest_payload(data: &[u8]) -> Result<ParseBatch, ParseError> {
    if data.len() > MAX_INGEST_PAYLOAD_BYTES {
        return Err(ParseError::InvalidInput(format!(
            "ingest payload exceeds {MAX_INGEST_PAYLOAD_BYTES} byte limit"
        )));
    }
    let text = std::str::from_utf8(data)?;
    let payload: IngestPayload = serde_json::from_str(text)?;
    convert_payload(payload, data.len() as u64)
}

fn convert_payload(payload: IngestPayload, byte_len: u64) -> Result<ParseBatch, ParseError> {
    let surface = payload.surface.trim();
    if surface.is_empty() {
        return Err(ParseError::InvalidInput(
            "ingest payload 'surface' must not be empty".to_string(),
        ));
    }
    let external_id = payload.external_id.trim();
    if external_id.is_empty() {
        return Err(ParseError::InvalidInput(
            "ingest payload 'external_id' must not be empty".to_string(),
        ));
    }
    if payload.turns.is_empty() {
        return Err(ParseError::InvalidInput(
            "ingest payload 'turns' must contain at least one turn".to_string(),
        ));
    }

    let mut turns = Vec::with_capacity(payload.turns.len());
    let mut created_at = payload.created_at;
    let mut updated_at = payload.updated_at;
    let mut fallback_seq = 0u64;

    for input in payload.turns {
        let content = input.content.trim();
        if content.is_empty() {
            return Err(ParseError::InvalidInput(
                "ingest turn 'content' must not be empty".to_string(),
            ));
        }
        let seq = match input.seq {
            Some(explicit) => {
                fallback_seq = fallback_seq.max(explicit.saturating_add(1));
                explicit
            }
            None => {
                let assigned = fallback_seq;
                fallback_seq += 1;
                assigned
            }
        };
        let ts = input
            .timestamp
            .or(payload.updated_at)
            .or(payload.created_at)
            .unwrap_or(0);
        if ts > 0 {
            created_at = Some(created_at.map_or(ts, |cur| cur.min(ts)));
            updated_at = Some(updated_at.map_or(ts, |cur| cur.max(ts)));
        }

        turns.push(Turn {
            turn_id: None,
            session_id: external_id.to_string(),
            seq,
            role: input.role,
            content: content.to_string(),
            tool_name: input.tool_name,
            tool_status: input.tool_status,
            files_touched: input.files_touched,
            timestamp: ts,
        });
    }

    turns.sort_by_key(|turn| turn.seq);
    let next_seq = turns.last().map_or(0, |last| last.seq.saturating_add(1));

    Ok(ParseBatch {
        session_meta: SessionMeta {
            surface: surface.to_string(),
            external_id: Some(external_id.to_string()),
            worktree_path: payload.worktree_path.filter(|s| !s.trim().is_empty()),
            branch: payload.branch.filter(|s| !s.trim().is_empty()),
            title: payload.title.filter(|s| !s.trim().is_empty()),
            created_at,
            updated_at,
        },
        turns,
        next_offset: byte_len,
        next_seq,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_bridge_ingest_payload() -> Result<(), ParseError> {
        let raw = br#"{
            "surface": "chatgpt-web",
            "external_id": "conv-001",
            "title": "Design UDS protocol",
            "turns": [
                {"role": "user", "content": "Should UDS use NDJSON?", "timestamp": 1797498000},
                {"role": "assistant", "content": "Yes, single-line NDJSON framing.", "timestamp": 1797498010}
            ]
        }"#;

        let batch = HttpIngestAdapter.parse_bytes(raw, 0, 0)?;
        assert_eq!(batch.session_meta.surface, "chatgpt-web");
        assert_eq!(batch.session_meta.external_id.as_deref(), Some("conv-001"));
        assert_eq!(
            batch.session_meta.title.as_deref(),
            Some("Design UDS protocol")
        );
        assert_eq!(batch.session_meta.created_at, Some(1_797_498_000));
        assert_eq!(batch.session_meta.updated_at, Some(1_797_498_010));
        assert_eq!(batch.turns.len(), 2);
        assert_eq!(batch.turns[0].seq, 0);
        assert_eq!(batch.turns[1].seq, 1);
        Ok(())
    }

    #[test]
    fn rejects_malformed_and_invalid_ingest_payloads() {
        let cases: &[&[u8]] = &[
            b"{not valid json",
            br#"{"surface":"","external_id":"c1","turns":[{"role":"user","content":"hi"}]}"#,
            br#"{"surface":"claude-web","external_id":"  ","turns":[{"role":"user","content":"hi"}]}"#,
            br#"{"surface":"claude-web","external_id":"c1","turns":[]}"#,
            br#"{"surface":"claude-web","external_id":"c1","turns":[{"role":"user","content":"   "}]}"#,
        ];
        for raw in cases {
            assert!(
                parse_ingest_payload(raw).is_err(),
                "expected error for payload: {}",
                String::from_utf8_lossy(raw)
            );
        }
    }
}
