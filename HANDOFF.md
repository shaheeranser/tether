# Tether handoff

## Current state

Milestones **`M00` (`00-scaffolding`)** through **`M06` (`06-bridges`)**, plus
all three integration & automated testing workstreams (**L1**, **L2**, **L3**),
are implemented and passing `./scripts/check` (**85 Rust tests + 10 Node
WebExtension tests = 95 passing**, zero Clippy warnings, zero runtime
`.unwrap()`/`.expect()`, 6-crate DAG intact).

### Workstreams completed this session (`31d7ce1`..`bb8135f`)
- **L1 — Rust E2E + P0/P1 fixes + `scripts/bench`:**
  - `31d7ce1` — Fixed Antigravity conversation ID extraction &
    `transcript_full.jsonl` exclusion, Copilot CLI `checkpoints/index.md` live
    loading (plus watcher mapping), Command Code `.meta.json` sidecar loading,
    Codex incremental tailing `session_meta` ID preservation, `watcher.rs`
    format filter, and `handle_head` project upsert.
  - `860f860` — Added `crates/tether-daemon/tests/e2e_pipeline_gaps.rs` (6
    regression E2E tests covering all P0 bugs).
  - `a4c3ab4` — Added `register_worktree` UDS RPC + persisted
    `worktrees.json` registry (`~/.config/tether/worktrees.json`), `tether init`
    dynamic worktree/projection registration, and `LinkParams.worktree_path`
    upsert so `tether link` never fails SQLite FK constraints on new repos.
  - `61f23f4` — Added read-only external SQLite readers in
    `crates/tether-store/src/external.rs` (`read_opencode_snapshot` per `OD-05`,
    `read_codex_thread_meta` per `OD-04`), keeping `rusqlite` isolated to
    `tether-store`.
  - `1c6e037` — Wired `opencode.db` and Codex `state_5.sqlite` readers into
    `tether-daemon` (`pipeline.rs` + `watcher.rs`) and scheduled
    `prune_stale_leases` during `refresh_all_worktrees`.
  - `52c8ed4` — Added `list_sessions` RPC, `tether sessions [--unlinked]
    [--limit N]`, and `tether daemon install` (`systemd --user` per `OD-07`).
  - `e5d2e1e` — Wired repo-local JSON `mcp_config_path` auto-registration and
    Claude Desktop (`~/.config/Claude/claude_desktop_config.json` per `OD-01`).
  - `a229c16` — Added `scripts/bench` for `specs/architecture.md` §8 budgets.
    Debug smoke (`--turns 1000 --iterations 5`): `idle_rss_mib=14.02` (< 25),
    `idle_cpu_pct=0.0` (< 0.1%), `search_p95_ms=0.54` (< 25 ms).
- **L2 — Mozark AI Optics Framework E2E (`tests/e2e-optics/`):**
  - `656766d`, `01c69d6` — Scaffolded `config.ci.yaml`,
    `config.live.example.yaml`, `mock_server.py`, `run_ci.py`, `README.md`, and
    YAML scenarios (`browser_ext_mock_ingest.yaml`,
    `live_web_chats.example.yaml`). Verified `python3 tests/e2e-optics/run_ci.py`
    passes offline against live `tetherd`.
- **L3 — Real Coding Agent Canary Suite (`scripts/e2e-agents`):**
  - `bb8135f` — Added headless runner verifying Turn-1 injection, read-only
    MCP recall (`tether_search`, `tether_get_turns`), branch-lineage isolation
    (unmerged sibling excluded on `main`), linked web session recall,
    zero-write tool surface invariant, and `--detect-harnesses` (`opencode`,
    `copilot`, `commandcode` detected locally).

## Remaining P2 verification items

1. Run `./scripts/bench --profile release --turns 100000 --iterations 25` to
   verify release-mode `head_uds_p95_ms`, `search_100k_p95_ms`, and
   `hook_cli_p95_ms` against `specs/architecture.md` §8.
2. Live-verify `bridges/browser-ext/` DOM selectors against production
   `chatgpt.com`, `claude.ai`, and `gemini.google.com` using
   `tests/e2e-optics/config.live.example.yaml` (and hook SPA
   `history.pushState`/`replaceState` if needed).
3. Run live `optics` CLI execution once `optics-framework` + `playwright` are
   installed in CI/local environment.

## How to resume

1. Read [`AGENTS.md`](AGENTS.md), [`specs/architecture.md`](specs/architecture.md),
   and [`specs/open-decisions.md`](specs/open-decisions.md).
2. Run `./scripts/check`, `python3 tests/e2e-optics/run_ci.py`, and
   `./scripts/e2e-agents --detect-harnesses`.
3. Optionally run release benchmarks via `./scripts/bench --profile release`.

## Local-only register

Keep `target/`, `reports/`, `PROJECT_REPORT.md` (via `.git/info/exclude`),
`.tether/HEAD.md`, live harness session stores (`~/.claude/`, `~/.codex/`,
`~/.local/share/opencode/`, `~/.commandcode/`, `~/.copilot/`,
`~/.gemini/antigravity/`), ingest bearer tokens, and raw unredacted transcripts
outside tracked files. Only sanitized synthetic fixtures belong in
`fixtures/transcripts/`.
