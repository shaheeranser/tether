//! Deterministic branch-scoped `HeadSnapshot` assembly for `tether-compiler`.

use rusqlite::types::Value as SqlValue;
use rusqlite::{OptionalExtension, params, params_from_iter};
use tether_core::{HeadSnapshot, Project, SessionSummary, Turn};

use crate::Store;
use crate::error::StoreError;
use crate::query::{BranchLineage, append_lineage_predicate, decode_turn_row};

/// Default and hard maximum bounds for `load_head_snapshot`.
pub const DEFAULT_RECENT_TURNS_LIMIT: usize = 20;
pub const MAX_RECENT_TURNS_LIMIT: usize = 100;
pub const DEFAULT_SESSIONS_LIMIT: usize = 20;
pub const MAX_SESSIONS_LIMIT: usize = 100;
const FALLBACK_TITLE_MAX_CHARS: usize = 80;

/// Aggregate row counts returned for `status` RPC diagnostics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoreCounts {
    pub projects: u64,
    pub sessions: u64,
    pub turns: u64,
}

/// Request parameters for assembling a deterministic `HeadSnapshot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadSnapshotQuery {
    pub lineage: BranchLineage,
    pub current_worktree_path: Option<String>,
    pub current_dirty_files: Vec<String>,
    pub recent_turns_limit: usize,
    pub sessions_limit: usize,
}

impl Store {
    /// Returns aggregate counts of stored projects, sessions, and turns.
    pub fn counts(&self) -> Result<StoreCounts, StoreError> {
        let projects = count_table(self.conn(), "projects")?;
        let sessions = count_table(self.conn(), "sessions")?;
        let turns = count_table(self.conn(), "turns")?;
        Ok(StoreCounts {
            projects,
            sessions,
            turns,
        })
    }

    /// Looks up a registered project by its canonical `git_common_dir` path.
    pub fn find_project_by_git_common_dir(
        &self,
        git_common_dir: &str,
    ) -> Result<Option<Project>, StoreError> {
        self.conn()
            .query_row(
                "SELECT id, name, git_common_dir, default_branch, created_at
                 FROM projects
                 WHERE git_common_dir = ?1",
                params![git_common_dir],
                |row| {
                    Ok(Project {
                        project_id: row.get(0)?,
                        name: row.get(1)?,
                        repo_root: row.get(2)?,
                        default_branch: row.get(3)?,
                        created_at: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from_sqlite)
    }

    /// Lists recent sessions globally or restricted to unlinked pre-repo sessions.
    pub fn list_sessions(
        &self,
        unlinked_only: bool,
        requested_limit: usize,
    ) -> Result<Vec<SessionSummary>, StoreError> {
        let limit = clamp_limit(requested_limit, DEFAULT_SESSIONS_LIMIT, MAX_SESSIONS_LIMIT);
        let filter = if unlinked_only {
            "WHERE s.project_id IS NULL"
        } else {
            ""
        };
        let sql = format!(
            "SELECT
                 s.id,
                 s.surface,
                 s.branch,
                 s.updated_at,
                 s.title,
                 (
                     SELECT t.content
                     FROM turns t
                     WHERE t.session_id = s.id AND t.role = 'user'
                     ORDER BY t.seq ASC
                     LIMIT 1
                 ) AS first_user_prompt
             FROM sessions s
             {filter}
             ORDER BY s.updated_at DESC, s.id ASC
             LIMIT ?1"
        );
        let mut stmt = self.conn().prepare(&sql).map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map(params![i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })
            .map_err(StoreError::from_sqlite)?;

        let mut summaries = Vec::new();
        for row in rows {
            let (session_id, surface, branch, updated_at, title, first_user_prompt) =
                row.map_err(StoreError::from_sqlite)?;
            summaries.push(SessionSummary {
                session_id,
                surface,
                branch,
                updated_at,
                title: resolve_session_title(title.as_deref(), first_user_prompt.as_deref()),
            });
        }
        Ok(summaries)
    }

    /// Assembles a deterministic `HeadSnapshot` filtered by branch-lineage visibility.
    pub fn load_head_snapshot(&self, req: &HeadSnapshotQuery) -> Result<HeadSnapshot, StoreError> {
        let project = match &req.lineage.project_id {
            Some(project_id) => self.load_project(project_id)?,
            None => None,
        };

        let sibling_collisions = match (&req.lineage.project_id, &req.current_worktree_path) {
            (Some(project_id), Some(worktree_path)) => {
                self.find_sibling_collisions(project_id, worktree_path, &req.current_dirty_files)?
            }
            _ => Vec::new(),
        };

        let recent_turns = self.load_recent_turns(&req.lineage, req.recent_turns_limit)?;
        let sessions = self.load_session_catalog(&req.lineage, req.sessions_limit)?;

        Ok(HeadSnapshot {
            project,
            sibling_collisions,
            recent_turns,
            sessions,
        })
    }

    fn load_project(&self, project_id: &str) -> Result<Option<Project>, StoreError> {
        self.conn()
            .query_row(
                "SELECT id, name, git_common_dir, default_branch, created_at
                 FROM projects
                 WHERE id = ?1",
                params![project_id],
                |row| {
                    Ok(Project {
                        project_id: row.get(0)?,
                        name: row.get(1)?,
                        repo_root: row.get(2)?,
                        default_branch: row.get(3)?,
                        created_at: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from_sqlite)
    }

    fn load_recent_turns(
        &self,
        lineage: &BranchLineage,
        requested_limit: usize,
    ) -> Result<Vec<Turn>, StoreError> {
        let limit = clamp_limit(
            requested_limit,
            DEFAULT_RECENT_TURNS_LIMIT,
            MAX_RECENT_TURNS_LIMIT,
        );

        let mut sql = String::from(
            "SELECT t.id, t.session_id, t.seq, t.role, t.content, t.tool_name,
                    t.tool_status, t.files_touched_json, t.ts
             FROM turns t
             JOIN sessions s ON s.id = t.session_id
             WHERE 1 = 1",
        );
        let mut bind_values: Vec<SqlValue> = Vec::new();
        append_lineage_predicate(&mut sql, &mut bind_values, lineage);

        sql.push_str(" ORDER BY t.ts DESC, t.seq DESC, t.id DESC LIMIT ?");
        bind_values.push(SqlValue::from(i64::try_from(limit).unwrap_or(i64::MAX)));

        let mut stmt = self.conn().prepare(&sql).map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map(params_from_iter(bind_values), decode_turn_row)
            .map_err(StoreError::from_sqlite)?;

        let mut turns = Vec::new();
        for row in rows {
            turns.push(row.map_err(StoreError::from_sqlite)??);
        }
        // Reverse into chronological order so the compiler renders the tail naturally.
        turns.reverse();
        Ok(turns)
    }

    fn load_session_catalog(
        &self,
        lineage: &BranchLineage,
        requested_limit: usize,
    ) -> Result<Vec<SessionSummary>, StoreError> {
        let limit = clamp_limit(requested_limit, DEFAULT_SESSIONS_LIMIT, MAX_SESSIONS_LIMIT);

        let mut sql = String::from(
            "SELECT
                 s.id,
                 s.surface,
                 s.branch,
                 s.updated_at,
                 s.title,
                 (
                     SELECT t.content
                     FROM turns t
                     WHERE t.session_id = s.id AND t.role = 'user'
                     ORDER BY t.seq ASC
                     LIMIT 1
                 ) AS first_user_prompt
             FROM sessions s
             WHERE 1 = 1",
        );
        let mut bind_values: Vec<SqlValue> = Vec::new();
        append_lineage_predicate(&mut sql, &mut bind_values, lineage);

        sql.push_str(" ORDER BY s.updated_at DESC, s.id ASC LIMIT ?");
        bind_values.push(SqlValue::from(i64::try_from(limit).unwrap_or(i64::MAX)));

        let mut stmt = self.conn().prepare(&sql).map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map(params_from_iter(bind_values), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })
            .map_err(StoreError::from_sqlite)?;

        let mut summaries = Vec::new();
        for row in rows {
            let (session_id, surface, branch, updated_at, title, first_user_prompt) =
                row.map_err(StoreError::from_sqlite)?;
            let resolved_title =
                resolve_session_title(title.as_deref(), first_user_prompt.as_deref());
            summaries.push(SessionSummary {
                session_id,
                surface,
                branch,
                updated_at,
                title: resolved_title,
            });
        }
        Ok(summaries)
    }
}

fn count_table(conn: &rusqlite::Connection, table: &str) -> Result<u64, StoreError> {
    let sql = match table {
        "projects" => "SELECT COUNT(*) FROM projects",
        "sessions" => "SELECT COUNT(*) FROM sessions",
        "turns" => "SELECT COUNT(*) FROM turns",
        other => {
            return Err(StoreError::InvalidData(format!(
                "unsupported count table: {other}"
            )));
        }
    };
    let count: i64 = conn
        .query_row(sql, [], |row| row.get(0))
        .map_err(StoreError::from_sqlite)?;
    u64::try_from(count)
        .map_err(|_| StoreError::InvalidData(format!("negative row count in {table}: {count}")))
}

fn resolve_session_title(title: Option<&str>, first_user_prompt: Option<&str>) -> String {
    if let Some(title) = title.map(str::trim).filter(|s| !s.is_empty()) {
        return title.to_string();
    }
    if let Some(prompt) = first_user_prompt {
        let single_line: String = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
        if !single_line.is_empty() {
            return truncate_chars(&single_line, FALLBACK_TITLE_MAX_CHARS);
        }
    }
    "(untitled)".to_string()
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let prefix: String = text.chars().take(max_chars.saturating_sub(3)).collect();
    format!("{prefix}...")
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
    use tether_core::{BranchLease, Role, Session, ToolStatus};

    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn load_head_snapshot_enforces_lineage_collisions_and_determinism()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("head-snapshot")?;
        let mut store = Store::open(dir.path().join("tether.db"))?;

        let project = Project {
            project_id: "proj-1".to_string(),
            name: "tether".to_string(),
            repo_root: Some("/workspace/tether/.git".to_string()),
            default_branch: "main".to_string(),
            created_at: 100,
        };
        store.upsert_project(&project)?;

        // Visible: linked web session (untitled -> falls back to first user prompt).
        let web_session = Session {
            session_id: "sess-web".to_string(),
            project_id: Some("proj-1".to_string()),
            surface: "chatgpt-web".to_string(),
            external_id: "web-1".to_string(),
            branch: None,
            worktree_path: None,
            title: None,
            created_at: 200,
            updated_at: 210,
        };
        store.ingest_turns_with_cursor(
            &web_session,
            &[Turn {
                turn_id: None,
                session_id: "sess-web".to_string(),
                seq: 0,
                role: Role::User,
                content: "Design\nbranch lineage\nfiltering".to_string(),
                tool_name: None,
                tool_status: None,
                files_touched: vec![],
                timestamp: 205,
            }],
            None,
        )?;

        // Visible: current branch session with error turn.
        let current_session = Session {
            session_id: "sess-cur".to_string(),
            project_id: Some("proj-1".to_string()),
            surface: "claude-code".to_string(),
            external_id: "cc-1".to_string(),
            branch: Some("feat/store".to_string()),
            worktree_path: Some("/workspace/wt-store".to_string()),
            title: Some("Implement store".to_string()),
            created_at: 300,
            updated_at: 320,
        };
        store.ingest_turns_with_cursor(
            &current_session,
            &[Turn {
                turn_id: None,
                session_id: "sess-cur".to_string(),
                seq: 0,
                role: Role::Tool,
                content: "cargo test failed".to_string(),
                tool_name: Some("bash".to_string()),
                tool_status: Some(ToolStatus::Error),
                files_touched: vec!["Cargo.toml".to_string()],
                timestamp: 315,
            }],
            None,
        )?;

        // Excluded: unmerged sibling branch session.
        let sibling_session = Session {
            session_id: "sess-sib".to_string(),
            project_id: Some("proj-1".to_string()),
            surface: "codex".to_string(),
            external_id: "cx-1".to_string(),
            branch: Some("feat/parsers".to_string()),
            worktree_path: Some("/workspace/wt-parsers".to_string()),
            title: Some("Unmerged sibling".to_string()),
            created_at: 400,
            updated_at: 410,
        };
        store.ingest_turns_with_cursor(
            &sibling_session,
            &[Turn {
                turn_id: None,
                session_id: "sess-sib".to_string(),
                seq: 0,
                role: Role::User,
                content: "Should never leak into feat/store snapshot".to_string(),
                tool_name: None,
                tool_status: None,
                files_touched: vec![],
                timestamp: 405,
            }],
            None,
        )?;

        // Sibling worktree lease colliding on Cargo.toml.
        store.upsert_branch_lease(&BranchLease {
            project_id: "proj-1".to_string(),
            worktree_path: "/workspace/wt-parsers".to_string(),
            branch: "feat/parsers".to_string(),
            dirty_files: vec!["Cargo.toml".to_string()],
            updated_at: 420,
        })?;

        let query = HeadSnapshotQuery {
            lineage: BranchLineage {
                project_id: Some("proj-1".to_string()),
                current_branch: "feat/store".to_string(),
                default_branch: "main".to_string(),
                merged_ancestors: vec![],
            },
            current_worktree_path: Some("/workspace/wt-store".to_string()),
            current_dirty_files: vec!["Cargo.toml".to_string()],
            recent_turns_limit: 10,
            sessions_limit: 10,
        };

        let first = store.load_head_snapshot(&query)?;
        let second = store.load_head_snapshot(&query)?;
        assert_eq!(first, second);

        assert_eq!(first.project.as_ref(), Some(&project));
        assert_eq!(first.sibling_collisions.len(), 1);
        assert_eq!(first.sibling_collisions[0].branch, "feat/parsers");

        let turn_sessions: Vec<&str> = first
            .recent_turns
            .iter()
            .map(|t| t.session_id.as_str())
            .collect();
        assert_eq!(turn_sessions, vec!["sess-web", "sess-cur"]);

        let catalog_ids: Vec<&str> = first
            .sessions
            .iter()
            .map(|s| s.session_id.as_str())
            .collect();
        assert_eq!(catalog_ids, vec!["sess-cur", "sess-web"]);
        assert_eq!(first.sessions[1].title, "Design branch lineage filtering");

        let counts = store.counts()?;
        assert_eq!(
            counts,
            StoreCounts {
                projects: 1,
                sessions: 3,
                turns: 3,
            }
        );
        assert_eq!(
            store.find_project_by_git_common_dir("/workspace/tether/.git")?,
            Some(project)
        );
        assert_eq!(
            store.find_project_by_git_common_dir("/workspace/missing/.git")?,
            None
        );
        Ok(())
    }
}
