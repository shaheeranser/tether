//! Embedded SQLite storage engine for projects, sessions, turns, FTS5 search, and leases.

pub mod error;
pub mod external;
pub mod ingest;
pub mod leases;
pub mod query;
mod schema;
pub mod snapshot;

use std::path::{Path, PathBuf};

use rusqlite::Connection;

pub use error::StoreError;
pub use external::{
    CodexThreadMeta, OpenCodeRawMessageV1, OpenCodeRawMessageV2, OpenCodeRawPartV1,
    OpenCodeRawPartV2, OpenCodeRawSession, OpenCodeSnapshot, read_codex_thread_meta,
    read_opencode_snapshot,
};
pub use ingest::{IngestCursor, IngestSummary};
pub use query::{
    BranchLineage, DEFAULT_GET_TURNS_LIMIT, DEFAULT_SEARCH_LIMIT, MAX_GET_TURNS_LIMIT,
    MAX_SEARCH_LIMIT, SearchQuery, sanitize_fts_query,
};
pub use snapshot::{
    DEFAULT_RECENT_TURNS_LIMIT, DEFAULT_SESSIONS_LIMIT, HeadSnapshotQuery, MAX_RECENT_TURNS_LIMIT,
    MAX_SESSIONS_LIMIT, StoreCounts,
};

/// Embedded SQLite store handle owning a configured WAL/FTS5 connection.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens or creates the SQLite database at `path`, applying pragmas and migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(path).map_err(StoreError::from_sqlite)?;
        schema::initialize(&mut conn)?;
        Ok(Self { conn })
    }

    /// Resolves the default global database path per `OD-03` Option 1.
    ///
    /// Uses `$XDG_DATA_HOME/tether/tether.db` when set, otherwise
    /// `$HOME/.local/share/tether/tether.db`.
    pub fn default_db_path() -> Option<PathBuf> {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg).join("tether").join("tether.db"));
        }
        let home = std::env::var("HOME").ok()?;
        if home.is_empty() {
            return None;
        }
        Some(
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("tether")
                .join("tether.db"),
        )
    }

    /// Exposes the underlying connection to sibling crate modules.
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Exposes a mutable reference to the underlying connection for transactions.
    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    pub(crate) struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        pub(crate) fn new(prefix: &str) -> Result<Self, std::io::Error> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-store-test-{prefix}-{}-{seq}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path)?;
            Ok(Self { path })
        }

        pub(crate) fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::TempDir;
    use super::*;

    #[test]
    fn open_configures_wal_pragmas_and_is_idempotent() -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("schema")?;
        let db_path = dir.path().join("nested").join("tether.db");

        let store = Store::open(&db_path)?;

        let journal_mode: String = store
            .conn()
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        let synchronous: i64 = store
            .conn()
            .query_row("PRAGMA synchronous", [], |row| row.get(0))?;
        let busy_timeout: i64 = store
            .conn()
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;
        let foreign_keys: i64 = store
            .conn()
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
        let user_version: i64 = store
            .conn()
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;

        assert_eq!(journal_mode.to_lowercase(), "wal");
        assert_eq!(synchronous, 1); // NORMAL = 1
        assert_eq!(busy_timeout, 5000);
        assert_eq!(foreign_keys, 1);
        assert_eq!(user_version, schema::SCHEMA_VERSION);

        // Re-opening must be idempotent and preserve all tables + triggers.
        drop(store);
        let reopened = Store::open(&db_path)?;
        let tables: Vec<String> = {
            let mut stmt = reopened
                .conn()
                .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
            let rows = stmt.query_map([], |row| row.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for expected in [
            "branch_leases",
            "ingest_cursors",
            "projects",
            "sessions",
            "turns",
            "turns_fts",
        ] {
            assert!(
                tables.iter().any(|t| t == expected),
                "missing table {expected}"
            );
        }

        let triggers: Vec<String> = {
            let mut stmt = reopened
                .conn()
                .prepare("SELECT name FROM sqlite_master WHERE type = 'trigger' ORDER BY name")?;
            let rows = stmt.query_map([], |row| row.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        assert_eq!(
            triggers,
            vec!["turns_fts_ad", "turns_fts_ai", "turns_fts_au"]
        );
        Ok(())
    }
}
