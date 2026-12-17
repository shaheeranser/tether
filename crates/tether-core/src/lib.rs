//! Pure domain IR, UDS NDJSON RPC frames, and read-only MCP schemas for Tether.

pub mod model;

pub use model::{
    BranchLease, DEFAULT_HEAD_MAX_CHARS, GitState, HeadSnapshot, Project, Role, Session,
    SessionSummary, SiblingCollision, TokenBudget, ToolStatus, Turn,
};
