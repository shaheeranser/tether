//! Deterministic markdown section formatters and priority-bounded `compile_head` renderer.

use tether_core::{
    GitState, HeadSnapshot, Role, SessionSummary, SiblingCollision, TokenBudget, ToolStatus, Turn,
};

use crate::budget::{allocate_priority_budgets, char_len, truncate_chars};

const MAX_DISPLAYED_FILES: usize = 20;
const MAX_ERROR_TURN_CHARS: usize = 600;
const MAX_NORMAL_TURN_CHARS: usize = 800;
const MAX_SESSION_TITLE_CHARS: usize = 100;

const COLLISIONS_HEADER: &str = "\n\n## Sibling Worktree Collisions\n\
WARNING: Active sibling worktrees are modifying overlapping files:\n";
const TAIL_HEADER: &str = "\n\n## Recent Execution Tail\n";
const CATALOG_HEADER: &str = "\n\n## Session Catalog\n";
const EMPTY_CATALOG_BODY: &str = "No sessions indexed yet.";

/// Compiles a branch-scoped [`HeadSnapshot`] and [`GitState`] into deterministic
/// markdown strictly bounded by `budget.max_chars`.
///
/// Priority order when truncating under a tight budget (highest to lowest):
/// 1. Workspace header
/// 2. Sibling worktree collision warnings
/// 3. Failing tool traces (`tool_status == Some(ToolStatus::Error)`)
/// 4. Uncommitted modified and untracked file lists
/// 5. Non-error recent turns
/// 6. Session catalog
#[must_use]
pub fn compile_head(snapshot: &HeadSnapshot, git: &GitState, budget: TokenBudget) -> String {
    if budget.max_chars == 0 {
        return String::new();
    }

    let workspace_header = format_workspace_header(snapshot, git);
    let collision_lines = format_collision_lines(&snapshot.sibling_collisions);
    let (error_lines, normal_lines) = format_turn_lines(&snapshot.recent_turns);
    let uncommitted_lines = format_uncommitted_lines(git);
    let catalog_lines = format_catalog_lines(&snapshot.sessions);

    let full_collisions = render_prefixed_lines(COLLISIONS_HEADER, &collision_lines);
    let full_errors = render_prefixed_lines(TAIL_HEADER, &error_lines);
    let full_uncommitted = render_uncommitted_full(&uncommitted_lines);
    let normal_prefix = if error_lines.is_empty() {
        TAIL_HEADER
    } else {
        "\n"
    };
    let full_normal = render_prefixed_lines(normal_prefix, &normal_lines);
    let full_catalog = render_catalog_full(&catalog_lines);

    let desired = [
        char_len(&workspace_header),
        char_len(&full_collisions),
        char_len(&full_errors),
        char_len(&full_uncommitted),
        char_len(&full_normal),
        char_len(&full_catalog),
    ];
    let alloc = allocate_priority_budgets(budget.max_chars, &desired);

    let rendered_header = truncate_chars(&workspace_header, alloc[0]);
    let rendered_collisions = fit_collision_section(&collision_lines, alloc[1]);
    let rendered_errors = fit_tail_section(TAIL_HEADER, &error_lines, alloc[2], true);
    let rendered_uncommitted = fit_uncommitted_section(git, &uncommitted_lines, alloc[3]);
    let rendered_normal = if rendered_errors.is_empty() && !error_lines.is_empty() {
        String::new()
    } else {
        fit_tail_section(normal_prefix, &normal_lines, alloc[4], false)
    };
    let rendered_catalog = fit_catalog_section(&catalog_lines, alloc[5]);

    let mut out = String::with_capacity(budget.max_chars.min(4096));
    out.push_str(&rendered_header);
    out.push_str(&rendered_uncommitted);
    out.push_str(&rendered_collisions);
    out.push_str(&rendered_errors);
    out.push_str(&rendered_normal);
    out.push_str(&rendered_catalog);

    // Final invariant guard: output never exceeds budget.max_chars.
    if char_len(&out) > budget.max_chars {
        return truncate_chars(&out, budget.max_chars);
    }
    out
}

fn format_workspace_header(snapshot: &HeadSnapshot, git: &GitState) -> String {
    let repo = non_empty_trimmed(&git.repo_name)
        .or_else(|| {
            snapshot
                .project
                .as_ref()
                .and_then(|p| non_empty_trimmed(&p.name))
        })
        .unwrap_or("(unknown)");
    let branch = non_empty_trimmed(&git.branch).unwrap_or("(detached)");
    let head = non_empty_trimmed(&git.head_short_sha).unwrap_or("(unborn)");

    format!("# Tether HEAD\n\n## Workspace\n- Repo: {repo}\n- Branch: {branch}\n- HEAD: {head}")
}

fn format_uncommitted_lines(git: &GitState) -> Vec<String> {
    let dirty = sorted_deduped_paths(&git.dirty_files);
    let untracked = sorted_deduped_paths(&git.untracked_files);

    if dirty.is_empty() && untracked.is_empty() {
        return vec!["- Working tree: clean".to_string()];
    }

    let mut lines = Vec::new();
    if !dirty.is_empty() {
        lines.push(format_file_list_line(
            "Modified",
            &dirty,
            MAX_DISPLAYED_FILES,
        ));
    }
    if !untracked.is_empty() {
        lines.push(format_file_list_line(
            "Untracked",
            &untracked,
            MAX_DISPLAYED_FILES,
        ));
    }
    lines
}

fn format_file_list_line(label: &str, paths: &[&str], max_items: usize) -> String {
    let total = paths.len();
    let shown = total.min(max_items);
    let mut line = format!("- {label} ({total}): ");
    for (idx, path) in paths.iter().take(shown).enumerate() {
        if idx > 0 {
            line.push_str(", ");
        }
        line.push('`');
        line.push_str(path);
        line.push('`');
    }
    let remaining = total.saturating_sub(shown);
    if remaining > 0 {
        line.push_str(&format!(", ... (+{remaining} more)"));
    }
    line
}

fn render_uncommitted_full(lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for line in lines {
        out.push('\n');
        out.push_str(line);
    }
    out
}

fn fit_uncommitted_section(git: &GitState, full_lines: &[String], max_chars: usize) -> String {
    if max_chars == 0 || full_lines.is_empty() {
        return String::new();
    }
    let full = render_uncommitted_full(full_lines);
    if char_len(&full) <= max_chars {
        return full;
    }

    let dirty = sorted_deduped_paths(&git.dirty_files);
    let untracked = sorted_deduped_paths(&git.untracked_files);
    if dirty.is_empty() && untracked.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    let mut remaining = max_chars;
    for (label, paths) in [("Modified", dirty), ("Untracked", untracked)] {
        if paths.is_empty() {
            continue;
        }
        if let Some(fitted) = fit_single_file_list_line(label, &paths, remaining.saturating_sub(1))
        {
            let cost = 1 + char_len(&fitted);
            if cost <= remaining {
                out.push('\n');
                out.push_str(&fitted);
                remaining -= cost;
            }
        }
    }
    out
}

fn fit_single_file_list_line(label: &str, paths: &[&str], max_chars: usize) -> Option<String> {
    if max_chars == 0 {
        return None;
    }
    let max_items = paths.len().min(MAX_DISPLAYED_FILES);
    for count in (1..=max_items).rev() {
        let candidate = format_file_list_line(label, paths, count);
        if char_len(&candidate) <= max_chars {
            return Some(candidate);
        }
    }
    let summary = format!("- {label} ({}): ...", paths.len());
    if char_len(&summary) <= max_chars {
        return Some(summary);
    }
    None
}

fn format_collision_lines(collisions: &[SiblingCollision]) -> Vec<String> {
    if collisions.is_empty() {
        return Vec::new();
    }

    let mut ordered: Vec<&SiblingCollision> = collisions.iter().collect();
    ordered.sort_by(|a, b| {
        a.branch
            .cmp(&b.branch)
            .then_with(|| a.worktree_path.cmp(&b.worktree_path))
    });

    ordered
        .into_iter()
        .map(|collision| {
            let files = sorted_deduped_paths(&collision.colliding_files);
            let joined = if files.is_empty() {
                "(unknown files)".to_string()
            } else {
                files
                    .into_iter()
                    .map(|f| format!("`{f}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            format!(
                "- `{}` (`{}`): {}",
                collision.branch, collision.worktree_path, joined
            )
        })
        .collect()
}

fn fit_collision_section(lines: &[String], max_chars: usize) -> String {
    if max_chars == 0 || lines.is_empty() {
        return String::new();
    }
    let full = render_prefixed_lines(COLLISIONS_HEADER, lines);
    if char_len(&full) <= max_chars {
        return full;
    }

    let header_chars = char_len(COLLISIONS_HEADER);
    if max_chars <= header_chars {
        return truncate_chars(&full, max_chars);
    }

    let mut out = String::from(COLLISIONS_HEADER);
    let mut used = header_chars;
    for (idx, line) in lines.iter().enumerate() {
        let sep = if idx == 0 { 0 } else { 1 };
        let line_chars = char_len(line);
        if used + sep + line_chars <= max_chars {
            if sep == 1 {
                out.push('\n');
            }
            out.push_str(line);
            used += sep + line_chars;
        } else {
            let avail = max_chars.saturating_sub(used + sep);
            if avail > 0 {
                if sep == 1 {
                    out.push('\n');
                }
                out.push_str(&truncate_chars(line, avail));
            }
            break;
        }
    }
    out
}

fn format_turn_lines(turns: &[Turn]) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    let mut normals = Vec::new();

    for turn in turns {
        if turn.content.trim_start().starts_with("# Tether HEAD") {
            continue;
        }
        if turn.tool_status == Some(ToolStatus::Error) {
            errors.push(format_error_turn(turn));
        } else {
            normals.push(format_normal_turn(turn));
        }
    }

    (errors, normals)
}

fn format_error_turn(turn: &Turn) -> String {
    let tool = turn
        .tool_name
        .as_deref()
        .and_then(non_empty_trimmed)
        .unwrap_or("unknown");
    let excerpt = normalize_error_excerpt(&turn.content, MAX_ERROR_TURN_CHARS);
    format!(
        "- [ERROR] `{}` (`{}#{}`): {}",
        tool, turn.session_id, turn.seq, excerpt
    )
}

fn format_normal_turn(turn: &Turn) -> String {
    let tag = match (
        turn.role,
        turn.tool_name.as_deref().and_then(non_empty_trimmed),
    ) {
        (Role::Tool, Some(tool)) => format!("tool:{tool}"),
        (role, _) => role_label(role).to_string(),
    };
    let snippet = collapse_and_truncate(&turn.content, MAX_NORMAL_TURN_CHARS);
    format!(
        "- [{}] (`{}#{}`): {}",
        tag, turn.session_id, turn.seq, snippet
    )
}

fn fit_tail_section(
    prefix: &str,
    lines: &[String],
    max_chars: usize,
    allow_partial_last_line: bool,
) -> String {
    if max_chars == 0 || lines.is_empty() {
        return String::new();
    }
    let full = render_prefixed_lines(prefix, lines);
    if char_len(&full) <= max_chars {
        return full;
    }

    let prefix_chars = char_len(prefix);
    if max_chars <= prefix_chars {
        return String::new();
    }

    // Keep the most recent turns that fit, then render them in chronological order.
    let mut kept_rev: Vec<&str> = Vec::new();
    let mut used = prefix_chars;
    for line in lines.iter().rev() {
        let sep = if kept_rev.is_empty() { 0 } else { 1 };
        let line_chars = char_len(line);
        if used + sep + line_chars <= max_chars {
            kept_rev.push(line.as_str());
            used += sep + line_chars;
        } else {
            break;
        }
    }

    if !kept_rev.is_empty() {
        kept_rev.reverse();
        let mut out = String::from(prefix);
        for (idx, line) in kept_rev.into_iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            out.push_str(line);
        }
        return out;
    }

    if allow_partial_last_line && let Some(latest) = lines.last() {
        let avail = max_chars - prefix_chars;
        let truncated = truncate_chars(latest, avail);
        if !truncated.is_empty() {
            let mut out = String::from(prefix);
            out.push_str(&truncated);
            return out;
        }
    }

    String::new()
}

fn format_catalog_lines(sessions: &[SessionSummary]) -> Vec<String> {
    sessions
        .iter()
        .map(|session| {
            let branch = session
                .branch
                .as_deref()
                .and_then(non_empty_trimmed)
                .unwrap_or("global");
            let updated = format_unix_utc(session.updated_at);
            let title = collapse_and_truncate(&session.title, MAX_SESSION_TITLE_CHARS);
            format!(
                "- `{}` | {} | {} | {} | {}",
                session.session_id, session.surface, branch, updated, title
            )
        })
        .collect()
}

fn render_catalog_full(lines: &[String]) -> String {
    if lines.is_empty() {
        return format!("{CATALOG_HEADER}{EMPTY_CATALOG_BODY}");
    }
    render_prefixed_lines(CATALOG_HEADER, lines)
}

fn fit_catalog_section(lines: &[String], max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let full = render_catalog_full(lines);
    if char_len(&full) <= max_chars {
        return full;
    }
    if lines.is_empty() {
        return String::new();
    }

    let header_chars = char_len(CATALOG_HEADER);
    if max_chars <= header_chars {
        return String::new();
    }

    let mut kept: Vec<&str> = Vec::new();
    let mut used = header_chars;
    for line in lines {
        let sep = if kept.is_empty() { 0 } else { 1 };
        let line_chars = char_len(line);
        if used + sep + line_chars <= max_chars {
            kept.push(line.as_str());
            used += sep + line_chars;
        } else {
            break;
        }
    }

    if kept.is_empty() {
        return String::new();
    }

    let omitted = lines.len().saturating_sub(kept.len());
    let mut out = String::from(CATALOG_HEADER);
    for (idx, line) in kept.into_iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(line);
    }
    if omitted > 0 {
        let note = format!("\n- ... (+{omitted} more sessions)");
        if used + char_len(&note) <= max_chars {
            out.push_str(&note);
        }
    }
    out
}

fn render_prefixed_lines(prefix: &str, lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = String::from(prefix);
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

fn sorted_deduped_paths(paths: &[String]) -> Vec<&str> {
    let mut out: Vec<&str> = paths.iter().filter_map(|p| non_empty_trimmed(p)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn non_empty_trimmed(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn role_label(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
        Role::System => "system",
    }
}

fn collapse_and_truncate(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "(empty)".to_string()
    } else {
        truncate_chars(&collapsed, max_chars)
    }
}

fn normalize_error_excerpt(text: &str, max_chars: usize) -> String {
    let normalized = text.replace("\r\n", "\n");
    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        return "(empty error output)".to_string();
    }
    let indented = trimmed.replace('\n', "\n  ");
    truncate_chars(&indented, max_chars)
}

fn format_unix_utc(ts: i64) -> String {
    // 253_402_300_799 == 9999-12-31T23:59:59Z
    if !(0..=253_402_300_799).contains(&ts) {
        return ts.to_string();
    }
    let days = ts / 86_400;
    let rem = ts % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil-from-days algorithm (Gregorian calendar).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_unix_utc_renders_known_timestamps() {
        let cases = [
            (0, "1970-01-01T00:00:00Z"),
            (1_760_000_200, "2025-10-09T08:56:40Z"),
            (1_709_251_199, "2024-02-29T23:59:59Z"),
            (-5, "-5"),
        ];
        for (ts, expected) in cases {
            assert_eq!(format_unix_utc(ts), expected, "ts={ts}");
        }
    }

    #[test]
    fn empty_snapshot_renders_clean_minimal_head() {
        let snapshot = HeadSnapshot {
            project: None,
            sibling_collisions: vec![],
            recent_turns: vec![],
            sessions: vec![],
        };
        let git = GitState {
            repo_name: "tether".to_string(),
            branch: "main".to_string(),
            head_short_sha: "abc1234".to_string(),
            dirty_files: vec![],
            untracked_files: vec![],
        };

        let out = compile_head(&snapshot, &git, TokenBudget::default());
        assert_eq!(
            out,
            "# Tether HEAD\n\n\
             ## Workspace\n\
             - Repo: tether\n\
             - Branch: main\n\
             - HEAD: abc1234\n\
             - Working tree: clean\n\n\
             ## Session Catalog\n\
             No sessions indexed yet."
        );
    }
}
