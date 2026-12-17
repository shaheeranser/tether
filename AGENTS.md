# AGENTS.md

Instructions for AI coding agents working in this repository. Tool-agnostic:
nothing here assumes a particular agent product, vendor, or editor.

The committed, authoritative standards are
[`specs/style-guide.md`](specs/style-guide.md) (how Rust code should read),
[`specs/agent-practices.md`](specs/agent-practices.md) (how work is done and
how state persists across sessions),
[`specs/architecture.md`](specs/architecture.md) (crate DAG, schema, protocol,
and invariants), [`specs/harness-matrix.md`](specs/harness-matrix.md) (harness
ingestion and turn-1 enforcement), and
[`specs/open-decisions.md`](specs/open-decisions.md) (owner-reserved choices).
Start with [`HANDOFF.md`](HANDOFF.md).

## Session protocol

1. **On session start:** read `HANDOFF.md` -> `specs/architecture.md` ->
   `specs/open-decisions.md` -> active milestone's `design.md`,
   `requirements.md`, and `tasks.md`. Check `git status --short --branch` and
   `git log --oneline -10`.
2. **During work:** respect the 6-crate one-way DAG, follow the evidence rule
   (cite a command, file path, or URL; mark unverified claims explicitly), and
   make the smallest coherent change within authorized scope.
3. **Open decisions are never silently resolved.** If a task depends on an open
   `OD-xx` in `specs/open-decisions.md` or a milestone `design.md`, surface it
   and leave it open until the owner decides.
4. **On session end:** run `./scripts/check`, update touched specs/checklists,
   and leave the build green.

## Non-negotiable invariants

- **Strictly passive capture:** agents never call MCP write tools.
- **Read-only MCP:** `tether mcp` exposes only `tether_search` and
  `tether_get_turns`.
- **Deterministic daemon:** zero local LLMs, zero neural embedding servers;
  SQLite FTS5 (BM25) + branch-lineage filtering + deterministic `HEAD.md`.
- **Workflow-agnostic core:** no milestones, sprints, or ticket boards in
  `tether-core` or SQLite.
- **Native Rust discipline:** `tether-store` is the only crate importing
  `rusqlite`; no `.unwrap()` or `.expect()` in non-test runtime code; `stdout`
  carries only protocol/command results and `stderr` carries all diagnostics.

## Build, test, verify

```sh
./scripts/check
```

Activate the repo git hooks once per clone:

```sh
git config core.hooksPath scripts/hooks
```

## Commit hygiene

Small, single-concern labelled commits (`feat(scope):`, `fix(scope):`, `docs:`,
`test:`, `chore:`, `refactor:`, `ci:`). Build green at every commit. **No
`Co-authored-by:` trailers** for agents or tooling.
