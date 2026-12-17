//! Golden snapshot and byte-for-byte determinism tests for `tether-compiler`.

use tether_compiler::{RuleProjectionTarget, char_len, compile_head, render_rule_projection};
use tether_core::{
    GitState, HeadSnapshot, Project, Role, SessionSummary, SiblingCollision, TokenBudget,
    ToolStatus, Turn,
};

fn base_project() -> Project {
    Project {
        project_id: "proj-tether".to_string(),
        name: "tether".to_string(),
        repo_root: Some("/workspace/tether/.git".to_string()),
        default_branch: "main".to_string(),
        created_at: 1_760_000_000,
    }
}

fn base_git() -> GitState {
    GitState {
        repo_name: "tether".to_string(),
        branch: "feat/compiler".to_string(),
        head_short_sha: "5adeebb".to_string(),
        dirty_files: vec![
            "crates/tether-compiler/src/lib.rs".to_string(),
            "Cargo.toml".to_string(),
        ],
        untracked_files: vec!["crates/tether-compiler/src/budget.rs".to_string()],
    }
}

fn sample_turn(
    session_id: &str,
    seq: u64,
    role: Role,
    content: &str,
    tool_name: Option<&str>,
    tool_status: Option<ToolStatus>,
) -> Turn {
    Turn {
        turn_id: Some(i64::try_from(seq).unwrap_or(0)),
        session_id: session_id.to_string(),
        seq,
        role,
        content: content.to_string(),
        tool_name: tool_name.map(str::to_string),
        tool_status,
        files_touched: vec![],
        timestamp: 1_760_000_100 + i64::try_from(seq).unwrap_or(0),
    }
}

fn sample_session(
    session_id: &str,
    surface: &str,
    branch: Option<&str>,
    updated_at: i64,
    title: &str,
) -> SessionSummary {
    SessionSummary {
        session_id: session_id.to_string(),
        surface: surface.to_string(),
        branch: branch.map(str::to_string),
        updated_at,
        title: title.to_string(),
    }
}

#[test]
fn golden_normal_workspace_and_catalog() {
    let snapshot = HeadSnapshot {
        project: Some(base_project()),
        sibling_collisions: vec![],
        recent_turns: vec![
            sample_turn(
                "sess-cur",
                1,
                Role::User,
                "Implement deterministic HEAD.md compiler",
                None,
                None,
            ),
            sample_turn(
                "sess-cur",
                2,
                Role::Tool,
                "cargo test --workspace passed (34 tests)",
                Some("bash"),
                Some(ToolStatus::Ok),
            ),
        ],
        sessions: vec![
            sample_session(
                "sess-cur",
                "claude-code",
                Some("feat/compiler"),
                1_760_000_200,
                "Implement M03 compiler",
            ),
            sample_session(
                "sess-web",
                "chatgpt-web",
                None,
                1_760_000_000,
                "Design budget priority rules",
            ),
        ],
    };
    let git = base_git();

    let first = compile_head(&snapshot, &git, TokenBudget::default());
    let second = compile_head(&snapshot, &git, TokenBudget::default());
    assert_eq!(
        first, second,
        "compile_head must be byte-for-byte deterministic"
    );

    let expected = "\
# Tether HEAD

## Workspace
- Repo: tether
- Branch: feat/compiler
- HEAD: 5adeebb
- Modified (2): `Cargo.toml`, `crates/tether-compiler/src/lib.rs`
- Untracked (1): `crates/tether-compiler/src/budget.rs`

## Recent Execution Tail
- [user] (`sess-cur#1`): Implement deterministic HEAD.md compiler
- [tool:bash] (`sess-cur#2`): cargo test --workspace passed (34 tests)

## Session Catalog
- `sess-cur` | claude-code | feat/compiler | 2025-10-09T08:56:40Z | Implement M03 compiler
- `sess-web` | chatgpt-web | global | 2025-10-09T08:53:20Z | Design budget priority rules";

    assert_eq!(first, expected);
    assert!(char_len(&first) <= TokenBudget::default().max_chars);
}

#[test]
fn golden_sibling_collision_warning() {
    let snapshot = HeadSnapshot {
        project: Some(base_project()),
        sibling_collisions: vec![
            SiblingCollision {
                worktree_path: "/workspace/wt-daemon".to_string(),
                branch: "feat/daemon".to_string(),
                colliding_files: vec![
                    "crates/tether-core/src/model.rs".to_string(),
                    "Cargo.toml".to_string(),
                ],
            },
            SiblingCollision {
                worktree_path: "/workspace/wt-cli".to_string(),
                branch: "feat/cli".to_string(),
                colliding_files: vec!["Cargo.toml".to_string()],
            },
        ],
        recent_turns: vec![],
        sessions: vec![],
    };
    let git = base_git();

    let first = compile_head(&snapshot, &git, TokenBudget::default());
    let second = compile_head(&snapshot, &git, TokenBudget::default());
    assert_eq!(first, second);

    let expected = "\
# Tether HEAD

## Workspace
- Repo: tether
- Branch: feat/compiler
- HEAD: 5adeebb
- Modified (2): `Cargo.toml`, `crates/tether-compiler/src/lib.rs`
- Untracked (1): `crates/tether-compiler/src/budget.rs`

## Sibling Worktree Collisions
WARNING: Active sibling worktrees are modifying overlapping files:
- `feat/cli` (`/workspace/wt-cli`): `Cargo.toml`
- `feat/daemon` (`/workspace/wt-daemon`): `Cargo.toml`, `crates/tether-core/src/model.rs`

## Session Catalog
No sessions indexed yet.";

    assert_eq!(first, expected);
}

#[test]
fn golden_failing_tool_trace_prioritized_ahead_of_passing_turns() {
    let snapshot = HeadSnapshot {
        project: Some(base_project()),
        sibling_collisions: vec![],
        recent_turns: vec![
            sample_turn(
                "sess-cur",
                1,
                Role::Tool,
                "cargo fmt --check ok",
                Some("bash"),
                Some(ToolStatus::Ok),
            ),
            sample_turn(
                "sess-cur",
                2,
                Role::Tool,
                "error[E0308]: mismatched types\nexpected `String`, found `&str`",
                Some("cargo-test"),
                Some(ToolStatus::Error),
            ),
            sample_turn(
                "sess-cur",
                3,
                Role::Assistant,
                "Investigating the type mismatch in sections.rs",
                None,
                None,
            ),
        ],
        sessions: vec![sample_session(
            "sess-cur",
            "codex",
            Some("feat/compiler"),
            1_760_000_200,
            "Fix sections.rs return type",
        )],
    };
    let git = base_git();

    let out = compile_head(&snapshot, &git, TokenBudget::default());
    let expected = "\
# Tether HEAD

## Workspace
- Repo: tether
- Branch: feat/compiler
- HEAD: 5adeebb
- Modified (2): `Cargo.toml`, `crates/tether-compiler/src/lib.rs`
- Untracked (1): `crates/tether-compiler/src/budget.rs`

## Recent Execution Tail
- [ERROR] `cargo-test` (`sess-cur#2`): error[E0308]: mismatched types
  expected `String`, found `&str`
- [tool:bash] (`sess-cur#1`): cargo fmt --check ok
- [assistant] (`sess-cur#3`): Investigating the type mismatch in sections.rs

## Session Catalog
- `sess-cur` | codex | feat/compiler | 2025-10-09T08:56:40Z | Fix sections.rs return type";

    assert_eq!(out, expected);
}

#[test]
fn golden_over_budget_truncates_lowest_priority_sections_first() {
    let snapshot = HeadSnapshot {
        project: Some(base_project()),
        sibling_collisions: vec![SiblingCollision {
            worktree_path: "/workspace/wt-parsers".to_string(),
            branch: "feat/parsers".to_string(),
            colliding_files: vec!["Cargo.toml".to_string()],
        }],
        recent_turns: vec![
            sample_turn(
                "sess-cur",
                1,
                Role::User,
                "Routine planning message that should drop before errors or collisions",
                None,
                None,
            ),
            sample_turn(
                "sess-cur",
                2,
                Role::Tool,
                "cargo clippy failed: unwrap_used in sections.rs",
                Some("cargo-clippy"),
                Some(ToolStatus::Error),
            ),
            sample_turn(
                "sess-cur",
                3,
                Role::Assistant,
                "Another routine turn describing intermediate progress on café-日本語.rs",
                None,
                None,
            ),
        ],
        sessions: vec![
            sample_session(
                "sess-cur",
                "claude-code",
                Some("feat/compiler"),
                1_760_000_300,
                "Active compiler session",
            ),
            sample_session(
                "sess-old-1",
                "codex",
                Some("main"),
                1_760_000_200,
                "Earlier main branch session",
            ),
            sample_session(
                "sess-old-2",
                "chatgpt-web",
                None,
                1_760_000_100,
                "Initial architecture brainstorm",
            ),
        ],
    };
    let git = base_git();

    // Budget 1: drops Session Catalog first while keeping non-error tail, files, error, collisions.
    let drop_catalog = compile_head(&snapshot, &git, TokenBudget { max_chars: 520 });
    assert!(char_len(&drop_catalog) <= 520);
    assert!(drop_catalog.contains("## Sibling Worktree Collisions"));
    assert!(drop_catalog.contains("- [ERROR] `cargo-clippy`"));
    assert!(drop_catalog.contains("- Modified (2):"));
    assert!(!drop_catalog.contains("sess-old-2"));

    // Budget 2: drops non-error tail while keeping uncommitted files, error trace, collisions.
    let drop_normal_tail = compile_head(&snapshot, &git, TokenBudget { max_chars: 430 });
    assert!(char_len(&drop_normal_tail) <= 430);
    assert!(drop_normal_tail.contains("## Sibling Worktree Collisions"));
    assert!(drop_normal_tail.contains("- [ERROR] `cargo-clippy`"));
    assert!(drop_normal_tail.contains("- Modified (2):"));
    assert!(!drop_normal_tail.contains("Routine planning message"));
    assert!(!drop_normal_tail.contains("## Session Catalog"));

    // Budget 3: drops uncommitted files while preserving workspace header, collisions, and full error trace.
    let drop_files = compile_head(&snapshot, &git, TokenBudget { max_chars: 360 });
    assert!(char_len(&drop_files) <= 360);
    assert!(drop_files.contains("## Workspace"));
    assert!(drop_files.contains("## Sibling Worktree Collisions"));
    assert!(drop_files.contains("- [ERROR] `cargo-clippy`"));
    assert!(!drop_files.contains("- Modified (2):"));

    let expected_drop_files = "\
# Tether HEAD

## Workspace
- Repo: tether
- Branch: feat/compiler
- HEAD: 5adeebb

## Sibling Worktree Collisions
WARNING: Active sibling worktrees are modifying overlapping files:
- `feat/parsers` (`/workspace/wt-parsers`): `Cargo.toml`

## Recent Execution Tail
- [ERROR] `cargo-clippy` (`sess-cur#2`): cargo clippy failed: unwrap_used in sections.rs";
    assert_eq!(drop_files, expected_drop_files);

    // Budget 4: tighter than full error line -> truncates error line with `...` at exact ceiling.
    let truncated_error = compile_head(&snapshot, &git, TokenBudget { max_chars: 320 });
    assert_eq!(char_len(&truncated_error), 320);
    assert!(truncated_error.ends_with("..."));
    assert!(truncated_error.contains("## Sibling Worktree Collisions"));

    // Extreme tiny and zero budgets never panic and never exceed max_chars.
    for max_chars in [0, 1, 3, 15, 40, 120] {
        let out = compile_head(&snapshot, &git, TokenBudget { max_chars });
        assert!(
            char_len(&out) <= max_chars,
            "max_chars={max_chars} exceeded: len={}",
            char_len(&out)
        );
        assert_eq!(
            out,
            compile_head(&snapshot, &git, TokenBudget { max_chars })
        );
    }
}

#[test]
fn golden_rule_projections_preserve_compiled_head_verbatim() {
    let snapshot = HeadSnapshot {
        project: Some(base_project()),
        sibling_collisions: vec![],
        recent_turns: vec![],
        sessions: vec![],
    };
    let head = compile_head(&snapshot, &base_git(), TokenBudget::default());

    let targets = [
        (RuleProjectionTarget::Antigravity, "trigger: always_on"),
        (RuleProjectionTarget::Cursor, "alwaysApply: true"),
        (RuleProjectionTarget::Kiro, "inclusion: always"),
        (RuleProjectionTarget::Copilot, "applyTo: \"**\""),
        (RuleProjectionTarget::Plain, ""),
    ];

    for (target, expected_key) in targets {
        let projected = render_rule_projection(&head, target);
        assert!(
            projected.ends_with(&head),
            "target={target:?} did not preserve HEAD.md verbatim"
        );
        if !expected_key.is_empty() {
            assert!(
                projected.starts_with("---\n") && projected.contains(expected_key),
                "target={target:?} missing expected YAML frontmatter key {expected_key}"
            );
        } else {
            assert_eq!(projected, head);
        }
    }
}
