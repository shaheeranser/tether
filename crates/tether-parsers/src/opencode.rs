//! Stateless v2-primary / v1-fallback row-to-turn converter for OpenCode SQLite exports.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tether_core::{Role, ToolStatus, Turn};

use crate::error::ParseError;
use crate::timestamp::millis_to_secs;
use crate::{
    CursorStrategy, HarnessIngestAdapter, IngestCapability, ParseBatch, SessionMeta, StorageFormat,
};

/// Surface identifier for OpenCode CLI and Desktop sessions.
pub const SURFACE_ID: &str = "opencode";

const DISCOVERY_ROOTS: &[&str] = &["~/.local/share/opencode/opencode.db"];

/// Row mirroring `session` (v1) and `session_v2` (v2) tables in `opencode.db`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCodeSessionRow {
    pub id: String,
    pub directory: String,
    pub title: Option<String>,
    pub time_created: i64,
    pub time_updated: i64,
}

/// Row mirroring v2 `session_message`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCodeMessageV2Row {
    pub id: String,
    pub session_id: String,
    pub msg_type: String,
    pub seq: u64,
    pub time_created: i64,
    pub time_updated: i64,
    pub data: String,
}

/// Row mirroring v2 `session_part`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCodePartV2Row {
    pub message_id: String,
    pub session_id: String,
    pub ordinal: u64,
    pub part_type: String,
    pub call_id: Option<String>,
    pub time_created: i64,
    pub time_updated: i64,
    pub data: String,
}

/// Row mirroring legacy v1 `message`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCodeMessageV1Row {
    pub id: String,
    pub session_id: String,
    pub time_created: i64,
    pub time_updated: i64,
    pub data: String,
}

/// Row mirroring legacy v1 `part`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCodePartV1Row {
    pub id: String,
    pub message_id: String,
    pub session_id: String,
    pub time_created: i64,
    pub time_updated: i64,
    pub data: String,
}

/// Plain-data snapshot of OpenCode v1 and v2 rows read externally (zero `rusqlite` in this crate).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCodeDump {
    #[serde(default)]
    pub sessions_v2: Vec<OpenCodeSessionRow>,
    #[serde(default)]
    pub messages_v2: Vec<OpenCodeMessageV2Row>,
    #[serde(default)]
    pub parts_v2: Vec<OpenCodePartV2Row>,
    #[serde(default)]
    pub sessions_v1: Vec<OpenCodeSessionRow>,
    #[serde(default)]
    pub messages_v1: Vec<OpenCodeMessageV1Row>,
    #[serde(default)]
    pub parts_v1: Vec<OpenCodePartV1Row>,
}

/// Capability-driven ingestion adapter for OpenCode SQLite row exports.
#[derive(Debug, Default, Clone, Copy)]
pub struct OpenCodeAdapter;

impl HarnessIngestAdapter for OpenCodeAdapter {
    fn capability(&self) -> IngestCapability {
        IngestCapability {
            surface_id: SURFACE_ID,
            discovery_roots: DISCOVERY_ROOTS,
            format: StorageFormat::Sqlite,
            cursor_strategy: CursorStrategy::RowIdOrSeq,
        }
    }

    fn parse_bytes(
        &self,
        data: &[u8],
        _start_offset: u64,
        _start_seq: u64,
    ) -> Result<ParseBatch, ParseError> {
        let text = std::str::from_utf8(data)?;
        let dump: OpenCodeDump = serde_json::from_str(text)?;
        let mut batches = parse_dump(&dump)?;
        if batches.len() > 1 {
            return Err(ParseError::InvalidInput(
                "use opencode::parse_dump for multi-session OpenCode exports".to_string(),
            ));
        }
        Ok(batches.pop().unwrap_or_else(|| ParseBatch {
            session_meta: SessionMeta {
                surface: SURFACE_ID.to_string(),
                ..SessionMeta::default()
            },
            ..ParseBatch::default()
        }))
    }
}

/// Converts OpenCode v1/v2 row tables into `ParseBatch`es, preferring v2 and falling back to v1
/// for any `session_id` absent from `session_v2` (per `OD-05` Option 1).
pub fn parse_dump(dump: &OpenCodeDump) -> Result<Vec<ParseBatch>, ParseError> {
    let mut batches = Vec::new();
    let mut seen_ids = BTreeSet::new();

    let mut v2_messages_by_session: HashMap<&str, Vec<&OpenCodeMessageV2Row>> = HashMap::new();
    for msg in &dump.messages_v2 {
        v2_messages_by_session
            .entry(msg.session_id.as_str())
            .or_default()
            .push(msg);
    }
    let mut v2_parts_by_msg: HashMap<&str, Vec<&OpenCodePartV2Row>> = HashMap::new();
    for part in &dump.parts_v2 {
        v2_parts_by_msg
            .entry(part.message_id.as_str())
            .or_default()
            .push(part);
    }

    for session in &dump.sessions_v2 {
        seen_ids.insert(session.id.clone());
        let mut msgs = v2_messages_by_session
            .remove(session.id.as_str())
            .unwrap_or_default();
        msgs.sort_by(|a, b| {
            a.seq
                .cmp(&b.seq)
                .then_with(|| a.time_created.cmp(&b.time_created))
                .then_with(|| a.id.cmp(&b.id))
        });

        let mut turns = Vec::new();
        for msg in msgs {
            let mut parts = v2_parts_by_msg.remove(msg.id.as_str()).unwrap_or_default();
            parts.sort_by(|a, b| {
                a.ordinal
                    .cmp(&b.ordinal)
                    .then_with(|| a.time_created.cmp(&b.time_created))
            });
            if let Some(turn) = build_v2_turn(session, msg, &parts) {
                turns.push(turn);
            }
        }
        let next_seq = turns.last().map_or(0, |last| last.seq.saturating_add(1));
        batches.push(ParseBatch {
            session_meta: session_meta_from_row(session),
            turns,
            next_offset: 0,
            next_seq,
        });
    }

    let mut v1_messages_by_session: HashMap<&str, Vec<&OpenCodeMessageV1Row>> = HashMap::new();
    for msg in &dump.messages_v1 {
        v1_messages_by_session
            .entry(msg.session_id.as_str())
            .or_default()
            .push(msg);
    }
    let mut v1_parts_by_msg: HashMap<&str, Vec<&OpenCodePartV1Row>> = HashMap::new();
    for part in &dump.parts_v1 {
        v1_parts_by_msg
            .entry(part.message_id.as_str())
            .or_default()
            .push(part);
    }

    for session in &dump.sessions_v1 {
        if seen_ids.contains(&session.id) {
            continue;
        }
        seen_ids.insert(session.id.clone());

        let mut msgs = v1_messages_by_session
            .remove(session.id.as_str())
            .unwrap_or_default();
        msgs.sort_by(|a, b| {
            a.time_created
                .cmp(&b.time_created)
                .then_with(|| a.id.cmp(&b.id))
        });

        let mut turns = Vec::new();
        for (idx, msg) in msgs.into_iter().enumerate() {
            let mut parts = v1_parts_by_msg.remove(msg.id.as_str()).unwrap_or_default();
            parts.sort_by(|a, b| {
                a.time_created
                    .cmp(&b.time_created)
                    .then_with(|| a.id.cmp(&b.id))
            });
            if let Some(turn) = build_v1_turn(session, msg, &parts, idx as u64) {
                turns.push(turn);
            }
        }
        let next_seq = turns.last().map_or(0, |last| last.seq.saturating_add(1));
        batches.push(ParseBatch {
            session_meta: session_meta_from_row(session),
            turns,
            next_offset: 0,
            next_seq,
        });
    }

    Ok(batches)
}

fn session_meta_from_row(row: &OpenCodeSessionRow) -> SessionMeta {
    SessionMeta {
        surface: SURFACE_ID.to_string(),
        external_id: Some(row.id.clone()),
        worktree_path: (!row.directory.is_empty()).then(|| row.directory.clone()),
        branch: None,
        title: row.title.clone().filter(|t| !t.trim().is_empty()),
        created_at: Some(millis_to_secs(row.time_created)),
        updated_at: Some(millis_to_secs(row.time_updated)),
    }
}

fn build_v2_turn(
    session: &OpenCodeSessionRow,
    msg: &OpenCodeMessageV2Row,
    parts: &[&OpenCodePartV2Row],
) -> Option<Turn> {
    let msg_json = serde_json::from_str::<Value>(&msg.data).ok();
    let role_str = msg_json
        .as_ref()
        .and_then(|v| v.get("role"))
        .and_then(Value::as_str)
        .unwrap_or(msg.msg_type.as_str());
    let role = parse_role(role_str)?;

    let mut content_parts = Vec::new();
    let mut tool_name = None;
    let mut tool_status = None;
    for part in parts {
        if let Some((text, t_name, t_status)) = extract_part_payload(&part.data) {
            content_parts.push(text);
            if tool_name.is_none() {
                tool_name = t_name;
            }
            if tool_status.is_none() {
                tool_status = t_status;
            }
        }
    }
    if content_parts.is_empty() {
        return None;
    }

    Some(Turn {
        turn_id: None,
        session_id: session.id.clone(),
        seq: msg.seq,
        role,
        content: content_parts.join("\n"),
        tool_name,
        tool_status,
        files_touched: Vec::new(),
        timestamp: millis_to_secs(msg.time_created),
    })
}

fn build_v1_turn(
    session: &OpenCodeSessionRow,
    msg: &OpenCodeMessageV1Row,
    parts: &[&OpenCodePartV1Row],
    seq: u64,
) -> Option<Turn> {
    let msg_json = serde_json::from_str::<Value>(&msg.data).ok()?;
    let role = parse_role(msg_json.get("role").and_then(Value::as_str)?)?;

    let mut content_parts = Vec::new();
    let mut tool_name = None;
    let mut tool_status = None;
    for part in parts {
        if let Some((text, t_name, t_status)) = extract_part_payload(&part.data) {
            content_parts.push(text);
            if tool_name.is_none() {
                tool_name = t_name;
            }
            if tool_status.is_none() {
                tool_status = t_status;
            }
        }
    }
    if content_parts.is_empty() {
        return None;
    }

    Some(Turn {
        turn_id: None,
        session_id: session.id.clone(),
        seq,
        role,
        content: content_parts.join("\n"),
        tool_name,
        tool_status,
        files_touched: Vec::new(),
        timestamp: millis_to_secs(msg.time_created),
    })
}

fn parse_role(role: &str) -> Option<Role> {
    match role {
        "user" => Some(Role::User),
        "assistant" => Some(Role::Assistant),
        "tool" => Some(Role::Tool),
        "system" => Some(Role::System),
        _ => None,
    }
}

fn extract_part_payload(data: &str) -> Option<(String, Option<String>, Option<ToolStatus>)> {
    let json = serde_json::from_str::<Value>(data).ok()?;
    let part_type = json.get("type").and_then(Value::as_str).unwrap_or("");
    match part_type {
        "text" => {
            let text = json.get("text").and_then(Value::as_str)?.trim();
            (!text.is_empty()).then(|| (text.to_string(), None, None))
        }
        "tool" | "tool-invocation" => {
            let tool_name = json
                .get("tool")
                .or_else(|| json.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let status = match json
                .get("state")
                .and_then(|s| s.get("status"))
                .and_then(Value::as_str)
            {
                Some("completed" | "ok") => Some(ToolStatus::Ok),
                Some("error" | "failed") => Some(ToolStatus::Error),
                _ => Some(ToolStatus::Unknown),
            };
            let output = json
                .get("state")
                .and_then(|s| s.get("output").or_else(|| s.get("error")))
                .and_then(Value::as_str)
                .or_else(|| json.get("text").and_then(Value::as_str))
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            Some((output.to_string(), tool_name, status))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEMA_FIXTURE: &str =
        include_str!("../../../fixtures/transcripts/opencode/schema-sample.sql");

    fn dump_matching_schema_fixture() -> OpenCodeDump {
        assert!(SCHEMA_FIXTURE.contains("ses_v1_0001"));
        assert!(SCHEMA_FIXTURE.contains("ses_v2_0001"));

        OpenCodeDump {
            sessions_v2: vec![OpenCodeSessionRow {
                id: "ses_v2_0001".to_string(),
                directory: "/workspace/demo-repo".to_string(),
                title: Some("Current v2 session".to_string()),
                time_created: 1_797_498_000_000,
                time_updated: 1_797_498_020_000,
            }],
            messages_v2: vec![
                OpenCodeMessageV2Row {
                    id: "msg_v2_0001".to_string(),
                    session_id: "ses_v2_0001".to_string(),
                    msg_type: "user".to_string(),
                    seq: 1,
                    time_created: 1_797_498_001_000,
                    time_updated: 1_797_498_001_000,
                    data: r#"{"role":"user"}"#.to_string(),
                },
                OpenCodeMessageV2Row {
                    id: "msg_v2_0002".to_string(),
                    session_id: "ses_v2_0001".to_string(),
                    msg_type: "assistant".to_string(),
                    seq: 2,
                    time_created: 1_797_498_005_000,
                    time_updated: 1_797_498_005_000,
                    data: r#"{"role":"assistant"}"#.to_string(),
                },
            ],
            parts_v2: vec![
                OpenCodePartV2Row {
                    message_id: "msg_v2_0001".to_string(),
                    session_id: "ses_v2_0001".to_string(),
                    ordinal: 0,
                    part_type: "text".to_string(),
                    call_id: None,
                    time_created: 1_797_498_001_000,
                    time_updated: 1_797_498_001_000,
                    data: r#"{"type":"text","text":"Verify porter unicode61 FTS5 ranking."}"#
                        .to_string(),
                },
                OpenCodePartV2Row {
                    message_id: "msg_v2_0002".to_string(),
                    session_id: "ses_v2_0001".to_string(),
                    ordinal: 0,
                    part_type: "text".to_string(),
                    call_id: None,
                    time_created: 1_797_498_005_000,
                    time_updated: 1_797_498_005_000,
                    data: r#"{"type":"text","text":"Verified: BM25 scores match expected fixture order."}"#
                        .to_string(),
                },
            ],
            sessions_v1: vec![
                OpenCodeSessionRow {
                    id: "ses_v1_0001".to_string(),
                    directory: "/workspace/demo-repo".to_string(),
                    title: Some("Legacy v1 session".to_string()),
                    time_created: 1_797_490_000_000,
                    time_updated: 1_797_490_010_000,
                },
                // Duplicate ID present in both v1 and v2 must be deduplicated in favor of v2.
                OpenCodeSessionRow {
                    id: "ses_v2_0001".to_string(),
                    directory: "/workspace/stale-v1".to_string(),
                    title: Some("Stale duplicate".to_string()),
                    time_created: 1_797_498_000_000,
                    time_updated: 1_797_498_000_000,
                },
            ],
            messages_v1: vec![OpenCodeMessageV1Row {
                id: "msg_v1_0001".to_string(),
                session_id: "ses_v1_0001".to_string(),
                time_created: 1_797_490_001_000,
                time_updated: 1_797_490_001_000,
                data: r#"{"role":"user"}"#.to_string(),
            }],
            parts_v1: vec![OpenCodePartV1Row {
                id: "prt_v1_0001".to_string(),
                message_id: "msg_v1_0001".to_string(),
                session_id: "ses_v1_0001".to_string(),
                time_created: 1_797_490_001_000,
                time_updated: 1_797_490_001_000,
                data: r#"{"type":"text","text":"Check FTS5 tokenizer config."}"#.to_string(),
            }],
        }
    }

    #[test]
    fn prefers_v2_tables_and_falls_back_to_v1_without_duplicates() -> Result<(), ParseError> {
        let batches = parse_dump(&dump_matching_schema_fixture())?;
        assert_eq!(batches.len(), 2);

        let v2 = &batches[0];
        assert_eq!(v2.session_meta.external_id.as_deref(), Some("ses_v2_0001"));
        assert_eq!(v2.session_meta.title.as_deref(), Some("Current v2 session"));
        assert_eq!(v2.session_meta.created_at, Some(1_797_498_000));
        assert_eq!(v2.turns.len(), 2);
        assert_eq!(v2.turns[0].seq, 1);
        assert_eq!(v2.turns[0].role, Role::User);
        assert_eq!(v2.turns[1].seq, 2);
        assert_eq!(v2.turns[1].role, Role::Assistant);

        let v1 = &batches[1];
        assert_eq!(v1.session_meta.external_id.as_deref(), Some("ses_v1_0001"));
        assert_eq!(v1.session_meta.title.as_deref(), Some("Legacy v1 session"));
        assert_eq!(v1.turns.len(), 1);
        assert_eq!(v1.turns[0].role, Role::User);
        assert!(v1.turns[0].content.contains("FTS5 tokenizer"));
        Ok(())
    }
}
