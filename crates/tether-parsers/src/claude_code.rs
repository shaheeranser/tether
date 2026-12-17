//! Incremental JSONL parser for Claude Code session transcripts (`~/.claude/projects/*/*.jsonl`).

use std::collections::HashMap;

use serde_json::Value;
use tether_core::{Role, ToolStatus, Turn};

use crate::error::ParseError;
use crate::jsonl::scan_jsonl;
use crate::timestamp::parse_rfc3339_secs;
use crate::{
    CursorStrategy, HarnessIngestAdapter, IngestCapability, ParseBatch, SessionMeta, StorageFormat,
};

/// Surface identifier for Claude Code transcripts.
pub const SURFACE_ID: &str = "claude-code";

const DISCOVERY_ROOTS: &[&str] = &["~/.claude/projects"];

/// Capability-driven ingestion adapter for Claude Code JSONL logs.
#[derive(Debug, Default, Clone, Copy)]
pub struct ClaudeCodeAdapter;

impl HarnessIngestAdapter for ClaudeCodeAdapter {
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

/// Parses a Claude Code JSONL transcript slice starting at `start_offset` and `start_seq`.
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
    let mut seq = start_seq;
    let mut tool_names_by_id: HashMap<String, String> = HashMap::new();

    for (line, line_end_offset) in scan.lines {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            tracing::warn!(
                surface = SURFACE_ID,
                byte_offset = line_end_offset,
                "skipping malformed Claude Code JSONL line"
            );
            continue;
        };

        update_session_meta(&record, &mut meta);

        let record_type = record.get("type").and_then(Value::as_str).unwrap_or("");
        match record_type {
            "ai-title" => {
                if let Some(title) = record.get("aiTitle").and_then(Value::as_str)
                    && !title.trim().is_empty()
                {
                    meta.title = Some(title.trim().to_string());
                }
            }
            "user" => {
                extract_user_record(&record, &meta, &tool_names_by_id, &mut seq, &mut turns);
            }
            "assistant" => {
                extract_assistant_record(
                    &record,
                    &meta,
                    &mut tool_names_by_id,
                    &mut seq,
                    &mut turns,
                );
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

fn update_session_meta(record: &Value, meta: &mut SessionMeta) {
    if meta.external_id.is_none()
        && let Some(id) = record.get("sessionId").and_then(Value::as_str)
        && !id.is_empty()
    {
        meta.external_id = Some(id.to_string());
    }
    if let Some(cwd) = record.get("cwd").and_then(Value::as_str)
        && !cwd.is_empty()
    {
        meta.worktree_path = Some(cwd.to_string());
    }
    if let Some(branch) = record.get("gitBranch").and_then(Value::as_str)
        && !branch.is_empty()
    {
        meta.branch = Some(branch.to_string());
    }
    if let Some(ts) = record
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(parse_rfc3339_secs)
    {
        meta.created_at = Some(meta.created_at.map_or(ts, |cur| cur.min(ts)));
        meta.updated_at = Some(meta.updated_at.map_or(ts, |cur| cur.max(ts)));
    }
}

fn extract_user_record(
    record: &Value,
    meta: &SessionMeta,
    tool_names_by_id: &HashMap<String, String>,
    seq: &mut u64,
    turns: &mut Vec<Turn>,
) {
    let ts = record
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(parse_rfc3339_secs)
        .unwrap_or(0);
    let session_id = meta.external_id.clone().unwrap_or_default();

    let Some(content) = record.get("message").and_then(|m| m.get("content")) else {
        return;
    };

    if let Some(text) = content.as_str() {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            turns.push(Turn {
                turn_id: None,
                session_id,
                seq: *seq,
                role: Role::User,
                content: trimmed.to_string(),
                tool_name: None,
                tool_status: None,
                files_touched: Vec::new(),
                timestamp: ts,
            });
            *seq += 1;
        }
        return;
    }

    let Some(blocks) = content.as_array() else {
        return;
    };

    let stderr_extra = record
        .get("toolUseResult")
        .and_then(|r| r.get("stderr"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut text_parts = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = block.get("text").and_then(Value::as_str)
                    && !text.trim().is_empty()
                {
                    text_parts.push(text.trim().to_string());
                }
            }
            Some("tool_result") => {
                let tool_name = block
                    .get("tool_use_id")
                    .and_then(Value::as_str)
                    .and_then(|id| tool_names_by_id.get(id))
                    .cloned();
                let tool_status = match block.get("is_error").and_then(Value::as_bool) {
                    Some(true) => ToolStatus::Error,
                    Some(false) => ToolStatus::Ok,
                    None => {
                        if stderr_extra.is_some() {
                            ToolStatus::Error
                        } else {
                            ToolStatus::Unknown
                        }
                    }
                };
                let mut body = extract_block_content(block.get("content"));
                if tool_status == ToolStatus::Error
                    && let Some(stderr) = stderr_extra
                    && !body.contains(stderr)
                {
                    if !body.is_empty() {
                        body.push('\n');
                    }
                    body.push_str(stderr);
                }
                if !body.is_empty() {
                    turns.push(Turn {
                        turn_id: None,
                        session_id: session_id.clone(),
                        seq: *seq,
                        role: Role::Tool,
                        content: body,
                        tool_name,
                        tool_status: Some(tool_status),
                        files_touched: Vec::new(),
                        timestamp: ts,
                    });
                    *seq += 1;
                }
            }
            _ => {}
        }
    }

    if !text_parts.is_empty() {
        turns.push(Turn {
            turn_id: None,
            session_id,
            seq: *seq,
            role: Role::User,
            content: text_parts.join("\n"),
            tool_name: None,
            tool_status: None,
            files_touched: Vec::new(),
            timestamp: ts,
        });
        *seq += 1;
    }
}

fn extract_assistant_record(
    record: &Value,
    meta: &SessionMeta,
    tool_names_by_id: &mut HashMap<String, String>,
    seq: &mut u64,
    turns: &mut Vec<Turn>,
) {
    let ts = record
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(parse_rfc3339_secs)
        .unwrap_or(0);
    let session_id = meta.external_id.clone().unwrap_or_default();

    let Some(content) = record.get("message").and_then(|m| m.get("content")) else {
        return;
    };

    if let Some(text) = content.as_str() {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            turns.push(Turn {
                turn_id: None,
                session_id,
                seq: *seq,
                role: Role::Assistant,
                content: trimmed.to_string(),
                tool_name: None,
                tool_status: None,
                files_touched: Vec::new(),
                timestamp: ts,
            });
            *seq += 1;
        }
        return;
    }

    let Some(blocks) = content.as_array() else {
        return;
    };

    let mut text_parts = Vec::new();
    let mut files_touched = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = block.get("text").and_then(Value::as_str)
                    && !text.trim().is_empty()
                {
                    text_parts.push(text.trim().to_string());
                }
            }
            Some("tool_use") => {
                if let (Some(id), Some(name)) = (
                    block.get("id").and_then(Value::as_str),
                    block.get("name").and_then(Value::as_str),
                ) {
                    tool_names_by_id.insert(id.to_string(), name.to_string());
                }
                if let Some(input) = block.get("input") {
                    for key in ["file_path", "path"] {
                        if let Some(path) = input.get(key).and_then(Value::as_str)
                            && !path.is_empty()
                            && !files_touched.iter().any(|p| p == path)
                        {
                            files_touched.push(path.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if !text_parts.is_empty() {
        turns.push(Turn {
            turn_id: None,
            session_id,
            seq: *seq,
            role: Role::Assistant,
            content: text_parts.join("\n"),
            tool_name: None,
            tool_status: None,
            files_touched,
            timestamp: ts,
        });
        *seq += 1;
    }
}

fn extract_block_content(value: Option<&Value>) -> String {
    let Some(val) = value else {
        return String::new();
    };
    if let Some(s) = val.as_str() {
        return s.trim().to_string();
    }
    if let Some(arr) = val.as_array() {
        let mut parts = Vec::new();
        for item in arr {
            if let Some(text) = item.get("text").and_then(Value::as_str)
                && !text.trim().is_empty()
            {
                parts.push(text.trim().to_string());
            }
        }
        return parts.join("\n");
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] =
        include_bytes!("../../../fixtures/transcripts/claude-code/session-sample.jsonl");

    #[test]
    fn parses_sanitized_claude_code_fixture_deterministically() -> Result<(), ParseError> {
        let batch = parse_bytes(FIXTURE, 0, 0)?;

        assert_eq!(batch.session_meta.surface, "claude-code");
        assert_eq!(
            batch.session_meta.external_id.as_deref(),
            Some("00000000-0000-4000-8000-000000000101")
        );
        assert_eq!(
            batch.session_meta.worktree_path.as_deref(),
            Some("/workspace/demo-repo")
        );
        assert_eq!(
            batch.session_meta.branch.as_deref(),
            Some("feat/retry-backoff")
        );
        assert_eq!(
            batch.session_meta.title.as_deref(),
            Some("Fix retry backoff overflow")
        );
        assert_eq!(batch.next_offset, FIXTURE.len() as u64);
        assert_eq!(batch.turns.len(), 4);
        assert_eq!(batch.next_seq, 4);

        assert_eq!(batch.turns[0].role, Role::User);
        assert_eq!(batch.turns[0].seq, 0);
        assert!(batch.turns[0].content.contains("exponential backoff"));

        assert_eq!(batch.turns[1].role, Role::Assistant);
        assert_eq!(batch.turns[1].seq, 1);

        assert_eq!(batch.turns[2].role, Role::Tool);
        assert_eq!(batch.turns[2].seq, 2);
        assert_eq!(batch.turns[2].tool_name.as_deref(), Some("Bash"));
        assert_eq!(batch.turns[2].tool_status, Some(ToolStatus::Error));
        assert!(batch.turns[2].content.contains("Exit code 101"));
        assert!(batch.turns[2].content.contains("retry::backoff_cap"));

        assert_eq!(batch.turns[3].role, Role::Assistant);
        assert_eq!(batch.turns[3].seq, 3);
        assert!(batch.turns[3].content.contains("checked_shl"));
        Ok(())
    }

    #[test]
    fn skips_unknown_events_and_holds_back_truncated_eof() -> Result<(), ParseError> {
        let mut partial = FIXTURE.to_vec();
        partial.extend_from_slice(
            b"\n{\"type\":\"api-request\",\"unknown\":true}\n{\"type\":\"user\",\"mess",
        );

        let first = parse_bytes(&partial, 0, 0)?;
        assert_eq!(first.turns.len(), 4);
        assert!(first.next_offset < partial.len() as u64);

        let mut completed = partial[..first.next_offset as usize].to_vec();
        completed.extend_from_slice(
            b"{\"type\":\"user\",\"sessionId\":\"00000000-0000-4000-8000-000000000101\",\"timestamp\":\"2026-12-17T08:00:20.000Z\",\"message\":{\"role\":\"user\",\"content\":\"Ship it.\"}}\n",
        );

        let second = parse_bytes(&completed, first.next_offset, first.next_seq)?;
        assert_eq!(second.turns.len(), 1);
        assert_eq!(second.turns[0].seq, 4);
        assert_eq!(second.turns[0].content, "Ship it.");
        assert_eq!(second.next_offset, completed.len() as u64);
        Ok(())
    }
}
