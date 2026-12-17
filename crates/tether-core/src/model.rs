//! Pure domain intermediate representation shared across all Tether crates.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Default character ceiling for `.tether/HEAD.md` (700-1,000 tokens target).
pub const DEFAULT_HEAD_MAX_CHARS: usize = 3_600;

/// Canonical project identity shared across all worktrees of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub project_id: String,
    pub name: String,
    pub repo_root: Option<String>,
    pub default_branch: String,
    pub created_at: i64,
}

/// A single AI conversation captured from a local harness or web/desktop bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub session_id: String,
    pub project_id: Option<String>,
    pub surface: String,
    pub external_id: String,
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    pub title: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Speaker or execution role of a captured turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    Tool,
    System,
}

/// Execution outcome for a tool invocation turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Ok,
    Error,
    Unknown,
}

/// An ordered message or tool event within a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Turn {
    pub turn_id: Option<i64>,
    pub session_id: String,
    pub seq: u64,
    pub role: Role,
    pub content: String,
    pub tool_name: Option<String>,
    pub tool_status: Option<ToolStatus>,
    #[serde(default)]
    pub files_touched: Vec<String>,
    pub timestamp: i64,
}

/// Active dirty-file lease for a git worktree used to detect sibling collisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchLease {
    pub project_id: String,
    pub worktree_path: String,
    pub branch: String,
    #[serde(default)]
    pub dirty_files: Vec<String>,
    pub updated_at: i64,
}

/// File-edit overlap between the current worktree and an active sibling worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiblingCollision {
    pub worktree_path: String,
    pub branch: String,
    #[serde(default)]
    pub colliding_files: Vec<String>,
}

/// Compact one-line session entry included in the compiled `HEAD.md` catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub session_id: String,
    pub surface: String,
    pub branch: Option<String>,
    pub updated_at: i64,
    pub title: String,
}

/// Branch-scoped storage snapshot consumed by `tether-compiler`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadSnapshot {
    pub project: Option<Project>,
    #[serde(default)]
    pub sibling_collisions: Vec<SiblingCollision>,
    #[serde(default)]
    pub recent_turns: Vec<Turn>,
    #[serde(default)]
    pub sessions: Vec<SessionSummary>,
}

/// Point-in-time git worktree state consumed by `tether-compiler`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitState {
    pub repo_name: String,
    pub branch: String,
    pub head_short_sha: String,
    #[serde(default)]
    pub dirty_files: Vec<String>,
    #[serde(default)]
    pub untracked_files: Vec<String>,
}

/// Deterministic character budget governing `.tether/HEAD.md` rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenBudget {
    pub max_chars: usize,
}

impl Default for TokenBudget {
    fn default() -> Self {
        Self {
            max_chars: DEFAULT_HEAD_MAX_CHARS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_types_round_trip_losslessly() -> Result<(), Box<dyn std::error::Error>> {
        let project = Project {
            project_id: "proj-001".to_string(),
            name: "tether".to_string(),
            repo_root: Some("/workspace/tether".to_string()),
            default_branch: "main".to_string(),
            created_at: 1_760_000_000,
        };
        let session = Session {
            session_id: "sess-001".to_string(),
            project_id: Some(project.project_id.clone()),
            surface: "claude-code".to_string(),
            external_id: "ext-abc".to_string(),
            branch: Some("feat/store".to_string()),
            worktree_path: Some("/workspace/tether-wt".to_string()),
            title: Some("Implement SQLite store".to_string()),
            created_at: 1_760_000_100,
            updated_at: 1_760_000_200,
        };
        let turn = Turn {
            turn_id: Some(42),
            session_id: session.session_id.clone(),
            seq: 3,
            role: Role::Tool,
            content: "cargo test failed".to_string(),
            tool_name: Some("bash".to_string()),
            tool_status: Some(ToolStatus::Error),
            files_touched: vec!["crates/tether-store/src/lib.rs".to_string()],
            timestamp: 1_760_000_150,
        };
        let lease = BranchLease {
            project_id: project.project_id.clone(),
            worktree_path: "/workspace/tether-wt2".to_string(),
            branch: "feat/parsers".to_string(),
            dirty_files: vec!["Cargo.toml".to_string()],
            updated_at: 1_760_000_180,
        };
        let snapshot = HeadSnapshot {
            project: Some(project.clone()),
            sibling_collisions: vec![SiblingCollision {
                worktree_path: lease.worktree_path.clone(),
                branch: lease.branch.clone(),
                colliding_files: lease.dirty_files.clone(),
            }],
            recent_turns: vec![turn.clone()],
            sessions: vec![SessionSummary {
                session_id: session.session_id.clone(),
                surface: session.surface.clone(),
                branch: session.branch.clone(),
                updated_at: session.updated_at,
                title: "Implement SQLite store".to_string(),
            }],
        };
        let git = GitState {
            repo_name: "tether".to_string(),
            branch: "feat/store".to_string(),
            head_short_sha: "a31a8d3".to_string(),
            dirty_files: vec!["Cargo.toml".to_string()],
            untracked_files: vec!["notes.tmp".to_string()],
        };
        let budget = TokenBudget::default();

        assert_eq!(
            serde_json::from_str::<Project>(&serde_json::to_string(&project)?)?,
            project
        );
        assert_eq!(
            serde_json::from_str::<Session>(&serde_json::to_string(&session)?)?,
            session
        );
        assert_eq!(
            serde_json::from_str::<Turn>(&serde_json::to_string(&turn)?)?,
            turn
        );
        assert_eq!(
            serde_json::from_str::<BranchLease>(&serde_json::to_string(&lease)?)?,
            lease
        );
        assert_eq!(
            serde_json::from_str::<HeadSnapshot>(&serde_json::to_string(&snapshot)?)?,
            snapshot
        );
        assert_eq!(
            serde_json::from_str::<GitState>(&serde_json::to_string(&git)?)?,
            git
        );
        assert_eq!(
            serde_json::from_str::<TokenBudget>(&serde_json::to_string(&budget)?)?,
            budget
        );
        assert_eq!(budget.max_chars, 3_600);
        Ok(())
    }

    #[test]
    fn enum_variants_serialize_with_deterministic_snake_case()
    -> Result<(), Box<dyn std::error::Error>> {
        let role_cases = [
            (Role::User, "\"user\""),
            (Role::Assistant, "\"assistant\""),
            (Role::Tool, "\"tool\""),
            (Role::System, "\"system\""),
        ];
        for (role, expected) in role_cases {
            assert_eq!(serde_json::to_string(&role)?, expected);
            assert_eq!(serde_json::from_str::<Role>(expected)?, role);
        }

        let status_cases = [
            (ToolStatus::Ok, "\"ok\""),
            (ToolStatus::Error, "\"error\""),
            (ToolStatus::Unknown, "\"unknown\""),
        ];
        for (status, expected) in status_cases {
            assert_eq!(serde_json::to_string(&status)?, expected);
            assert_eq!(serde_json::from_str::<ToolStatus>(expected)?, status);
        }
        Ok(())
    }
}
