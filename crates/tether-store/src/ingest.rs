//! Transactional idempotent ingestion for projects, sessions, turns, cursors, and linking.

use rusqlite::{OptionalExtension, Transaction, params};
use tether_core::{Project, Role, Session, ToolStatus, Turn};

use crate::Store;
use crate::error::StoreError;

/// Incremental ingestion checkpoint persisted atomically alongside captured turns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestCursor {
    pub source_key: String,
    pub surface: String,
    pub byte_offset: u64,
    pub last_seq: u64,
    pub mtime_ns: i64,
    pub updated_at: i64,
}

/// Summary returned after an idempotent batch ingestion transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestSummary {
    pub session_id: String,
    pub turns_written: usize,
}

impl Store {
    /// Inserts or updates a project keyed by `project_id`.
    pub fn upsert_project(&mut self, project: &Project) -> Result<(), StoreError> {
        self.conn()
            .execute(
                "INSERT INTO projects (id, name, git_common_dir, default_branch, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                     name = excluded.name,
                     git_common_dir = COALESCE(excluded.git_common_dir, projects.git_common_dir),
                     default_branch = excluded.default_branch",
                params![
                    project.project_id,
                    project.name,
                    project.repo_root,
                    project.default_branch,
                    project.created_at,
                ],
            )
            .map_err(StoreError::from_sqlite)?;
        Ok(())
    }

    /// Inserts or updates a session idempotently on `(surface, external_id)`.
    ///
    /// Returns the canonical `session_id` persisted in SQLite.
    pub fn upsert_session(&mut self, session: &Session) -> Result<String, StoreError> {
        let tx = self
            .conn_mut()
            .transaction()
            .map_err(StoreError::from_sqlite)?;
        let id = upsert_session_tx(&tx, session)?;
        tx.commit().map_err(StoreError::from_sqlite)?;
        Ok(id)
    }

    /// Atomically upserts a session, its turns, and an optional ingest cursor.
    pub fn ingest_turns_with_cursor(
        &mut self,
        session: &Session,
        turns: &[Turn],
        cursor: Option<&IngestCursor>,
    ) -> Result<IngestSummary, StoreError> {
        let tx = self
            .conn_mut()
            .transaction()
            .map_err(StoreError::from_sqlite)?;
        let canonical_session_id = upsert_session_tx(&tx, session)?;

        let mut turns_written = 0usize;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO turns (
                         session_id, seq, role, content, tool_name, tool_status,
                         files_touched_json, ts
                     )
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(session_id, seq) DO UPDATE SET
                         role = excluded.role,
                         content = excluded.content,
                         tool_name = excluded.tool_name,
                         tool_status = excluded.tool_status,
                         files_touched_json = excluded.files_touched_json,
                         ts = excluded.ts
                     WHERE
                         turns.role != excluded.role OR
                         turns.content != excluded.content OR
                         COALESCE(turns.tool_name, '') != COALESCE(excluded.tool_name, '') OR
                         COALESCE(turns.tool_status, '') != COALESCE(excluded.tool_status, '') OR
                         COALESCE(turns.files_touched_json, '') != COALESCE(excluded.files_touched_json, '') OR
                         turns.ts != excluded.ts",
                )
                .map_err(StoreError::from_sqlite)?;

            for turn in turns {
                let seq_i64 = i64::try_from(turn.seq).map_err(|_| {
                    StoreError::InvalidData(format!("turn seq {} exceeds i64::MAX", turn.seq))
                })?;
                let files_json = serde_json::to_string(&turn.files_touched)
                    .map_err(|err| StoreError::Json(err.to_string()))?;
                let changed = stmt
                    .execute(params![
                        canonical_session_id,
                        seq_i64,
                        role_to_str(turn.role),
                        turn.content,
                        turn.tool_name,
                        turn.tool_status.map(tool_status_to_str),
                        files_json,
                        turn.timestamp,
                    ])
                    .map_err(StoreError::from_sqlite)?;
                turns_written += changed;
            }
        }

        if let Some(cursor) = cursor {
            upsert_cursor_tx(&tx, cursor)?;
        }

        tx.commit().map_err(StoreError::from_sqlite)?;
        Ok(IngestSummary {
            session_id: canonical_session_id,
            turns_written,
        })
    }

    /// Reads the persisted ingestion cursor for `source_key`, if present.
    pub fn get_cursor(&self, source_key: &str) -> Result<Option<IngestCursor>, StoreError> {
        let row = self
            .conn()
            .query_row(
                "SELECT source_key, surface, byte_offset, last_seq, mtime_ns, updated_at
                 FROM ingest_cursors
                 WHERE source_key = ?1",
                params![source_key],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(StoreError::from_sqlite)?;

        let Some((source_key, surface, byte_offset, last_seq, mtime_ns, updated_at)) = row else {
            return Ok(None);
        };

        let byte_offset = u64::try_from(byte_offset).map_err(|_| {
            StoreError::InvalidData(format!("negative cursor byte_offset: {byte_offset}"))
        })?;
        let last_seq = u64::try_from(last_seq).map_err(|_| {
            StoreError::InvalidData(format!("negative cursor last_seq: {last_seq}"))
        })?;

        Ok(Some(IngestCursor {
            source_key,
            surface,
            byte_offset,
            last_seq,
            mtime_ns,
            updated_at,
        }))
    }

    /// Atomically binds a session (typically an unlinked global brainstorm) to `project_id`.
    ///
    /// Returns `Ok(true)` if the session existed and was updated, `Ok(false)` if not found.
    pub fn link_session(&mut self, session_id: &str, project_id: &str) -> Result<bool, StoreError> {
        let updated = self
            .conn()
            .execute(
                "UPDATE sessions SET project_id = ?1 WHERE id = ?2",
                params![project_id, session_id],
            )
            .map_err(StoreError::from_sqlite)?;
        Ok(updated > 0)
    }
}

fn upsert_session_tx(tx: &Transaction<'_>, session: &Session) -> Result<String, StoreError> {
    tx.query_row(
        "INSERT INTO sessions (
             id, project_id, surface, external_id, branch, worktree_path, title,
             created_at, updated_at
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(surface, external_id) DO UPDATE SET
             project_id = COALESCE(sessions.project_id, excluded.project_id),
             branch = COALESCE(excluded.branch, sessions.branch),
             worktree_path = COALESCE(excluded.worktree_path, sessions.worktree_path),
             title = COALESCE(excluded.title, sessions.title),
             updated_at = MAX(sessions.updated_at, excluded.updated_at)
         RETURNING id",
        params![
            session.session_id,
            session.project_id,
            session.surface,
            session.external_id,
            session.branch,
            session.worktree_path,
            session.title,
            session.created_at,
            session.updated_at,
        ],
        |row| row.get(0),
    )
    .map_err(StoreError::from_sqlite)
}

fn upsert_cursor_tx(tx: &Transaction<'_>, cursor: &IngestCursor) -> Result<(), StoreError> {
    let byte_offset = i64::try_from(cursor.byte_offset).map_err(|_| {
        StoreError::InvalidData(format!(
            "cursor byte_offset {} exceeds i64::MAX",
            cursor.byte_offset
        ))
    })?;
    let last_seq = i64::try_from(cursor.last_seq).map_err(|_| {
        StoreError::InvalidData(format!(
            "cursor last_seq {} exceeds i64::MAX",
            cursor.last_seq
        ))
    })?;

    tx.execute(
        "INSERT INTO ingest_cursors (
             source_key, surface, byte_offset, last_seq, mtime_ns, updated_at
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(source_key) DO UPDATE SET
             surface = excluded.surface,
             byte_offset = excluded.byte_offset,
             last_seq = excluded.last_seq,
             mtime_ns = excluded.mtime_ns,
             updated_at = excluded.updated_at",
        params![
            cursor.source_key,
            cursor.surface,
            byte_offset,
            last_seq,
            cursor.mtime_ns,
            cursor.updated_at,
        ],
    )
    .map_err(StoreError::from_sqlite)?;
    Ok(())
}

pub(crate) const fn role_to_str(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
        Role::System => "system",
    }
}

pub(crate) const fn tool_status_to_str(status: ToolStatus) -> &'static str {
    match status {
        ToolStatus::Ok => "ok",
        ToolStatus::Error => "error",
        ToolStatus::Unknown => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn sample_project() -> Project {
        Project {
            project_id: "proj-tether".to_string(),
            name: "tether".to_string(),
            repo_root: Some("/workspace/tether/.git".to_string()),
            default_branch: "main".to_string(),
            created_at: 1_760_000_000,
        }
    }

    fn sample_session(project_id: Option<&str>) -> Session {
        Session {
            session_id: "sess-1".to_string(),
            project_id: project_id.map(str::to_string),
            surface: "claude-code".to_string(),
            external_id: "ext-1".to_string(),
            branch: Some("main".to_string()),
            worktree_path: Some("/workspace/tether".to_string()),
            title: Some("Store design".to_string()),
            created_at: 1_760_000_010,
            updated_at: 1_760_000_020,
        }
    }

    fn sample_turns() -> Vec<Turn> {
        vec![
            Turn {
                turn_id: None,
                session_id: "sess-1".to_string(),
                seq: 0,
                role: Role::User,
                content: "Implement SQLite WAL store".to_string(),
                tool_name: None,
                tool_status: None,
                files_touched: vec![],
                timestamp: 1_760_000_011,
            },
            Turn {
                turn_id: None,
                session_id: "sess-1".to_string(),
                seq: 1,
                role: Role::Tool,
                content: "cargo test failed on FTS5 trigger".to_string(),
                tool_name: Some("bash".to_string()),
                tool_status: Some(ToolStatus::Error),
                files_touched: vec!["crates/tether-store/src/schema.rs".to_string()],
                timestamp: 1_760_000_015,
            },
        ]
    }

    #[test]
    fn re_ingesting_session_and_turns_is_idempotent_and_preserves_fts()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("ingest-idempotent")?;
        let mut store = Store::open(dir.path().join("tether.db"))?;
        let project = sample_project();
        store.upsert_project(&project)?;

        let session = sample_session(Some(&project.project_id));
        let turns = sample_turns();
        let cursor = IngestCursor {
            source_key: "claude-code:/logs/ext-1.jsonl".to_string(),
            surface: "claude-code".to_string(),
            byte_offset: 512,
            last_seq: 1,
            mtime_ns: 99_000,
            updated_at: 1_760_000_020,
        };

        let first = store.ingest_turns_with_cursor(&session, &turns, Some(&cursor))?;
        assert_eq!(first.session_id, "sess-1");
        assert_eq!(first.turns_written, 2);

        // Re-ingest same (surface, external_id) with a different caller-supplied session_id.
        let mut duplicate_session = session.clone();
        duplicate_session.session_id = "sess-duplicate-id".to_string();
        let second = store.ingest_turns_with_cursor(&duplicate_session, &turns, Some(&cursor))?;
        assert_eq!(second.session_id, "sess-1");
        assert_eq!(second.turns_written, 0);

        let session_count: i64 =
            store
                .conn()
                .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))?;
        let turn_count: i64 = store
            .conn()
            .query_row("SELECT COUNT(*) FROM turns", [], |row| row.get(0))?;
        let fts_count: i64 = store.conn().query_row(
            "SELECT COUNT(*) FROM turns_fts WHERE turns_fts MATCH 'trigger'",
            [],
            |row| row.get(0),
        )?;

        assert_eq!(session_count, 1);
        assert_eq!(turn_count, 2);
        assert_eq!(fts_count, 1);
        assert_eq!(store.get_cursor(&cursor.source_key)?, Some(cursor));
        Ok(())
    }

    #[test]
    fn link_session_binds_global_session_atomically_and_survives_reingest()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("link-session")?;
        let mut store = Store::open(dir.path().join("tether.db"))?;
        let project = sample_project();
        store.upsert_project(&project)?;

        let global_session = Session {
            session_id: "sess-web".to_string(),
            project_id: None,
            surface: "chatgpt-web".to_string(),
            external_id: "chat-42".to_string(),
            branch: None,
            worktree_path: None,
            title: Some("Architecture brainstorm".to_string()),
            created_at: 1_760_000_001,
            updated_at: 1_760_000_005,
        };
        store.upsert_session(&global_session)?;

        assert!(store.link_session("sess-web", &project.project_id)?);
        assert!(!store.link_session("sess-missing", &project.project_id)?);

        // Re-ingesting the unlinked web payload must preserve the linked project_id.
        store.upsert_session(&global_session)?;
        let linked_project: Option<String> = store.conn().query_row(
            "SELECT project_id FROM sessions WHERE id = 'sess-web'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(linked_project.as_deref(), Some("proj-tether"));
        Ok(())
    }
}
