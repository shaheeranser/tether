//! Embedded SQLite DDL, connection pragmas, FTS5 triggers, and idempotent migrations.

use rusqlite::Connection;

use crate::error::StoreError;

/// Current schema version recorded in `PRAGMA user_version`.
pub(crate) const SCHEMA_VERSION: i64 = 1;

const CONNECTION_PRAGMAS: &str = "
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA busy_timeout = 5000;
PRAGMA foreign_keys = ON;
";

const MIGRATION_V1: &str = "
CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    git_common_dir TEXT UNIQUE,
    default_branch TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY,
    project_id TEXT REFERENCES projects(id),
    surface TEXT NOT NULL,
    external_id TEXT NOT NULL,
    branch TEXT,
    worktree_path TEXT,
    title TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE(surface, external_id)
);

CREATE INDEX IF NOT EXISTS idx_sessions_project_branch
    ON sessions(project_id, branch, updated_at DESC);

CREATE TABLE IF NOT EXISTS turns (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    tool_name TEXT,
    tool_status TEXT,
    files_touched_json TEXT,
    ts INTEGER NOT NULL,
    UNIQUE(session_id, seq)
);

CREATE INDEX IF NOT EXISTS idx_turns_session_seq
    ON turns(session_id, seq);

CREATE TABLE IF NOT EXISTS ingest_cursors (
    source_key TEXT PRIMARY KEY,
    surface TEXT NOT NULL,
    byte_offset INTEGER NOT NULL DEFAULT 0,
    last_seq INTEGER NOT NULL DEFAULT 0,
    mtime_ns INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS branch_leases (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    worktree_path TEXT NOT NULL,
    branch TEXT NOT NULL,
    dirty_files_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(project_id, worktree_path)
);

CREATE VIRTUAL TABLE IF NOT EXISTS turns_fts USING fts5(
    content,
    tool_name,
    content='turns',
    content_rowid='id',
    tokenize='porter unicode61'
);

CREATE TRIGGER IF NOT EXISTS turns_fts_ai AFTER INSERT ON turns BEGIN
    INSERT INTO turns_fts(rowid, content, tool_name)
    VALUES (new.id, new.content, COALESCE(new.tool_name, ''));
END;

CREATE TRIGGER IF NOT EXISTS turns_fts_ad AFTER DELETE ON turns BEGIN
    INSERT INTO turns_fts(turns_fts, rowid, content, tool_name)
    VALUES ('delete', old.id, old.content, COALESCE(old.tool_name, ''));
END;

CREATE TRIGGER IF NOT EXISTS turns_fts_au AFTER UPDATE ON turns BEGIN
    INSERT INTO turns_fts(turns_fts, rowid, content, tool_name)
    VALUES ('delete', old.id, old.content, COALESCE(old.tool_name, ''));
    INSERT INTO turns_fts(rowid, content, tool_name)
    VALUES (new.id, new.content, COALESCE(new.tool_name, ''));
END;
";

/// Applies required SQLite pragmas and idempotent schema migrations.
pub(crate) fn initialize(conn: &mut Connection) -> Result<(), StoreError> {
    conn.execute_batch(CONNECTION_PRAGMAS)
        .map_err(StoreError::from_sqlite)?;

    let current_version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(StoreError::from_sqlite)?;

    if current_version < SCHEMA_VERSION {
        let tx = conn.transaction().map_err(StoreError::from_sqlite)?;
        tx.execute_batch(MIGRATION_V1)
            .map_err(StoreError::from_sqlite)?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(StoreError::from_sqlite)?;
        tx.commit().map_err(StoreError::from_sqlite)?;
    }

    Ok(())
}
