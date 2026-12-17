//! Stateless parser for GitHub Copilot CLI `workspace.yaml` and `checkpoints/index.md`.

use tether_core::{Role, Turn};

use crate::error::ParseError;
use crate::timestamp::parse_rfc3339_secs;
use crate::{
    CursorStrategy, HarnessIngestAdapter, IngestCapability, ParseBatch, SessionMeta, StorageFormat,
};

/// Surface identifier for GitHub Copilot CLI session state.
pub const SURFACE_ID: &str = "copilot-cli";

const DISCOVERY_ROOTS: &[&str] = &["~/.copilot/session-state"];

/// Metadata parsed from `~/.copilot/session-state/<uuid>/workspace.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopilotWorkspace {
    pub id: Option<String>,
    pub cwd: Option<String>,
    pub client_name: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
}

/// Capability-driven ingestion adapter for GitHub Copilot CLI session state (per `OD-02`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CopilotCliAdapter;

impl HarnessIngestAdapter for CopilotCliAdapter {
    fn capability(&self) -> IngestCapability {
        IngestCapability {
            surface_id: SURFACE_ID,
            discovery_roots: DISCOVERY_ROOTS,
            format: StorageFormat::MarkdownYaml,
            cursor_strategy: CursorStrategy::MtimeHash,
        }
    }

    fn parse_bytes(
        &self,
        data: &[u8],
        _start_offset: u64,
        _start_seq: u64,
    ) -> Result<ParseBatch, ParseError> {
        parse_session(data, None)
    }
}

/// Parses a flat `workspace.yaml` file without requiring an external YAML dependency.
pub fn parse_workspace_yaml(data: &[u8]) -> Result<CopilotWorkspace, ParseError> {
    let text = std::str::from_utf8(data)?;
    let mut ws = CopilotWorkspace::default();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let cleaned = strip_yaml_quotes(value.trim());
        if cleaned.is_empty() {
            continue;
        }
        match key.trim() {
            "id" => ws.id = Some(cleaned.to_string()),
            "cwd" => ws.cwd = Some(cleaned.to_string()),
            "client_name" => ws.client_name = Some(cleaned.to_string()),
            "created_at" => ws.created_at = parse_rfc3339_secs(cleaned),
            "updated_at" => ws.updated_at = parse_rfc3339_secs(cleaned),
            _ => {}
        }
    }

    if ws.id.is_none() {
        return Err(ParseError::InvalidInput(
            "copilot workspace.yaml missing required 'id' field".to_string(),
        ));
    }
    Ok(ws)
}

/// Parses `checkpoints/index.md` `## ` sections into ordered checkpoint turns.
pub fn parse_checkpoints_md(
    data: &[u8],
    session_id: &str,
    timestamp: i64,
    start_seq: u64,
) -> Result<Vec<Turn>, ParseError> {
    let text = std::str::from_utf8(data)?;
    let mut turns = Vec::new();
    let mut seq = start_seq;
    let mut current_heading: Option<String> = None;
    let mut current_body: Vec<String> = Vec::new();

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if let Some(heading) = trimmed.strip_prefix("## ") {
            flush_checkpoint(
                session_id,
                timestamp,
                &mut seq,
                &mut current_heading,
                &mut current_body,
                &mut turns,
            );
            current_heading = Some(heading.trim().to_string());
        } else if current_heading.is_some() && !trimmed.is_empty() {
            current_body.push(trimmed.to_string());
        }
    }

    flush_checkpoint(
        session_id,
        timestamp,
        &mut seq,
        &mut current_heading,
        &mut current_body,
        &mut turns,
    );

    Ok(turns)
}

/// Parses Copilot CLI `workspace.yaml` paired with optional `checkpoints/index.md`.
pub fn parse_session(
    workspace_yaml: &[u8],
    checkpoints_md: Option<&[u8]>,
) -> Result<ParseBatch, ParseError> {
    let ws = parse_workspace_yaml(workspace_yaml)?;
    let external_id = ws.id.clone().unwrap_or_default();
    let timestamp = ws.updated_at.or(ws.created_at).unwrap_or(0);

    let turns = match checkpoints_md {
        Some(md) => parse_checkpoints_md(md, &external_id, timestamp, 0)?,
        None => Vec::new(),
    };
    let title = turns.first().and_then(|t| {
        t.content
            .lines()
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    });
    let next_seq = turns.len() as u64;

    Ok(ParseBatch {
        session_meta: SessionMeta {
            surface: SURFACE_ID.to_string(),
            external_id: ws.id,
            worktree_path: ws.cwd,
            branch: None,
            title,
            created_at: ws.created_at,
            updated_at: ws.updated_at,
        },
        turns,
        next_offset: workspace_yaml.len() as u64,
        next_seq,
    })
}

fn flush_checkpoint(
    session_id: &str,
    timestamp: i64,
    seq: &mut u64,
    heading: &mut Option<String>,
    body: &mut Vec<String>,
    turns: &mut Vec<Turn>,
) {
    let Some(title) = heading.take() else {
        return;
    };
    let mut content = title;
    if !body.is_empty() {
        content.push('\n');
        content.push_str(&body.join("\n"));
        body.clear();
    }
    turns.push(Turn {
        turn_id: None,
        session_id: session_id.to_string(),
        seq: *seq,
        role: Role::Assistant,
        content,
        tool_name: None,
        tool_status: None,
        files_touched: Vec::new(),
        timestamp,
    });
    *seq += 1;
}

fn strip_yaml_quotes(value: &str) -> &str {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE_YAML: &[u8] =
        include_bytes!("../../../fixtures/transcripts/copilot-cli/workspace.yaml");
    const FIXTURE_MD: &[u8] =
        include_bytes!("../../../fixtures/transcripts/copilot-cli/checkpoints-index.md");

    #[test]
    fn parses_sanitized_copilot_cli_workspace_and_checkpoints() -> Result<(), ParseError> {
        let batch = parse_session(FIXTURE_YAML, Some(FIXTURE_MD))?;

        assert_eq!(batch.session_meta.surface, "copilot-cli");
        assert_eq!(
            batch.session_meta.external_id.as_deref(),
            Some("00000000-0000-4000-8000-000000000401")
        );
        assert_eq!(
            batch.session_meta.worktree_path.as_deref(),
            Some("/workspace/demo-repo")
        );
        assert_eq!(batch.session_meta.created_at, Some(1_797_508_800));
        assert_eq!(batch.session_meta.updated_at, Some(1_797_509_100));
        assert_eq!(batch.turns.len(), 1);
        assert_eq!(batch.turns[0].seq, 0);
        assert_eq!(batch.turns[0].role, Role::Assistant);
        assert!(
            batch.turns[0]
                .content
                .contains("Initial UDS protocol framing")
        );
        assert!(batch.turns[0].content.contains("0600"));
        Ok(())
    }

    #[test]
    fn rejects_workspace_yaml_missing_id() {
        let result = parse_workspace_yaml(b"cwd: /workspace/demo-repo\n");
        assert!(matches!(result, Err(ParseError::InvalidInput(_))));
    }
}
