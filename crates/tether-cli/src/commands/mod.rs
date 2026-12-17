//! Thin CLI subcommand handlers (`init`, `link`, `head`, `status`).

pub mod head;
pub mod init;
pub mod link;
pub mod status;

use std::io;
use std::path::PathBuf;

use thiserror::Error;

use crate::adapters::AdapterError;
use crate::client::ClientError;
use crate::mcp::McpServerError;
use crate::repo::RepoError;

/// Shared error type returned by `tether` CLI subcommand handlers.
#[derive(Debug, Error)]
pub enum CommandError {
    #[error("{0}")]
    Repo(#[from] RepoError),
    #[error("{0}")]
    Adapter(#[from] AdapterError),
    #[error("{0}")]
    Client(#[from] ClientError),
    #[error("{0}")]
    Mcp(#[from] McpServerError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("cannot determine socket path: set XDG_RUNTIME_DIR, HOME, or --socket")]
    MissingSocketPath,
    #[error("fallback HEAD file not found at {0}")]
    FallbackHeadMissing(PathBuf),
}
