# M03 Requirements — `tether-compiler` (Deterministic `HEAD.md` Renderer)

## Acceptance criteria

- **M03-R1:** WHEN `compile_head(&snapshot, &git_state, budget)` is called
  twice with identical inputs, THE SYSTEM SHALL produce byte-for-byte identical
  markdown output.
- **M03-R2:** WHEN compiled output exceeds `budget.max_chars` (default 3,600
  chars, ~700–1,000 tokens), THE SYSTEM SHALL deterministically truncate
  lower-priority sections first (Session Catalog -> non-error Recent Tail ->
  uncommitted file list) while never exceeding the hard character ceiling.
- **M03-R3:** WHEN `snapshot.collisions` is non-empty, THE SYSTEM SHALL render
  a prominent Sibling Worktree Collision Warning section listing each colliding
  file path and the sibling branch/worktree holding the lease.
- **M03-R4:** WHEN recent turns contain failing tool traces
  (`tool_status == Error`), THE SYSTEM SHALL preserve the failing command/tool
  name and error excerpt ahead of routine passing turns.
- **M03-R5:** WHEN `render_rule_projection(head_md, target)` formats a
  harness-specific rule projection (Antigravity `trigger: always_on`, Cursor
  `.mdc` `alwaysApply: true`, Kiro `inclusion: always`, GitHub Copilot
  `applyTo: "**"`), THE SYSTEM SHALL prepend valid YAML frontmatter without
  mutating the core `HEAD.md` body.
- **M03-R6:** WHEN `tether-compiler` is inspected, THE SYSTEM SHALL perform
  zero filesystem I/O, zero git subprocess calls, and depend only on
  `tether-core`.
