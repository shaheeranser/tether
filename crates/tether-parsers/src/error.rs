//! Typed errors produced by stateless transcript and payload parsers.

use thiserror::Error;

/// Error returned when a transcript, archive, or ingest payload cannot be parsed.
#[derive(Debug, Error)]
pub enum ParseError {
    #[error("invalid UTF-8 input: {0}")]
    Utf8(#[from] std::str::Utf8Error),

    #[error("invalid JSON payload: {0}")]
    Json(#[from] serde_json::Error),

    #[error("zstd decompression failed: {0}")]
    Decompress(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("unsupported operation for surface '{surface}': {reason}")]
    Unsupported { surface: String, reason: String },
}
