# Tether handoff

## Current state

**Phase 0 (Reference Repository Audit)**, **Phase 1 (Specs, Steering Docs,
Verification Gates, and Local Discovery Fixtures)**, **Open Decisions
(`OD-01`..`OD-07`)**, **Milestone 0 (`00-scaffolding`)**, and **Milestone 1
(`01-store`)** are complete.

Committed artifacts:
- `specs/architecture.md` — 6-crate DAG, domain IR, SQLite/FTS5 schema,
  worktree model, UDS/HTTP/MCP boundaries, resource budgets.
- `specs/harness-matrix.md` — capability-driven ingestion & turn-1 enforcement
  matrix separating locally verified harnesses from documented specs.
- `specs/open-decisions.md` — `OD-01`..`OD-07` resolved (all Option 1,
  2026-12-17).
- `specs/roadmap.md` and milestone specs `specs/00-scaffolding/` through
  `specs/06-bridges/` (`requirements.md`, `design.md`, `tasks.md`).
- `specs/agent-practices.md`, `specs/style-guide.md`, `AGENTS.md`, and
  `.agents/rules/*.md` — unified steering aligned with reference repos.
- `scripts/check`, `scripts/hooks/{pre-commit,commit-msg}`,
  `.github/workflows/ci.yml` — verification and hygiene gates.
- `fixtures/transcripts/` — minimal sanitized transcripts matching verified
  local harness schemas.
- `Cargo.toml`, `Cargo.lock`, and `crates/tether-core` — 6-crate Rust 2024
  workspace with pure domain IR, UDS NDJSON RPC frames, and read-only MCP
  schemas (7 unit tests).
- `crates/tether-store` — bundled SQLite WAL/FTS5 storage engine (`schema`,
  `ingest`, `query`, `leases`, `snapshot`, `error`) enforcing `OD-03` Option 1
  global DB topology, idempotent cursor/turn ingestion, FTS5 query
  sanitization, branch-lineage filtering, and sibling worktree collision
  detection (9 offline tempdir tests).

## Next task

Begin **Milestone 2 (`02-parsers`)** with **M02-T01** in
[`specs/02-parsers/tasks.md`](specs/02-parsers/tasks.md) (or in parallel with
**Milestone 3 (`03-compiler`)** per [`specs/roadmap.md`](specs/roadmap.md)).

## How to resume

1. Read [`AGENTS.md`](AGENTS.md), [`specs/architecture.md`](specs/architecture.md),
   [`specs/open-decisions.md`](specs/open-decisions.md), and
   `specs/02-parsers/{requirements,design,tasks}.md`.
2. Verify hooks are active: `git config core.hooksPath scripts/hooks`.
3. Implement `M02-T01` through the `tether-parsers` checklist and verify with
   `./scripts/check`.

## Local-only register

Keep `target/`, `reports/`, `.tether/HEAD.md`, live harness session stores
(`~/.claude/`, `~/.codex/`, `~/.local/share/opencode/`, `~/.commandcode/`,
`~/.copilot/`, `~/.gemini/antigravity/`), ingest bearer tokens, and raw
unredacted transcripts outside tracked files. Only sanitized synthetic fixtures
belong in `fixtures/transcripts/`.
