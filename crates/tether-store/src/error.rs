//! Typed errors for `tether-store` SQLite persistence, queries, and leases.

use thiserror::Error;

/// Errors returned by `tether-store` operations.
#[derive(Debug, Error)]
pub enum StoreError {
    /// SQLite reported a busy or locked database after exhausting `busy_timeout`.
    #[error("sqlite database busy: {0}")]
    Busy(String),

    /// Underlying SQLite error.
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// Filesystem error while preparing the database parent directory.
    #[error("store io error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON codec error for serialized column payloads (e.g. `files_touched_json`).
    #[error("json codec error: {0}")]
    Json(String),

    /// Invalid or unrecognized enum/column value encountered in SQLite.
    #[error("corrupt store data: {0}")]
    InvalidData(String),

    /// Requested entity was not found.
    #[error("not found: {0}")]
    NotFound(String),
}

impl StoreError {
    /// Maps a `rusqlite::Error`, surfacing lock/busy timeouts as `StoreError::Busy`.
    pub(crate) fn from_sqlite(err: rusqlite::Error) -> Self {
        match &err {
            rusqlite::Error::SqliteFailure(code, _)
                if matches!(
                    code.code,
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                ) =>
            {
                Self::Busy(err.to_string())
            }
            _ => Self::Sqlite(err),
        }
    }
}
