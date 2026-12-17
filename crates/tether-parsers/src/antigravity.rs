//! Incremental JSONL parser for Antigravity `transcript.jsonl` conversation logs.

use serde_json::Value;
use tether_core::{Role, ToolStatus, Turn};

use crate::error::ParseError;
use crate::jsonl::scan_jsonl;
use crate::timestamp::parse_rfc3339_secs;
use crate::{
    CursorStrategy, HarnessIngestAdapter, IngestCapability, ParseBatch, SessionMeta, StorageFormat,
};

/// Surface identifier for Antigravity IDE transcripts.
pub const SURFACE_ID: &str = "antigravity";

const DISCOVERY_ROOTS: &[&str] = &["~/.gemini/antigravity/brain"];

/// Capability-driven ingestion adapter for Antigravity `transcript.jsonl` logs.
#[derive(Debug, Default, Clone, Copy)]
pub struct AntigravityAdapter;

impl HarnessIngestAdapter for AntigravityAdapter {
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
        parse_bytes(data, start_offset, start_seq)
    }
}

/// Parses an Antigravity `transcript.jsonl` slice starting at `start_offset`.
pub fn parse_bytes(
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
                "skipping malformed Antigravity JSONL line"
            );
            continue;
        };

        let ts = record
            .get("created_at")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_secs);
        if let Some(secs) = ts {
            meta.created_at = Some(meta.created_at.map_or(secs, |cur| cur.min(secs)));
            meta.updated_at = Some(meta.updated_at.map_or(secs, |cur| cur.max(secs)));
        }

        if let Some(turn) = extract_step(&record, ts.unwrap_or(0), &mut fallback_seq) {
            turns.push(turn);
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

fn extract_step(record: &Value, timestamp: i64, fallback_seq: &mut u64) -> Option<Turn> {
    let record_type = record.get("type").and_then(Value::as_str)?;
    let (role, tool_status) = match record_type {
        "USER_INPUT" => (Role::User, None),
        "PLANNER_RESPONSE" => (Role::Assistant, None),
        "GENERIC" => {
            let role = match record.get("source").and_then(Value::as_str).unwrap_or("") {
                "TOOL" => Role::Tool,
                "USER" => Role::User,
                "AGENT" => Role::Assistant,
                _ => Role::System,
            };
            let status = if role == Role::Tool {
                Some(parse_status(record.get("status").and_then(Value::as_str)))
            } else {
                None
            };
            (role, status)
        }
        _ => return None,
    };

    let (tool_names, files_touched) = extract_tool_calls(record.get("tool_calls"));
    let content = build_step_content(record, &tool_names)?;

    let seq = match record.get("step_index").and_then(Value::as_u64) {
        Some(step_index) => {
            *fallback_seq = (*fallback_seq).max(step_index.saturating_add(1));
            step_index
        }
        None => {
            let assigned = *fallback_seq;
            *fallback_seq += 1;
            assigned
        }
    };

    let tool_name = if role == Role::Tool {
        record
            .get("tool_name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| tool_names.first().cloned())
    } else {
        None
    };

    Some(Turn {
        turn_id: None,
        session_id: String::new(),
        seq,
        role,
        content,
        tool_name,
        tool_status,
        files_touched,
        timestamp,
    })
}

fn parse_status(status: Option<&str>) -> ToolStatus {
    match status.unwrap_or("") {
        "DONE" | "OK" | "SUCCESS" => ToolStatus::Ok,
        "ERROR" | "FAILED" => ToolStatus::Error,
        _ => ToolStatus::Unknown,
    }
}

fn extract_tool_calls(value: Option<&Value>) -> (Vec<String>, Vec<String>) {
    let mut names = Vec::new();
    let mut files = Vec::new();
    let Some(calls) = value.and_then(Value::as_array) else {
        return (names, files);
    };

    for call in calls {
        if let Some(name) = call.get("name").and_then(Value::as_str)
            && !name.is_empty()
        {
            names.push(name.to_string());
        }
        if let Some(args) = call.get("args") {
            for key in ["Path", "path", "TargetFile", "file_path"] {
                if let Some(path) = args.get(key).and_then(Value::as_str)
                    && !path.is_empty()
                    && !files.iter().any(|existing| existing == path)
                {
                    files.push(path.to_string());
                }
            }
        }
    }
    (names, files)
}

fn build_step_content(record: &Value, tool_names: &[String]) -> Option<String> {
    if let Some(content) = record.get("content").and_then(Value::as_str) {
        let trimmed = content.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(thinking) = record.get("thinking").and_then(Value::as_str) {
        let trimmed = thinking.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if !tool_names.is_empty() {
        return Some(format!("[tool_calls: {}]", tool_names.join(", ")));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] =
        include_bytes!("../../../fixtures/transcripts/antigravity/transcript-sample.jsonl");

    #[test]
    fn parses_sanitized_antigravity_fixture_ordered_by_step_index() -> Result<(), ParseError> {
        let batch = AntigravityAdapter.parse_bytes(FIXTURE, 0, 0)?;

        assert_eq!(batch.session_meta.surface, "antigravity");
        assert_eq!(batch.turns.len(), 3);
        assert_eq!(batch.turns[0].seq, 0);
        assert_eq!(batch.turns[0].role, Role::User);
        assert!(batch.turns[0].content.contains("branch-lineage filter"));

        assert_eq!(batch.turns[1].seq, 1);
        assert_eq!(batch.turns[1].role, Role::Assistant);
        assert_eq!(
            batch.turns[1].files_touched,
            vec!["/workspace/demo-repo/crates/tether-store/src/query.rs"]
        );

        assert_eq!(batch.turns[2].seq, 2);
        assert_eq!(batch.turns[2].role, Role::Tool);
        assert_eq!(batch.turns[2].tool_status, Some(ToolStatus::Ok));
        assert!(batch.turns[2].content.contains("branch IS NULL"));
        assert_eq!(batch.next_offset, FIXTURE.len() as u64);
        assert_eq!(batch.next_seq, 3);
        Ok(())
    }
}
