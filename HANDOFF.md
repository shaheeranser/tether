# Tether handoff

## Current state

**Phase 0 (Reference Repository Audit)**, **Phase 1 (Specs, Steering Docs,
Verification Gates, and Local Discovery Fixtures)**, **Open Decisions
(`OD-01`..`OD-07`)**, **Milestone 0 (`00-scaffolding`)**, **Milestone 1
(`01-store`)**, **Milestone 2 (`02-parsers`)**, **Milestone 3
(`03-compiler`)**, **Milestone 4 (`04-daemon`)**, **Milestone 5
(`05-cli-and-mcp`)**, and **Milestone 6 (`06-bridges`)** are complete.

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
- `crates/tether-parsers` — capability-driven `HarnessIngestAdapter` /
  `ParserRegistry` with stateless incremental parsers for `claude-code`,
  `codex` (`.jsonl` + streaming `.jsonl.zst` per `OD-04`), `command-code`,
  `antigravity`, `opencode` (v2-primary / v1-fallback row converter per
  `OD-05`, zero `rusqlite`), `copilot-cli` (`workspace.yaml` +
  `checkpoints/index.md` per `OD-02`), and `http-ingest` boundary validation
  (18 offline fixture & edge-case tests).
- `crates/tether-compiler` — pure deterministic `.tether/HEAD.md` renderer
  (`budget`, `sections`, `projections`) with UTF-8-safe priority-bounded
  truncation, sibling worktree collision warnings, error-first execution tail,
  always-on rule frontmatter projections (`Antigravity`, `Cursor`, `Kiro`,
  `Copilot`, `Plain`), and golden snapshot/determinism tests (10 offline unit
  & golden tests).
- `crates/tether-daemon` (`tetherd`) — background daemon binary (`atomic`,
  `git`, `config`, `uds`, `http`, `pipeline`, `watcher`, `main`) with `0600`
  UDS NDJSON RPC (`search`, `get_turns`, `head`, `status`, `link`), stale-socket
  liveness checks, localhost-only (`127.0.0.1`) `axum` `/ingest` (256-bit
  `0600` bearer token, `Origin` filtering, 4 MiB body cap) and `/health`,
  debounced `notify` ingestion + atomic `.tether/HEAD.md` / rule projections,
  idempotent `<git-common-dir>/info/exclude` management, stderr-only `tracing`,
  `SIGINT`/`SIGTERM` clean shutdown, and `systemd --user` unit template (13
  unit tests + 1 end-to-end binary smoke test).
- `crates/tether-cli` (`tether`) — thin CLI and read-only stdio MCP shim
  (`client`, `adapters`, `repo`, `commands/{init,link,head,status}`, `mcp`,
  `main`) depending only on `tether-core` among workspace crates, with
  sync/async UDS NDJSON RPC client, capability-driven `HarnessInjectAdapter`
  registry (12 harnesses, `OD-02` dual-mode defaults), `<git-common-dir>/info/exclude`
  management, `tether head` hook JSON envelopes + offline `.tether/HEAD.md`
  disk fallback (`OD-07`), stderr-only `tracing`, and `rmcp` + `schemars`
  stdio server exposing exclusively `tether_search` and `tether_get_turns`
  (19 unit tests + 1 end-to-end `tetherd` + `tether` CLI + MCP smoke test).
- `bridges/browser-ext/` — Manifest V3 WebExtension (Chromium + Firefox) with
  strict `chatgpt.com`, `claude.ai`, `gemini.google.com`, and `http://127.0.0.1/*`
  permissions (`M06-R4`), localhost-only `GET /health` + bearer-authenticated
  `POST /ingest` client (`OD-06`), popup status/token/per-conversation pause UI,
  passive DOM adapters (`chatgpt-web`, `claude-web`, `gemini-web`) + debounced
  capture loop, and 10 offline `node --test` fixture tests wired into
  `scripts/check`.

## Next task

All planned milestones `M00`–`M06` are complete.

## How to resume

1. Read [`AGENTS.md`](AGENTS.md), [`specs/architecture.md`](specs/architecture.md),
   [`specs/open-decisions.md`](specs/open-decisions.md), and
   [`specs/roadmap.md`](specs/roadmap.md).
2. Verify hooks are active: `git config core.hooksPath scripts/hooks`.
3. Run `./scripts/check` to verify the workspace gate stays green.

## Local-only register

Keep `target/`, `reports/`, `.tether/HEAD.md`, live harness session stores
(`~/.claude/`, `~/.codex/`, `~/.local/share/opencode/`, `~/.commandcode/`,
`~/.copilot/`, `~/.gemini/antigravity/`), ingest bearer tokens, and raw
unredacted transcripts outside tracked files. Only sanitized synthetic fixtures
belong in `fixtures/transcripts/`.
