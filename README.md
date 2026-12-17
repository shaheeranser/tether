# Tether

**Tether** (`tether` CLI + `tetherd` background daemon) is a lightweight,
local-first Rust context engine that acts as a single source of truth for
project context across disconnected web/desktop AI chats and local coding
harnesses.

> **Status:** Specification & milestone design phase (Phase 1 complete; M00
> Rust workspace scaffolding next). See [`specs/roadmap.md`](specs/roadmap.md)
> and [`HANDOFF.md`](HANDOFF.md).

## Why Tether

1. **Carry web/desktop research into local coding harnesses** (ChatGPT, Claude,
   Gemini -> local CLI/IDE agents) without lossy manual handoffs or context
   bloat.
2. **Switch coding harnesses seamlessly** (after rate limits, model switches,
   or across parallel `git worktree` checkouts) with deterministic turn-1 state
   injection and zero token overhead spent on writing memory.

## Design invariants

- **Strictly passive capture:** Agents never call MCP write tools to save
  checkpoints or notes. `tetherd` captures out-of-band by tailing local harness
  logs/SQLite stores, watching git state, and accepting localhost `POST /ingest`
  payloads.
- **Read-only MCP interface:** `tether mcp` exposes only `tether_search` and
  `tether_get_turns`.
- **Lightweight & deterministic:** Zero local LLMs, zero neural embedding
  servers. Retrieval uses SQLite FTS5 (BM25) + branch-lineage visibility
  filtering; `.tether/HEAD.md` compilation is 100% deterministic (~700–1,000
  tokens).
- **Workflow-agnostic core:** No milestones, sprints, or ticket boards in
  `tether-core` or SQLite.
- **Capability-driven harness support:** Pluggable ingestion and turn-1
  enforcement adapters (runtime lifecycle hooks + git-excluded always-on rule
  projections) across CLI harnesses, agentic IDEs, and web/desktop surfaces.

## Architecture

6-crate one-way Cargo workspace (`specs/architecture.md`):

- `crates/tether-core` — Pure domain IR, UDS NDJSON RPC protocol, read-only MCP
  schemas (zero I/O, zero `tokio`, zero `rusqlite`).
- `crates/tether-parsers` — Stateless vendor log/export converters backed by
  sanitized regression fixtures in `fixtures/transcripts/`.
- `crates/tether-store` — Embedded SQLite (`bundled`, WAL + FTS5), idempotent
  ingest cursors, branch-lineage filtering, and sibling worktree collision
  leases (the only crate importing `rusqlite`).
- `crates/tether-compiler` — Pure deterministic `.tether/HEAD.md` and rule
  projection renderer.
- `crates/tether-daemon` (`tetherd`) — `tokio`, `notify` watchers, debounced
  atomic writes, `0600` UDS RPC, and localhost `axum` `/ingest`.
- `crates/tether-cli` (`tether`) — Thin CLI (`init`, `link`, `head`, `status`)
  and stateless `tether mcp` stdio shim.

## Documentation

- [`specs/architecture.md`](specs/architecture.md) — System design, crate DAG,
  SQLite schema, worktree model, and resource budgets.
- [`specs/harness-matrix.md`](specs/harness-matrix.md) — Verified local and
  documented upstream integration paths across CLI, IDE, and web/desktop
  harnesses.
- [`specs/roadmap.md`](specs/roadmap.md) — Numbered milestones (`M00`–`M06`)
  with `requirements.md`, `design.md`, and `tasks.md`.
- [`specs/open-decisions.md`](specs/open-decisions.md) — Owner-reserved design
  choices (`OD-01`–`OD-07`).

## Verification

```sh
git config core.hooksPath scripts/hooks
./scripts/check
```

## License

MIT — see [`LICENSE`](LICENSE).
