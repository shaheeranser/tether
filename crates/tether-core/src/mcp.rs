//! Read-only MCP tool argument and result schemas (`tether_search`, `tether_get_turns`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::Turn;

/// Registered read-only MCP tool names exposed by `tether mcp`.
pub const MCP_TOOL_SEARCH: &str = "tether_search";
pub const MCP_TOOL_GET_TURNS: &str = "tether_get_turns";

/// Input schema for the read-only `tether_search` MCP tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TetherSearchArgs {
    /// Full-text search query evaluated against indexed session turns.
    pub query: String,
    /// Optional repository or worktree path used to scope results to a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
    /// Optional git branch override for branch-lineage filtering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Optional harness surface filter (for example `claude-code`, `codex`, `chatgpt-web`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    /// Optional maximum number of ranked hits to return.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Single BM25-ranked match returned by `tether_search`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TetherSearchHit {
    pub session_id: String,
    pub seq: u64,
    pub surface: String,
    pub branch: Option<String>,
    pub timestamp: i64,
    pub snippet: String,
    pub score: f64,
}

/// Result payload returned by `tether_search`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TetherSearchResult {
    pub hits: Vec<TetherSearchHit>,
}

/// Input schema for the read-only `tether_get_turns` MCP tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TetherGetTurnsArgs {
    /// Session identifier obtained from `HEAD.md` or `tether_search`.
    pub session_id: String,
    /// Optional inclusive starting turn sequence number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_seq: Option<u64>,
    /// Optional inclusive ending turn sequence number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_seq: Option<u64>,
    /// Optional maximum number of turns to return.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Bounded ordered turns returned by `tether_get_turns`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TetherGetTurnsResult {
    pub session_id: String,
    pub turns: Vec<Turn>,
    pub truncated: bool,
}

#[cfg(test)]
mod tests {
    use schemars::schema_for;
    use serde_json::Value;

    use super::*;

    #[test]
    fn search_args_schema_exposes_only_read_only_lookup_fields()
    -> Result<(), Box<dyn std::error::Error>> {
        let schema = serde_json::to_value(schema_for!(TetherSearchArgs))?;
        let properties = schema
            .get("properties")
            .and_then(Value::as_object)
            .ok_or("missing properties object")?;

        let mut keys: Vec<&str> = properties.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["branch", "limit", "project_path", "query", "surface"]
        );

        let required = schema
            .get("required")
            .and_then(Value::as_array)
            .ok_or("missing required array")?;
        assert_eq!(required, &vec![Value::String("query".to_string())]);
        Ok(())
    }

    #[test]
    fn get_turns_args_schema_exposes_only_read_only_lookup_fields()
    -> Result<(), Box<dyn std::error::Error>> {
        let schema = serde_json::to_value(schema_for!(TetherGetTurnsArgs))?;
        let properties = schema
            .get("properties")
            .and_then(Value::as_object)
            .ok_or("missing properties object")?;

        let mut keys: Vec<&str> = properties.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["end_seq", "limit", "session_id", "start_seq"]);

        let required = schema
            .get("required")
            .and_then(Value::as_array)
            .ok_or("missing required array")?;
        assert_eq!(required, &vec![Value::String("session_id".to_string())]);
        Ok(())
    }
}
