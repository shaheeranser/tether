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

1. **Start:** Read `HANDOFF.md` -> `specs/architecture.md` ->
   `specs/open-decisions.md` -> active milestone's `design.md`,
   `requirements.md`, and `tasks.md`. Check `git status --short --branch` and
   `git log --oneline -10`.
2. **Work one task at a time (`Mxx-Tnn` loop):**
   - Implement **one** task/module within authorized scope.
   - Respect the 6-crate one-way DAG and the evidence rule (cite a command, file
     path, or URL; mark unverified claims explicitly).
   - Run `./scripts/check` and **commit that task immediately** before starting
     the next task.
3. **Never resolve open decisions silently:** If a task depends on an open
   `OD-xx` in `specs/open-decisions.md` or a milestone `design.md`, surface it
   and stop on that task until the owner decides.
4. **End:** Update touched specs (`tasks.md`, `roadmap.md`) and `HANDOFF.md` in
   a separate `docs(handoff):` commit. Leave `./scripts/check` green.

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

## Commit hygiene (enforced by `scripts/hooks/`)

- **One atomic commit per `Mxx-Tnn` task.** Commit each completed module/task
  before starting the next one. Never batch an entire milestone or multiple new
  modules into one commit.
- **Separate code from handoff docs.** Put `HANDOFF.md`, `specs/*/tasks.md`, and
  `specs/roadmap.md` updates in their own `docs(handoff):` commit.
- **Green at every commit.** Every commit must compile, format, lint, and pass
  `./scripts/check` on its own so it can be reverted or bisected independently.
- **Conventional subjects, no agent trailers.** Use `feat(scope):`,
  `fix(scope):`, `docs:`, `test:`, `chore:`, `refactor:`, `ci:`. **No
  `Co-authored-by:` trailers** for agents or tooling.
