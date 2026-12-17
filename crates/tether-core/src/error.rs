//! Typed errors for `tether-core` serialization and NDJSON protocol framing.

use thiserror::Error;

/// Errors returned by `tether-core` domain and protocol operations.
#[derive(Debug, Error)]
pub enum CoreError {
    /// JSON serialization or deserialization failed.
    #[error("json codec error: {0}")]
    Json(#[from] serde_json::Error),

    /// An NDJSON RPC frame violated single-line framing invariants.
    #[error("invalid ndjson frame: {0}")]
    InvalidFrame(String),
}
