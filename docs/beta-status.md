# Tether `v0.1.0` Beta Status & Architecture

## Release status

Tether `v0.1.0` is an early **beta** release. All 7 planned milestones
(`M00`–`M06`) and core end-to-end integration workstreams are implemented and
green under `./scripts/check`.

### Verified in `v0.1.0` beta

- **Automated test suite (`./scripts/check`):** 91 Rust tests + 10 WebExtension
  tests = **101 passing**, zero Clippy warnings, zero runtime
  `.unwrap()`/`.expect()`, 6-crate one-way DAG intact.
- **Live harness verification (6/6):** Turn-1 context injection and
  branch-lineage isolation verified live across **Claude Code**, **Codex CLI**,
  **GitHub Copilot CLI**, **OpenCode**, **Command Code**, and **Antigravity**,
  including a real mid-task interrupted-handoff pickup (Codex -> Copilot).
- **Resource & latency budgets (`scripts/bench`, isolated 100k-turn release run):**
  - `tetherd` idle RSS: `8.19 MiB` (target `< 25 MiB`)
  - Warm UDS `tether head` p95: `7.85 ms` (target `< 15 ms`)
  - 100k-turn FTS5 search p95: `0.24 ms` (target `< 25 ms`)
  - CLI hook startup p95: `10.63 ms` (target `< 10 ms`)

### Known beta limitations before `v1.0`

- **WebExtension live DOM selectors:** [`bridges/browser-ext/`](../bridges/browser-ext/README.md)
  passes 10 offline unit tests and mock-ingest E2E (`tests/e2e-optics/run_ci.py`),
  but selectors against live `chatgpt.com`, `claude.ai`, and `gemini.google.com`
  markup still need live browser verification and may require updates when
  upstream site DOM changes.
- **macOS background supervision:** `install.sh --service` and
  `tether daemon install` configure `systemd --user` on Linux; macOS `launchd`
  plist generation is not yet automated (run `tetherd` directly or via your
  preferred supervisor).
- **Hook CLI startup latency:** Release benchmark measured `10.63 ms` p95
  against the `< 10 ms` target in [`specs/architecture.md`](../specs/architecture.md) §8.
- **Beta evolution:** CLI flags, projection formats, and parser edge cases may
  evolve based on beta feedback prior to `v1.0`.

## Design invariants & workspace architecture

- **Strictly passive capture:** Agents never call MCP write tools.
- **Read-only MCP:** `tether mcp` exposes only `tether_search` and
  `tether_get_turns`.
- **Lightweight & deterministic:** Zero local LLMs, zero embedding servers;
  SQLite FTS5 (BM25) + branch-lineage filtering + deterministic `.tether/HEAD.md`
  (hard cap 3,600 chars, ~700–1,000 tokens).
- **Workflow-agnostic core:** No milestones, sprints, or ticket boards in
  `tether-core` or SQLite.
- **Git-clean local projections:** Excluded via `<git-common-dir>/info/exclude`
  without modifying tracked `.gitignore`.

6-crate one-way Cargo workspace ([`specs/architecture.md`](../specs/architecture.md)):

- `crates/tether-core` — Pure domain IR, UDS NDJSON RPC protocol, read-only MCP
  schemas (zero I/O, zero `tokio`, zero `rusqlite`).
- `crates/tether-parsers` — Stateless vendor log/export converters backed by
  sanitized fixtures in `fixtures/transcripts/`.
- `crates/tether-store` — Embedded SQLite (`bundled`, WAL + FTS5), idempotent
  ingest cursors, branch-lineage filtering, sibling worktree collision leases,
  and read-only external SQLite readers (the only crate importing `rusqlite`).
- `crates/tether-compiler` — Pure deterministic `.tether/HEAD.md` and rule
  projection renderer.
- `crates/tether-daemon` (`tetherd`) — `tokio`, `notify` watchers, debounced
  atomic writes, `0600` UDS RPC, and localhost `axum` `/ingest`.
- `crates/tether-cli` (`tether`) — Thin CLI (`init`, `link`, `head`, `status`,
  `sessions`, `daemon install`) and stateless `tether mcp` stdio shim.
- `bridges/browser-ext/` — Manifest V3 WebExtension (Chromium & Firefox)
  posting ChatGPT, Claude, and Gemini Web turns to `127.0.0.1` `/ingest`.

Normative specifications live in [`specs/roadmap.md`](../specs/roadmap.md) and
[`specs/open-decisions.md`](../specs/open-decisions.md).
