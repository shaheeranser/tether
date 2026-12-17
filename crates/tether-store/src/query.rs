//! FTS5 BM25 search, query sanitization, bounded turn retrieval, and branch-lineage filtering.

use rusqlite::types::Value as SqlValue;
use rusqlite::{Row, params_from_iter};
use tether_core::{Role, TetherGetTurnsResult, TetherSearchHit, ToolStatus, Turn};

use crate::Store;
use crate::error::StoreError;

/// Default and hard maximum limits for bounded store queries.
pub const DEFAULT_SEARCH_LIMIT: usize = 20;
pub const MAX_SEARCH_LIMIT: usize = 100;
pub const DEFAULT_GET_TURNS_LIMIT: usize = 50;
pub const MAX_GET_TURNS_LIMIT: usize = 200;

/// Project and git branch-lineage scope governing session visibility.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchLineage {
    /// Target project ID, or `None` to query unlinked global sessions only.
    pub project_id: Option<String>,
    /// Active branch of the querying worktree (`B`).
    pub current_branch: String,
    /// Repository default branch (`D`, e.g. `main`).
    pub default_branch: String,
    /// Branches already merged into `current_branch` (`M`).
    pub merged_ancestors: Vec<String>,
}

impl BranchLineage {
    /// Returns the deduplicated list of visible non-null branch names (`D`, `B`, and `M`).
    pub(crate) fn visible_branches(&self) -> Vec<&str> {
        let mut branches = Vec::with_capacity(2 + self.merged_ancestors.len());
        for candidate in std::iter::once(self.default_branch.as_str())
            .chain(std::iter::once(self.current_branch.as_str()))
            .chain(self.merged_ancestors.iter().map(String::as_str))
        {
            if !candidate.is_empty() && !branches.contains(&candidate) {
                branches.push(candidate);
            }
        }
        branches
    }
}

/// Parameters for a branch-scoped FTS5 search over indexed turns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub query: String,
    pub lineage: BranchLineage,
    pub surface: Option<String>,
    pub limit: usize,
}

/// Sanitizes an arbitrary user/agent search string into a safe FTS5 MATCH expression.
///
/// Quotes each whitespace-delimited token containing at least one alphanumeric character
/// so punctuation (`::`, `-`, `/`, quotes) and FTS5 operators (`OR`, `NOT`, `NEAR`)
/// never trigger SQLite FTS5 syntax errors. Returns `None` when no searchable tokens exist.
pub fn sanitize_fts_query(raw: &str) -> Option<String> {
    let mut terms = Vec::new();
    for token in raw.split_whitespace() {
        if !token.chars().any(char::is_alphanumeric) {
            continue;
        }
        let escaped = token.replace('"', "\"\"");
        terms.push(format!("\"{escaped}\""));
    }
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

impl Store {
    /// Executes a BM25-ranked FTS5 search filtered by branch-lineage visibility.
    pub fn search_turns(&self, query: &SearchQuery) -> Result<Vec<TetherSearchHit>, StoreError> {
        let Some(fts_expr) = sanitize_fts_query(&query.query) else {
            return Ok(Vec::new());
        };
        let limit = clamp_limit(query.limit, DEFAULT_SEARCH_LIMIT, MAX_SEARCH_LIMIT);

        let mut sql = String::from(
            "SELECT
                 t.session_id,
                 t.seq,
                 s.surface,
                 s.branch,
                 t.ts,
                 snippet(turns_fts, 0, '[', ']', '...', 16),
                 bm25(turns_fts) AS rank
             FROM turns_fts
             JOIN turns t ON t.id = turns_fts.rowid
             JOIN sessions s ON s.id = t.session_id
             WHERE turns_fts MATCH ?",
        );
        let mut bind_values: Vec<SqlValue> = vec![SqlValue::from(fts_expr)];

        append_lineage_predicate(&mut sql, &mut bind_values, &query.lineage);

        if let Some(surface) = &query.surface {
            sql.push_str(" AND s.surface = ?");
            bind_values.push(SqlValue::from(surface.clone()));
        }

        sql.push_str(" ORDER BY rank ASC, t.ts DESC LIMIT ?");
        bind_values.push(SqlValue::from(i64::try_from(limit).unwrap_or(i64::MAX)));

        let mut stmt = self.conn().prepare(&sql).map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map(params_from_iter(bind_values), |row| {
                let seq_i64: i64 = row.get(1)?;
                let raw_bm25: f64 = row.get(6)?;
                Ok((
                    row.get::<_, String>(0)?,
                    seq_i64,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    -raw_bm25,
                ))
            })
            .map_err(StoreError::from_sqlite)?;

        let mut hits = Vec::new();
        for row in rows {
            let (session_id, seq_i64, surface, branch, timestamp, snippet, score) =
                row.map_err(StoreError::from_sqlite)?;
            let seq = u64::try_from(seq_i64)
                .map_err(|_| StoreError::InvalidData(format!("negative turn seq: {seq_i64}")))?;
            hits.push(TetherSearchHit {
                session_id,
                seq,
                surface,
                branch,
                timestamp,
                snippet,
                score,
            });
        }
        Ok(hits)
    }

    /// Returns ordered turns for `session_id`, optionally bounded by `[start_seq, end_seq]` and `limit`.
    pub fn get_turns(
        &self,
        session_id: &str,
        start_seq: Option<u64>,
        end_seq: Option<u64>,
        limit: usize,
    ) -> Result<TetherGetTurnsResult, StoreError> {
        let bounded_limit = clamp_limit(limit, DEFAULT_GET_TURNS_LIMIT, MAX_GET_TURNS_LIMIT);

        let mut sql = String::from(
            "SELECT id, session_id, seq, role, content, tool_name, tool_status,
                    files_touched_json, ts
             FROM turns
             WHERE session_id = ?",
        );
        let mut bind_values: Vec<SqlValue> = vec![SqlValue::from(session_id.to_string())];

        if let Some(start) = start_seq {
            let start_i64 = i64::try_from(start).map_err(|_| {
                StoreError::InvalidData(format!("start_seq {start} exceeds i64::MAX"))
            })?;
            sql.push_str(" AND seq >= ?");
            bind_values.push(SqlValue::from(start_i64));
        }

        if let Some(end) = end_seq {
            let end_i64 = i64::try_from(end)
                .map_err(|_| StoreError::InvalidData(format!("end_seq {end} exceeds i64::MAX")))?;
            sql.push_str(" AND seq <= ?");
            bind_values.push(SqlValue::from(end_i64));
        }

        // Fetch one extra row to determine truncation without a second COUNT(*) query.
        let fetch_limit = bounded_limit.saturating_add(1);
        sql.push_str(" ORDER BY seq ASC LIMIT ?");
        bind_values.push(SqlValue::from(
            i64::try_from(fetch_limit).unwrap_or(i64::MAX),
        ));

        let mut stmt = self.conn().prepare(&sql).map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map(params_from_iter(bind_values), decode_turn_row)
            .map_err(StoreError::from_sqlite)?;

        let mut turns = Vec::new();
        for row in rows {
            turns.push(row.map_err(StoreError::from_sqlite)??);
        }

        let truncated = turns.len() > bounded_limit;
        if truncated {
            turns.truncate(bounded_limit);
        }

        Ok(TetherGetTurnsResult {
            session_id: session_id.to_string(),
            turns,
            truncated,
        })
    }
}

pub(crate) fn append_lineage_predicate(
    sql: &mut String,
    bind_values: &mut Vec<SqlValue>,
    lineage: &BranchLineage,
) {
    match &lineage.project_id {
        Some(project_id) => {
            sql.push_str(" AND s.project_id = ?");
            bind_values.push(SqlValue::from(project_id.clone()));
        }
        None => {
            sql.push_str(" AND s.project_id IS NULL");
        }
    }

    let visible = lineage.visible_branches();
    if visible.is_empty() {
        sql.push_str(" AND s.branch IS NULL");
    } else {
        let placeholders = vec!["?"; visible.len()].join(", ");
        sql.push_str(&format!(
            " AND (s.branch IS NULL OR s.branch IN ({placeholders}))"
        ));
        for branch in visible {
            bind_values.push(SqlValue::from(branch.to_string()));
        }
    }
}

pub(crate) fn decode_turn_row(row: &Row<'_>) -> rusqlite::Result<Result<Turn, StoreError>> {
    let turn_id: i64 = row.get(0)?;
    let session_id: String = row.get(1)?;
    let seq_i64: i64 = row.get(2)?;
    let role_str: String = row.get(3)?;
    let content: String = row.get(4)?;
    let tool_name: Option<String> = row.get(5)?;
    let tool_status_str: Option<String> = row.get(6)?;
    let files_json: Option<String> = row.get(7)?;
    let timestamp: i64 = row.get(8)?;

    Ok(build_turn(
        turn_id,
        session_id,
        seq_i64,
        &role_str,
        content,
        tool_name,
        tool_status_str.as_deref(),
        files_json.as_deref(),
        timestamp,
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_turn(
    turn_id: i64,
    session_id: String,
    seq_i64: i64,
    role_str: &str,
    content: String,
    tool_name: Option<String>,
    tool_status_str: Option<&str>,
    files_json: Option<&str>,
    timestamp: i64,
) -> Result<Turn, StoreError> {
    let seq = u64::try_from(seq_i64)
        .map_err(|_| StoreError::InvalidData(format!("negative turn seq: {seq_i64}")))?;
    let role = parse_role(role_str)?;
    let tool_status = tool_status_str.map(parse_tool_status).transpose()?;
    let files_touched = match files_json {
        Some(raw) if !raw.is_empty() => {
            serde_json::from_str(raw).map_err(|err| StoreError::Json(err.to_string()))?
        }
        _ => Vec::new(),
    };

    Ok(Turn {
        turn_id: Some(turn_id),
        session_id,
        seq,
        role,
        content,
        tool_name,
        tool_status,
        files_touched,
        timestamp,
    })
}

fn parse_role(raw: &str) -> Result<Role, StoreError> {
    match raw {
        "user" => Ok(Role::User),
        "assistant" => Ok(Role::Assistant),
        "tool" => Ok(Role::Tool),
        "system" => Ok(Role::System),
        other => Err(StoreError::InvalidData(format!(
            "unknown turn role: {other}"
        ))),
    }
}

fn parse_tool_status(raw: &str) -> Result<ToolStatus, StoreError> {
    match raw {
        "ok" => Ok(ToolStatus::Ok),
        "error" => Ok(ToolStatus::Error),
        "unknown" => Ok(ToolStatus::Unknown),
        other => Err(StoreError::InvalidData(format!(
            "unknown tool status: {other}"
        ))),
    }
}

fn clamp_limit(requested: usize, default_limit: usize, max_limit: usize) -> usize {
    if requested == 0 {
        default_limit
    } else {
        requested.min(max_limit)
    }
}

#[cfg(test)]
mod tests {
    use tether_core::{Project, Session};

    use super::*;
    use crate::test_support::TempDir;

    fn seed_lineage_fixture(store: &mut Store) -> Result<(), Box<dyn std::error::Error>> {
        store.upsert_project(&Project {
            project_id: "proj-a".to_string(),
            name: "alpha".to_string(),
            repo_root: Some("/workspace/alpha/.git".to_string()),
            default_branch: "main".to_string(),
            created_at: 100,
        })?;
        store.upsert_project(&Project {
            project_id: "proj-b".to_string(),
            name: "beta".to_string(),
            repo_root: Some("/workspace/beta/.git".to_string()),
            default_branch: "main".to_string(),
            created_at: 100,
        })?;

        let sessions = [
            ("sess-web", Some("proj-a"), "chatgpt-web", None),
            ("sess-main", Some("proj-a"), "claude-code", Some("main")),
            ("sess-merged", Some("proj-a"), "codex", Some("feat/merged")),
            (
                "sess-current",
                Some("proj-a"),
                "claude-code",
                Some("feat/current"),
            ),
            (
                "sess-sibling",
                Some("proj-a"),
                "codex",
                Some("feat/sibling-unmerged"),
            ),
            (
                "sess-other-proj",
                Some("proj-b"),
                "claude-code",
                Some("main"),
            ),
            ("sess-global", None, "chatgpt-web", None),
        ];

        for (idx, (id, project_id, surface, branch)) in sessions.iter().enumerate() {
            let session = Session {
                session_id: (*id).to_string(),
                project_id: project_id.map(str::to_string),
                surface: (*surface).to_string(),
                external_id: format!("ext-{id}"),
                branch: branch.map(str::to_string),
                worktree_path: None,
                title: Some(format!("Title for {id}")),
                created_at: 1_000 + i64::try_from(idx)?,
                updated_at: 2_000 + i64::try_from(idx)?,
            };
            let turn = Turn {
                turn_id: None,
                session_id: (*id).to_string(),
                seq: 0,
                role: Role::User,
                content: format!("Shared keyword tether_core::model in {id}"),
                tool_name: None,
                tool_status: None,
                files_touched: vec![],
                timestamp: 2_000 + i64::try_from(idx)?,
            };
            store.ingest_turns_with_cursor(&session, &[turn], None)?;
        }
        Ok(())
    }

    #[test]
    fn branch_lineage_filter_excludes_unmerged_sibling_and_other_projects()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("lineage-search")?;
        let mut store = Store::open(dir.path().join("tether.db"))?;
        seed_lineage_fixture(&mut store)?;

        let cases = [
            (
                "project_feature_branch",
                BranchLineage {
                    project_id: Some("proj-a".to_string()),
                    current_branch: "feat/current".to_string(),
                    default_branch: "main".to_string(),
                    merged_ancestors: vec!["feat/merged".to_string()],
                },
                vec!["sess-current", "sess-main", "sess-merged", "sess-web"],
            ),
            (
                "project_main_branch",
                BranchLineage {
                    project_id: Some("proj-a".to_string()),
                    current_branch: "main".to_string(),
                    default_branch: "main".to_string(),
                    merged_ancestors: vec![],
                },
                vec!["sess-main", "sess-web"],
            ),
            (
                "global_unlinked_scope",
                BranchLineage {
                    project_id: None,
                    current_branch: String::new(),
                    default_branch: String::new(),
                    merged_ancestors: vec![],
                },
                vec!["sess-global"],
            ),
        ];

        for (name, lineage, expected_ids) in cases {
            let hits = store.search_turns(&SearchQuery {
                query: "keyword".to_string(),
                lineage,
                surface: None,
                limit: 20,
            })?;
            let mut actual_ids: Vec<String> = hits.into_iter().map(|h| h.session_id).collect();
            actual_ids.sort();
            assert_eq!(actual_ids, expected_ids, "case {name} failed");
        }
        Ok(())
    }

    #[test]
    fn fts_sanitization_handles_punctuation_and_malformed_queries_gracefully()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("fts-sanitize")?;
        let mut store = Store::open(dir.path().join("tether.db"))?;
        seed_lineage_fixture(&mut store)?;

        let lineage = BranchLineage {
            project_id: Some("proj-a".to_string()),
            current_branch: "feat/current".to_string(),
            default_branch: "main".to_string(),
            merged_ancestors: vec![],
        };

        // Punctuation-heavy query matches without FTS5 syntax error.
        let hits = store.search_turns(&SearchQuery {
            query: "tether_core::model".to_string(),
            lineage: lineage.clone(),
            surface: Some("claude-code".to_string()),
            limit: 1,
        })?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].surface, "claude-code");

        // Malformed FTS5 operator strings must return Ok, never Err.
        for malformed in [
            "",
            "   ",
            "--- /// :::",
            "\"unclosed quote",
            "NOT AND OR NEAR/2",
            "keyword (unbalanced",
        ] {
            let result = store.search_turns(&SearchQuery {
                query: malformed.to_string(),
                lineage: lineage.clone(),
                surface: None,
                limit: 10,
            });
            assert!(result.is_ok(), "query {malformed:?} should not error");
        }
        Ok(())
    }

    #[test]
    fn get_turns_respects_seq_bounds_and_sets_truncated_flag()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("get-turns")?;
        let mut store = Store::open(dir.path().join("tether.db"))?;

        let session = Session {
            session_id: "sess-turns".to_string(),
            project_id: None,
            surface: "codex".to_string(),
            external_id: "ext-turns".to_string(),
            branch: None,
            worktree_path: None,
            title: None,
            created_at: 100,
            updated_at: 200,
        };
        let turns: Vec<Turn> = (0..5)
            .map(|seq| Turn {
                turn_id: None,
                session_id: "sess-turns".to_string(),
                seq,
                role: Role::User,
                content: format!("turn {seq}"),
                tool_name: None,
                tool_status: None,
                files_touched: vec![format!("file_{seq}.rs")],
                timestamp: 100 + i64::try_from(seq).unwrap_or(0),
            })
            .collect();
        store.ingest_turns_with_cursor(&session, &turns, None)?;

        let page = store.get_turns("sess-turns", Some(1), Some(4), 2)?;
        assert_eq!(page.session_id, "sess-turns");
        assert!(page.truncated);
        let seqs: Vec<u64> = page.turns.iter().map(|t| t.seq).collect();
        assert_eq!(seqs, vec![1, 2]);
        assert_eq!(page.turns[0].files_touched, vec!["file_1.rs"]);

        let full_range = store.get_turns("sess-turns", Some(3), Some(4), 10)?;
        assert!(!full_range.truncated);
        let seqs: Vec<u64> = full_range.turns.iter().map(|t| t.seq).collect();
        assert_eq!(seqs, vec![3, 4]);
        Ok(())
    }
}
