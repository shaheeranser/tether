# Tether handoff

## Current state

Milestones **`M00` (`00-scaffolding`)** through **`M06` (`06-bridges`)**, plus
all three integration & automated testing workstreams (**L1**, **L2**, **L3**)
and **`v0.1.0` beta release packaging**, are implemented and passing
`./scripts/check` (**91 Rust tests + 10 Node WebExtension tests = 101 passing**,
zero Clippy warnings, zero runtime `.unwrap()`/`.expect()`, 6-crate DAG intact).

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

- **Live harness evaluations & demo (`c858a96`..`65dbda3`):**
  - `c858a96` — Fixed `tether init --link` ordering (`link` before `head` so
    newly linked web sessions appear immediately in `.tether/HEAD.md`).
  - `31c07ab` — Fixed branch-isolation bug in
    `crates/tether-daemon/src/git.rs` (`detect_merged_ancestors` now excludes
    branches pointing at `HEAD`'s exact commit SHA so newly branched sibling
    worktrees don't leak into `main`).
  - `65dbda3` — Added reproducible interrupted-handoff demo
    ([scripts/demo](scripts/demo), [demo/README.md](demo/README.md)): web
    brainstorm -> Harness A hits failing test + `429 rate_limit_error` ->
    sibling collision on `webhook.py` -> Harness B fresh session pickup (passes
    both offline and `--live` with real `copilot -p`).
  - Isolated release 100k-turn benchmark (`reports/bench-release-isolated.json`):
    `idle_rss_mib=8.19` (< 25), `head_uds_p95_ms=7.85` (< 15),
    `search_100k_p95_ms=0.24` (< 25), `hook_cli_p95_ms=10.63` (target < 10).
  - Real CLI evaluations: **Claude Code** (Turn-1 PASS, isolation PASS,
    `tether_search` MCP recall PASS, offline `tether head` 4.13 ms PASS),
    **GitHub Copilot CLI** (Turn-1 PASS, isolation PASS, live demo pickup
    PASS), **OpenCode** (`opencode debug config` loads `instructions`, live
    Turn-1 returned `NONE`), **Command Code** (live `-p` Turn-1 returned
    `NONE`), **Codex** (`~/.local/bin/codex` symlink target absent),
    **Antigravity** (desktop Electron IDE at `~/.local/opt/antigravity`).

- **Discrepancy fixes & real sandboxed handoff (`5b2bc1e`..`f76ecdb`):**
  - `5b2bc1e` — Fixed Codex (`.codex/hooks.json` nested `SessionStart` +
    `--format codex`) and Command Code (`.commandcode/settings.json` +
    auto-loaded `.commandcode/AGENTS.md` dual-mode) adapters, and moved
    `tether init --link` ahead of `register_worktree`. Verified **all 5
    non-Claude harnesses (`agy`, `copilot`, `codex`, `opencode`, `commandcode`)
    + earlier Claude Code (6/6 total)** pass live Turn-1 injection + branch
    isolation (OpenCode was already working; earlier eval had stale `PWD`
    without `--dir`).
  - `fix(parsers)` + `fix(compiler)` + `f76ecdb` — Filtered Codex system/skill/
    `<environment_context>` boilerplate and recursive `# Tether HEAD` echoes,
    raised `MAX_NORMAL_TURN_CHARS` to 800 (within the 3,600-char ceiling), and
    colocated `worktrees.json` with `--token-path` for ephemeral daemon
    isolation.
  - Real sandboxed end-to-end interruption & clean-slate pickup verified in
    `/tmp/tether-sandbox-citrusfocus/app` (zero Claude usage): linked web
    design (`CitrusFocus`, `#E67E22`, `#0F172A`) -> **Codex CLI** wrote
    `index.html` and was interrupted mid-task (`SIGTERM` at 27s) -> `tetherd`
    passively captured the real Codex rollout (`<turn_aborted>` preserved, zero
    boilerplate, 3,403/3,600 chars) -> **Copilot CLI** started clean-slate with
    zero prompt hints, read `index.html`, created `style.css`/`app.js`/
    `test.mjs`, and passed `node --test test.mjs` (4/4).

- **`v0.1.0` beta release installer, packaging & docs (`c945510`..`7280e33`, tag `v0.1.0`):**
  - `c945510` — Added `install.sh` (modeled on `shaheeranser/watcher`,
    targeting `v0.1.0` beta by default, SHA-256 `checksums.txt` verification,
    atomic staging of `tether` + `tetherd` into `~/.local/bin`, `--service`
    `systemd --user` setup, `--uninstall`, and `--purge`) and
    `packaging/tetherd.service`.
  - `b84551b` — Added `.github/workflows/release.yml` to build and publish
    `tether_{linux,darwin}_{amd64,arm64}.tar.gz`, `tetherd.service`,
    `install.sh`, and `checksums.txt` on `v*` tag pushes (`v0.1.0 (Beta)`).
  - `e33afc3` — Added `crates/tether-cli/tests/install_script.rs` (6
    integration tests verifying syntax, happy-path `v0.1.0` beta install,
    checksum mismatch abort, OS/arch/404 handling, `--uninstall`/`--purge`,
    and `--version latest --service`).
  - `808fbad`, `c721783` — Updated `README.md` for `v0.1.0` beta, clarified
    `tetherd` vs `tether mcp` and GUI client `PATH` handling, and pushed
    annotated tag `v0.1.0`.
  - `f538bbd`, `7280e33` — Moved detailed CLI/MCP/daemon reference and beta
    status into `docs/usage.md` and `docs/beta-status.md`, trimming `README.md`
    to a 107-line outcome-focused overview.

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
