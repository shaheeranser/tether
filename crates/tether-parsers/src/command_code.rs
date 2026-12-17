//! Incremental JSONL + `.meta.json` parser for Command Code session transcripts.

use serde::Deserialize;
use serde_json::Value;
use tether_core::{Role, Turn};

use crate::error::ParseError;
use crate::jsonl::scan_jsonl;
use crate::timestamp::parse_rfc3339_secs;
use crate::{
    CursorStrategy, HarnessIngestAdapter, IngestCapability, ParseBatch, SessionMeta, StorageFormat,
};

/// Surface identifier for Command Code transcripts.
pub const SURFACE_ID: &str = "command-code";

const DISCOVERY_ROOTS: &[&str] = &["~/.commandcode/projects"];

/// Optional metadata loaded from sibling `<session-uuid>.meta.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct CommandCodeMeta {
    #[serde(default)]
    pub entrypoint: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
}

/// Capability-driven ingestion adapter for Command Code JSONL sessions.
#[derive(Debug, Default, Clone, Copy)]
pub struct CommandCodeAdapter;

impl HarnessIngestAdapter for CommandCodeAdapter {
    fn capability(&self) -> IngestCapability {
        IngestCapability {
            surface_id: SURFACE_ID,
            discovery_roots: DISCOVERY_ROOTS,
            format: StorageFormat::Jsonl,
            cursor_strategy: CursorStrategy::ByteOffset,
        }
    }

    fn parse_bytes(
        &self,
        data: &[u8],
        start_offset: u64,
        start_seq: u64,
    ) -> Result<ParseBatch, ParseError> {
        parse_bytes(data, start_offset, start_seq, None)
    }
}

/// Parses sibling `<session-uuid>.meta.json` bytes into [`CommandCodeMeta`].
pub fn parse_meta_json(data: &[u8]) -> Result<CommandCodeMeta, ParseError> {
    let text = std::str::from_utf8(data)?;
    Ok(serde_json::from_str(text)?)
}

/// Parses a Command Code JSONL transcript slice, optionally enriching metadata from `.meta.json`.
pub fn parse_bytes(
    data: &[u8],
    start_offset: u64,
    start_seq: u64,
    sidecar_meta: Option<&CommandCodeMeta>,
) -> Result<ParseBatch, ParseError> {
    let scan = scan_jsonl(data, start_offset);
    let mut meta = SessionMeta {
        surface: SURFACE_ID.to_string(),
        worktree_path: sidecar_meta.and_then(|m| m.cwd.clone()),
        branch: sidecar_meta.and_then(|m| m.branch.clone()),
        title: sidecar_meta.and_then(|m| m.title.clone()),
        ..SessionMeta::default()
    };
    let mut turns = Vec::new();
    let mut seq = start_seq;

    for (line, line_end_offset) in scan.lines {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            tracing::warn!(
                surface = SURFACE_ID,
                byte_offset = line_end_offset,
                "skipping malformed Command Code JSONL line"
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

        match record.get("type").and_then(Value::as_str).unwrap_or("") {
            "session" => {
                if let Some(id) = record.get("id").and_then(Value::as_str)
                    && !id.is_empty()
                {
                    meta.external_id = Some(id.to_string());
                }
                if let Some(cwd) = record.get("cwd").and_then(Value::as_str)
                    && !cwd.is_empty()
                {
                    meta.worktree_path = Some(cwd.to_string());
                }
            }
            "message" => {
                if let Some(turn) = extract_message(&record, &meta, ts.unwrap_or(0), seq) {
                    turns.push(turn);
                    seq += 1;
                }
            }
            _ => {}
        }
    }

    Ok(ParseBatch {
        session_meta: meta,
        turns,
        next_offset: scan.next_offset,
        next_seq: seq,
    })
}

fn extract_message(record: &Value, meta: &SessionMeta, timestamp: i64, seq: u64) -> Option<Turn> {
    let message = record.get("message")?;
    let role = match message.get("role").and_then(Value::as_str)? {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        "tool" => Role::Tool,
        "system" => Role::System,
        _ => return None,
    };
    let content = extract_content(message.get("content")?)?;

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

fn extract_content(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        let trimmed = text.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    let blocks = value.as_array()?;
    let mut parts = Vec::new();
    for block in blocks {
        if let Some(text) = block.get("text").and_then(Value::as_str)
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

    const FIXTURE_JSONL: &[u8] =
        include_bytes!("../../../fixtures/transcripts/command-code/session-sample.jsonl");
    const FIXTURE_META: &[u8] =
        include_bytes!("../../../fixtures/transcripts/command-code/session-sample.meta.json");

    #[test]
    fn parses_sanitized_command_code_fixture_and_meta() -> Result<(), ParseError> {
        let sidecar = parse_meta_json(FIXTURE_META)?;
        assert_eq!(sidecar.entrypoint.as_deref(), Some("cli"));

        let batch = parse_bytes(FIXTURE_JSONL, 0, 0, Some(&sidecar))?;
        assert_eq!(batch.session_meta.surface, "command-code");
        assert_eq!(
            batch.session_meta.external_id.as_deref(),
            Some("00000000-0000-4000-8000-000000000301")
        );
        assert_eq!(
            batch.session_meta.worktree_path.as_deref(),
            Some("/workspace/demo-repo")
        );
        assert_eq!(batch.turns.len(), 2);
        assert_eq!(batch.turns[0].role, Role::User);
        assert_eq!(batch.turns[0].seq, 0);
        assert!(batch.turns[0].content.contains(".git/info/exclude"));
        assert_eq!(batch.turns[1].role, Role::Assistant);
        assert_eq!(batch.turns[1].seq, 1);
        assert_eq!(batch.next_offset, FIXTURE_JSONL.len() as u64);
        assert_eq!(batch.next_seq, 2);
        Ok(())
    }
}
