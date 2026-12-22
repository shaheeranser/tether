//! Incremental JSONL and streaming `.jsonl.zst` parser for Codex CLI/App rollouts.

use std::io::Read;

use serde_json::Value;
use tether_core::{Role, Turn};

use crate::error::ParseError;
use crate::jsonl::scan_jsonl;
use crate::timestamp::parse_rfc3339_secs;
use crate::{
    CursorStrategy, HarnessIngestAdapter, IngestCapability, ParseBatch, SessionMeta, StorageFormat,
};

/// Surface identifier for Codex CLI and Codex App Server rollouts.
pub const SURFACE_ID: &str = "codex";

const DISCOVERY_ROOTS: &[&str] = &["~/.codex/sessions"];
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const MAX_DECOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;

/// Capability-driven ingestion adapter for Codex `.jsonl` and `.jsonl.zst` rollouts.
#[derive(Debug, Default, Clone, Copy)]
pub struct CodexAdapter;

impl HarnessIngestAdapter for CodexAdapter {
    fn capability(&self) -> IngestCapability {
        IngestCapability {
            surface_id: SURFACE_ID,
            discovery_roots: DISCOVERY_ROOTS,
            format: StorageFormat::JsonlZst,
            cursor_strategy: CursorStrategy::ByteOffset,
        }
    }

    fn parse_bytes(
        &self,
        data: &[u8],
        start_offset: u64,
        start_seq: u64,
    ) -> Result<ParseBatch, ParseError> {
        if start_offset == 0 && is_zstd_frame(data) {
            return parse_zst_bytes(data);
        }
        parse_jsonl_bytes(data, start_offset, start_seq)
    }
}

/// Returns `true` if `data` begins with the Zstandard frame magic number.
pub fn is_zstd_frame(data: &[u8]) -> bool {
    data.len() >= ZSTD_MAGIC.len() && data[..ZSTD_MAGIC.len()] == ZSTD_MAGIC
}

/// Streams a `.jsonl.zst` compressed Codex rollout through `zstd` (per `OD-04` Option 1).
pub fn parse_zst_bytes(compressed: &[u8]) -> Result<ParseBatch, ParseError> {
    let decoder = zstd::stream::read::Decoder::new(compressed)
        .map_err(|err| ParseError::Decompress(err.to_string()))?;
    let mut decompressed = Vec::new();
    decoder
        .take(MAX_DECOMPRESSED_BYTES.saturating_add(1))
        .read_to_end(&mut decompressed)
        .map_err(|err| ParseError::Decompress(err.to_string()))?;

    if decompressed.len() as u64 > MAX_DECOMPRESSED_BYTES {
        return Err(ParseError::Decompress(format!(
            "decompressed rollout exceeds {MAX_DECOMPRESSED_BYTES} byte safety limit"
        )));
    }

    let mut batch = parse_jsonl_bytes(&decompressed, 0, 0)?;
    // For archived compressed frames, cursor advances to the full compressed length.
    batch.next_offset = compressed.len() as u64;
    Ok(batch)
}

/// Parses an uncompressed Codex rollout `.jsonl` slice starting at `start_offset`.
pub fn parse_jsonl_bytes(
    data: &[u8],
    start_offset: u64,
    start_seq: u64,
) -> Result<ParseBatch, ParseError> {
    let scan = scan_jsonl(data, start_offset);
    let mut meta = SessionMeta {
        surface: SURFACE_ID.to_string(),
        ..SessionMeta::default()
    };
    let mut turns = Vec::new();
    let mut fallback_seq = start_seq;

    for (line, line_end_offset) in scan.lines {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            tracing::warn!(
                surface = SURFACE_ID,
                byte_offset = line_end_offset,
                "skipping malformed Codex rollout JSONL line"
            );
            continue;
        };

        let ts = record
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_secs);
        if let Some(secs) = ts {
            meta.created_at = Some(meta.created_at.map_or(secs, |cur| cur.min(secs)));
            meta.updated_at = Some(meta.updated_at.map_or(secs, |cur| cur.max(secs)));
        }

        let record_type = record.get("type").and_then(Value::as_str).unwrap_or("");
        match record_type {
            "session_meta" => extract_session_meta(&record, &mut meta),
            "turn_context" => {
                if meta.worktree_path.is_none()
                    && let Some(cwd) = record
                        .get("payload")
                        .and_then(|p| p.get("cwd"))
                        .and_then(Value::as_str)
                    && !cwd.is_empty()
                {
                    meta.worktree_path = Some(cwd.to_string());
                }
            }
            "response_item" => {
                if let Some(turn) =
                    extract_response_item(&record, &meta, ts.unwrap_or(0), &mut fallback_seq)
                {
                    turns.push(turn);
                }
            }
            _ => {}
        }
    }

    turns.sort_by_key(|turn| turn.seq);
    let next_seq = turns.last().map_or(fallback_seq, |last| {
        last.seq.saturating_add(1).max(fallback_seq)
    });

    Ok(ParseBatch {
        session_meta: meta,
        turns,
        next_offset: scan.next_offset,
        next_seq,
    })
}

fn extract_session_meta(record: &Value, meta: &mut SessionMeta) {
    let Some(payload) = record.get("payload") else {
        return;
    };
    if let Some(id) = payload
        .get("id")
        .or_else(|| payload.get("session_id"))
        .and_then(Value::as_str)
        && !id.is_empty()
    {
        meta.external_id = Some(id.to_string());
    }
    if let Some(cwd) = payload.get("cwd").and_then(Value::as_str)
        && !cwd.is_empty()
    {
        meta.worktree_path = Some(cwd.to_string());
    }
    if let Some(branch) = payload
        .get("git_branch")
        .or_else(|| payload.get("git").and_then(|g| g.get("branch")))
        .and_then(Value::as_str)
        && !branch.is_empty()
    {
        meta.branch = Some(branch.to_string());
    }
}

fn extract_response_item(
    record: &Value,
    meta: &SessionMeta,
    timestamp: i64,
    fallback_seq: &mut u64,
) -> Option<Turn> {
    let payload = record.get("payload")?;
    if payload.get("type").and_then(Value::as_str) != Some("message") {
        return None;
    }

    let role = match payload.get("role").and_then(Value::as_str)? {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        "system" | "developer" => Role::System,
        "tool" => Role::Tool,
        _ => return None,
    };

    let content = extract_message_content(payload.get("content")?)?;
    if is_codex_boilerplate(role, &content) {
        return None;
    }
    let seq = match record.get("ordinal").and_then(Value::as_u64) {
        Some(ordinal) => {
            *fallback_seq = (*fallback_seq).max(ordinal.saturating_add(1));
            ordinal
        }
        None => {
            let assigned = *fallback_seq;
            *fallback_seq += 1;
            assigned
        }
    };

    Some(Turn {
        turn_id: None,
        session_id: meta.external_id.clone().unwrap_or_default(),
        seq,
        role,
        content,
        tool_name: None,
        tool_status: None,
        files_touched: Vec::new(),
        timestamp,
    })
}

fn is_codex_boilerplate(role: Role, content: &str) -> bool {
    let trimmed = content.trim_start();
    if trimmed.starts_with("# Tether HEAD") {
        return true;
    }
    if role == Role::System {
        // Keep genuine interruption notices (<turn_aborted>), drop prompt/skill/role boilerplate.
        return !trimmed.starts_with("<turn_aborted>");
    }
    if role == Role::User {
        return trimmed.starts_with("<environment_context>")
            || trimmed.starts_with("<permissions instructions>")
            || trimmed.starts_with("<collaboration_mode>")
            || trimmed.starts_with("<skills_instructions>")
            || trimmed.starts_with("<AGENTS.md");
    }
    false
}

fn extract_message_content(content: &Value) -> Option<String> {
    if let Some(text) = content.as_str() {
        let trimmed = text.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    let blocks = content.as_array()?;
    let mut parts = Vec::new();
    for block in blocks {
        let block_type = block.get("type").and_then(Value::as_str).unwrap_or("");
        if matches!(block_type, "input_text" | "output_text" | "text")
            && let Some(text) = block.get("text").and_then(Value::as_str)
            && !text.trim().is_empty()
        {
            parts.push(text.trim().to_string());
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] =
        include_bytes!("../../../fixtures/transcripts/codex/rollout-sample.jsonl");

    #[test]
    fn parses_sanitized_codex_jsonl_fixture() -> Result<(), ParseError> {
        let batch = CodexAdapter.parse_bytes(FIXTURE, 0, 0)?;

        assert_eq!(batch.session_meta.surface, "codex");
        assert_eq!(
            batch.session_meta.external_id.as_deref(),
            Some("00000000-0000-4000-8000-000000000201")
        );
        assert_eq!(
            batch.session_meta.worktree_path.as_deref(),
            Some("/workspace/demo-repo")
        );
        assert_eq!(batch.turns.len(), 2);
        assert_eq!(batch.turns[0].seq, 3);
        assert_eq!(batch.turns[0].role, Role::User);
        assert!(batch.turns[0].content.contains("WAL busy_timeout"));
        assert_eq!(batch.turns[1].seq, 4);
        assert_eq!(batch.turns[1].role, Role::Assistant);
        assert!(batch.turns[1].content.contains("busy_timeout_configured"));
        assert_eq!(batch.next_offset, FIXTURE.len() as u64);
        Ok(())
    }

    #[test]
    fn parses_zstd_compressed_codex_rollout() -> Result<(), Box<dyn std::error::Error>> {
        let compressed = zstd::stream::encode_all(FIXTURE, 3)?;
        assert!(is_zstd_frame(&compressed));

        let batch = CodexAdapter.parse_bytes(&compressed, 0, 0)?;
        assert_eq!(
            batch.session_meta.external_id.as_deref(),
            Some("00000000-0000-4000-8000-000000000201")
        );
        assert_eq!(batch.turns.len(), 2);
        assert_eq!(batch.turns[0].seq, 3);
        assert_eq!(batch.turns[1].seq, 4);
        assert_eq!(batch.next_offset, compressed.len() as u64);
        Ok(())
    }

    #[test]
    fn rejects_corrupt_zstd_payload_without_panicking() {
        let mut bad = ZSTD_MAGIC.to_vec();
        bad.extend_from_slice(b"corrupt-frame-payload");
        let result = CodexAdapter.parse_bytes(&bad, 0, 0);
        assert!(matches!(result, Err(ParseError::Decompress(_))));
    }
}
