//! Read-only readers for external harness SQLite databases (`OD-04`, `OD-05`).
//!
//! Kept in `tether-store` so `rusqlite` stays isolated to this single crate
//! (`specs/architecture.md` §2).

use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::error::StoreError;

/// Optional git branch and working directory enriched from Codex `state_5.sqlite` (`OD-04`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodexThreadMeta {
    pub thread_id: String,
    pub cwd: Option<String>,
    pub git_branch: Option<String>,
}

/// Raw OpenCode session row (`session_v2` or legacy `session`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeRawSession {
    pub id: String,
    pub directory: String,
    pub title: Option<String>,
    pub time_created: i64,
    pub time_updated: i64,
}

/// Raw OpenCode v2 `session_message` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeRawMessageV2 {
    pub id: String,
    pub session_id: String,
    pub msg_type: String,
    pub seq: u64,
    pub time_created: i64,
    pub time_updated: i64,
    pub data: String,
}

/// Raw OpenCode v2 `session_part` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeRawPartV2 {
    pub message_id: String,
    pub session_id: String,
    pub ordinal: u64,
    pub part_type: String,
    pub call_id: Option<String>,
    pub time_created: i64,
    pub time_updated: i64,
    pub data: String,
}

/// Raw OpenCode v1 `message` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeRawMessageV1 {
    pub id: String,
    pub session_id: String,
    pub time_created: i64,
    pub time_updated: i64,
    pub data: String,
}

/// Raw OpenCode v1 `part` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeRawPartV1 {
    pub id: String,
    pub message_id: String,
    pub session_id: String,
    pub time_created: i64,
    pub time_updated: i64,
    pub data: String,
}

/// Serializable snapshot matching `tether_parsers::opencode::OpenCodeDump`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenCodeSnapshot {
    pub sessions_v2: Vec<OpenCodeRawSession>,
    pub messages_v2: Vec<OpenCodeRawMessageV2>,
    pub parts_v2: Vec<OpenCodeRawPartV2>,
    pub sessions_v1: Vec<OpenCodeRawSession>,
    pub messages_v1: Vec<OpenCodeRawMessageV1>,
    pub parts_v1: Vec<OpenCodeRawPartV1>,
}

fn open_read_only(path: &Path) -> Result<Connection, StoreError> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(StoreError::from_sqlite)?;
    conn.busy_timeout(std::time::Duration::from_millis(1_000))
        .map_err(StoreError::from_sqlite)?;
    Ok(conn)
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool, StoreError> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 LIMIT 1",
            params![name],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from_sqlite)?;
    Ok(found.is_some())
}

/// Reads `opencode.db` read-only, collecting both v2 and v1 tables when present (`OD-05`).
pub fn read_opencode_snapshot(path: &Path) -> Result<OpenCodeSnapshot, StoreError> {
    let conn = open_read_only(path)?;
    let mut snap = OpenCodeSnapshot::default();

    if table_exists(&conn, "session_v2")? {
        let mut stmt = conn
            .prepare(
                "SELECT id, COALESCE(directory, ''), title,
                        COALESCE(time_created, 0), COALESCE(time_updated, 0)
                 FROM session_v2",
            )
            .map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(OpenCodeRawSession {
                    id: r.get(0)?,
                    directory: r.get(1)?,
                    title: r.get(2)?,
                    time_created: r.get(3)?,
                    time_updated: r.get(4)?,
                })
            })
            .map_err(StoreError::from_sqlite)?;
        for row in rows {
            snap.sessions_v2.push(row.map_err(StoreError::from_sqlite)?);
        }
    }

    if table_exists(&conn, "session_message")? {
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, COALESCE(type, ''), COALESCE(seq, 0),
                        COALESCE(time_created, 0), COALESCE(time_updated, 0),
                        COALESCE(data, '{}')
                 FROM session_message",
            )
            .map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(OpenCodeRawMessageV2 {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    msg_type: r.get(2)?,
                    seq: u64::try_from(r.get::<_, i64>(3)?.max(0)).unwrap_or(0),
                    time_created: r.get(4)?,
                    time_updated: r.get(5)?,
                    data: r.get(6)?,
                })
            })
            .map_err(StoreError::from_sqlite)?;
        for row in rows {
            snap.messages_v2.push(row.map_err(StoreError::from_sqlite)?);
        }
    }

    if table_exists(&conn, "session_part")? {
        let mut stmt = conn
            .prepare(
                "SELECT message_id, session_id, COALESCE(ordinal, 0),
                        COALESCE(type, ''), call_id,
                        COALESCE(time_created, 0), COALESCE(time_updated, 0),
                        COALESCE(data, '{}')
                 FROM session_part",
            )
            .map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(OpenCodeRawPartV2 {
                    message_id: r.get(0)?,
                    session_id: r.get(1)?,
                    ordinal: u64::try_from(r.get::<_, i64>(2)?.max(0)).unwrap_or(0),
                    part_type: r.get(3)?,
                    call_id: r.get(4)?,
                    time_created: r.get(5)?,
                    time_updated: r.get(6)?,
                    data: r.get(7)?,
                })
            })
            .map_err(StoreError::from_sqlite)?;
        for row in rows {
            snap.parts_v2.push(row.map_err(StoreError::from_sqlite)?);
        }
    }

    if table_exists(&conn, "session")? {
        let mut stmt = conn
            .prepare(
                "SELECT id, COALESCE(directory, ''), title,
                        COALESCE(time_created, 0), COALESCE(time_updated, 0)
                 FROM session",
            )
            .map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(OpenCodeRawSession {
                    id: r.get(0)?,
                    directory: r.get(1)?,
                    title: r.get(2)?,
                    time_created: r.get(3)?,
                    time_updated: r.get(4)?,
                })
            })
            .map_err(StoreError::from_sqlite)?;
        for row in rows {
            snap.sessions_v1.push(row.map_err(StoreError::from_sqlite)?);
        }
    }

    if table_exists(&conn, "message")? {
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, COALESCE(time_created, 0),
                        COALESCE(time_updated, 0), COALESCE(data, '{}')
                 FROM message",
            )
            .map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(OpenCodeRawMessageV1 {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    time_created: r.get(2)?,
                    time_updated: r.get(3)?,
                    data: r.get(4)?,
                })
            })
            .map_err(StoreError::from_sqlite)?;
        for row in rows {
            snap.messages_v1.push(row.map_err(StoreError::from_sqlite)?);
        }
    }

    if table_exists(&conn, "part")? {
        let mut stmt = conn
            .prepare(
                "SELECT id, message_id, session_id, COALESCE(time_created, 0),
                        COALESCE(time_updated, 0), COALESCE(data, '{}')
                 FROM part",
            )
            .map_err(StoreError::from_sqlite)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(OpenCodeRawPartV1 {
                    id: r.get(0)?,
                    message_id: r.get(1)?,
                    session_id: r.get(2)?,
                    time_created: r.get(3)?,
                    time_updated: r.get(4)?,
                    data: r.get(5)?,
                })
            })
            .map_err(StoreError::from_sqlite)?;
        for row in rows {
            snap.parts_v1.push(row.map_err(StoreError::from_sqlite)?);
        }
    }

    Ok(snap)
}

/// Reads optional `cwd` and `git_branch` for `thread_id` from Codex `state_5.sqlite` (`OD-04`).
pub fn read_codex_thread_meta(
    state_db_path: &Path,
    thread_id: &str,
) -> Result<Option<CodexThreadMeta>, StoreError> {
    let conn = open_read_only(state_db_path)?;
    if !table_exists(&conn, "threads")? {
        return Ok(None);
    }
    conn.query_row(
        "SELECT id, cwd, git_branch FROM threads WHERE id = ?1 LIMIT 1",
        params![thread_id],
        |row| {
            Ok(CodexThreadMeta {
                thread_id: row.get(0)?,
                cwd: row.get(1)?,
                git_branch: row.get(2)?,
            })
        },
    )
    .optional()
    .map_err(StoreError::from_sqlite)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn reads_opencode_v2_and_v1_and_codex_state_read_only() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = TempDir::new("external")?;
        let oc_db = dir.path().join("opencode.db");
        {
            let conn = Connection::open(&oc_db)?;
            conn.execute_batch(
                "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
                 CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
                 CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
                 INSERT INTO session_v2 VALUES ('s-v2', '/repo', 'V2 Title', 1000, 2000);
                 INSERT INTO session_message VALUES ('m-1', 's-v2', 'user', 0, 1000, 1000, '{}');
                 INSERT INTO session_part VALUES ('m-1', 's-v2', 0, 'text', NULL, 1000, 1000, '{\"text\":\"hi\"}');",
            )?;
        }
        let snap = read_opencode_snapshot(&oc_db)?;
        assert_eq!(snap.sessions_v2.len(), 1);
        assert_eq!(snap.sessions_v2[0].id, "s-v2");
        assert_eq!(snap.messages_v2.len(), 1);
        assert_eq!(snap.parts_v2.len(), 1);

        let codex_db = dir.path().join("state_5.sqlite");
        {
            let conn = Connection::open(&codex_db)?;
            conn.execute_batch(
                "CREATE TABLE threads (id TEXT PRIMARY KEY, cwd TEXT, git_branch TEXT);
                 INSERT INTO threads VALUES ('t-1', '/repo', 'feat/codex');",
            )?;
        }
        let meta = read_codex_thread_meta(&codex_db, "t-1")?;
        assert_eq!(
            meta,
            Some(CodexThreadMeta {
                thread_id: "t-1".to_string(),
                cwd: Some("/repo".to_string()),
                git_branch: Some("feat/codex".to_string()),
            })
        );
        assert_eq!(read_codex_thread_meta(&codex_db, "missing")?, None);
        Ok(())
    }
}
