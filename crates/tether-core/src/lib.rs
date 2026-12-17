//! Pure domain IR, UDS NDJSON RPC frames, and read-only MCP schemas for Tether.

pub mod mcp;
pub mod model;

pub use mcp::{
    MCP_TOOL_GET_TURNS, MCP_TOOL_SEARCH, TetherGetTurnsArgs, TetherGetTurnsResult,
    TetherSearchArgs, TetherSearchHit, TetherSearchResult,
};
pub use model::{
    BranchLease, DEFAULT_HEAD_MAX_CHARS, GitState, HeadSnapshot, Project, Role, Session,
    SessionSummary, SiblingCollision, TokenBudget, ToolStatus, Turn,
};
