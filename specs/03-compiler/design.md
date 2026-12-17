# M03 Design — `tether-compiler` (Deterministic `HEAD.md` Renderer)

## 1. Purpose

Pure, deterministic renderer that turns a read-only `HeadSnapshot` + `GitState`
into a compact (~700–1,000 token) `.tether/HEAD.md` and optional harness-native
rule-file projections. Zero LLMs, zero heuristics that vary across runs, zero
I/O.

## 2. Module layout (`crates/tether-compiler/src/`)

- `lib.rs` — `compile_head` and `render_rule_projection` public entry points.
- `budget.rs` — deterministic section budget allocator (hard cap default
  3,600 chars; UTF-8 char-boundary-safe truncation with explicit `...` marker).
- `sections.rs` — formatters for:
  1. Workspace & git state (repo, branch, HEAD short SHA, dirty files)
  2. Sibling worktree collision warnings
  3. Recent execution tail (prioritizing `ToolStatus::Error`)
  4. 1-line-per-session catalog (`session_id`, `surface`, `branch`, `updated_at`, `title`)
- `projections.rs` — YAML frontmatter wrappers for always-on rule targets
  (`Antigravity`, `Cursor`, `Kiro`, `Copilot`, `Plain`).

## 3. Failure modes

- **Multi-byte UTF-8 truncation:** `budget.rs` must slice on `char_indices()`,
  never raw byte offsets, so Unicode identifiers/paths never panic.
- **Empty repository / zero sessions:** renders a clean minimal workspace
  header and "No sessions indexed yet" line rather than failing.

## 4. Open decisions

None. `03-compiler` has no blocking `OD-xx` items.
