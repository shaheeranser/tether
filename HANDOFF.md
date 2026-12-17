# Tether handoff

## Current state

**Phase 0 (Reference Repository Audit)** and **Phase 1 (Specs, Steering Docs,
Verification Gates, and Local Discovery Fixtures)** are complete.

Committed Phase 1 artifacts:
- `specs/architecture.md` — 6-crate DAG, domain IR, SQLite/FTS5 schema,
  worktree model, UDS/HTTP/MCP boundaries, resource budgets.
- `specs/harness-matrix.md` — capability-driven ingestion & turn-1 enforcement
  matrix separating locally verified harnesses from documented specs.
- `specs/open-decisions.md` — 7 owner-reserved decisions (`OD-01`..`OD-07`).
- `specs/roadmap.md` and milestone specs `specs/00-scaffolding/` through
  `specs/06-bridges/` (`requirements.md`, `design.md`, `tasks.md`).
- `specs/agent-practices.md`, `specs/style-guide.md`, `AGENTS.md`, and
  `.agents/rules/*.md` — unified steering aligned with reference repos.
- `scripts/check`, `scripts/hooks/{pre-commit,commit-msg}`,
  `.github/workflows/ci.yml` — verification and hygiene gates.
- `fixtures/transcripts/` — minimal sanitized transcripts matching verified
  local harness schemas.

## Next task

Await owner review and resolution of `OD-01` through `OD-07` in
[`specs/open-decisions.md`](specs/open-decisions.md), then begin with
**M00-T01** in [`specs/00-scaffolding/tasks.md`](specs/00-scaffolding/tasks.md)
(see [`specs/roadmap.md`](specs/roadmap.md) for milestone order and parallel
workstreams).

## How to resume

1. Read [`AGENTS.md`](AGENTS.md), [`specs/architecture.md`](specs/architecture.md),
   and [`specs/open-decisions.md`](specs/open-decisions.md).
2. Activate hooks: `git config core.hooksPath scripts/hooks`.
3. Once Phase 1 ODs are resolved, scaffold the 6-crate Cargo workspace under
   `crates/` and verify with `./scripts/check`.

## Local-only register

Keep `target/`, `reports/`, `.tether/HEAD.md`, live harness session stores
(`~/.claude/`, `~/.codex/`, `~/.local/share/opencode/`, `~/.commandcode/`,
`~/.copilot/`, `~/.gemini/antigravity/`), ingest bearer tokens, and raw
unredacted transcripts outside tracked files. Only sanitized synthetic fixtures
belong in `fixtures/transcripts/`.
