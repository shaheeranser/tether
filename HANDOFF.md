# Tether handoff

## Current state

**Phase 0 (Reference Repository Audit)**, **Phase 1 (Specs, Steering Docs,
Verification Gates, and Local Discovery Fixtures)**, **Open Decisions
(`OD-01`..`OD-07`)**, and Milestones **`M00` (`00-scaffolding`)** through
**`M06` (`06-bridges`)** are implemented and passing `./scripts/check` (**78
Rust tests + 10 Node WebExtension tests = 88 passing**, zero Clippy warnings,
zero runtime `.unwrap()`/`.expect()`, 6-crate DAG intact).

Recent commits on `main` (synced with `origin/main` at `02598a2`):
- `541a3bc` — Completed `M06` (`bridges/browser-ext/`) and wired offline
  `node --test` checks into `scripts/check`.
- `02598a2` — Completed full spec-vs-implementation audit and updated
  user-facing docs (`README.md`, `bridges/browser-ext/README.md`,
  `CONTRIBUTING.md`) with build/install/run instructions, MCP snippets, and
  honest completion status.
- Local untracked audit & design report written at `PROJECT_REPORT.md`
  (excluded via `.git/info/exclude`; `.gitignore` untouched).

### Committed workspace summary
- `crates/tether-core` — Pure domain IR, UDS NDJSON RPC frames, read-only MCP
  schemas (7 unit tests).
- `crates/tether-store` — Bundled SQLite WAL/FTS5 storage engine (`schema`,
  `ingest`, `query`, `leases`, `snapshot`, `error`), `OD-03` global DB,
  branch-lineage filtering, sibling worktree collision leases (9 tests).
- `crates/tether-parsers` — `HarnessIngestAdapter` / `ParserRegistry` with
  stateless parsers for `claude-code`, `codex` (`.jsonl` + `.jsonl.zst` per
  `OD-04`), `command-code`, `antigravity`, `opencode` (v2/v1 row converter per
  `OD-05`, zero `rusqlite`), `copilot-cli` (`workspace.yaml` +
  `checkpoints/index.md` per `OD-02`), and `http-ingest` (18 tests).
- `crates/tether-compiler` — Deterministic `.tether/HEAD.md` renderer and
  always-on rule frontmatter projections (`Antigravity`, `Cursor`, `Kiro`,
  `Copilot`, `Plain`) (10 unit & golden tests).
- `crates/tether-daemon` (`tetherd`) — `0600` UDS NDJSON RPC, `127.0.0.1`
  `axum` `/ingest` (256-bit `0600` bearer token, `Origin` allowlist, 4 MiB cap)
  and `/health`, debounced `notify` watcher, atomic writes, `info/exclude`
  updater, `SIGINT`/`SIGTERM` shutdown, `--print-systemd-unit` (14 tests).
- `crates/tether-cli` (`tether`) — Thin CLI (`init`, `link`, `head`, `status`)
  depending only on `tether-core`, 12-harness `HarnessInjectAdapter` registry,
  hook JSON envelopes + offline `.tether/HEAD.md` fallback (`OD-07`), and
  read-only `rmcp` stdio MCP server (`tether_search`, `tether_get_turns`)
  (20 tests).
- `bridges/browser-ext/` — Manifest V3 WebExtension (`chatgpt.com`,
  `claude.ai`, `gemini.google.com`, `http://127.0.0.1/*`), bearer auth, dedup,
  per-conversation pause, silent offline fallback (10 `node --test` tests).

## Audit verdict & remaining gaps (NOT yet production-complete)

All architectural invariants hold, but a code-level audit identified end-to-end
integration gaps to close before v1.0:

### P0 — Core integration bugs
1. **Dynamic worktree & rule-projection registration (`M04-R3`, `M05-R1`):**
   `tether init` does not persist registered repos or rule projections to
   `tetherd`; `crates/tether-daemon/src/main.rs` requires `--worktree` flags
   and hardcodes `projections: Vec::new()`, leaving `tether init` rule stubs
   (Antigravity, Cursor, Kiro, Copilot, Cline, Windsurf) permanently static.
2. **`tether link` / `tether init --link` FK failure (`M05-R1`, `M05-R2`):**
   `handle_head` and `handle_link` (`crates/tether-daemon/src/uds.rs`) never
   call `store.upsert_project`, so linking a pre-repo web session into a new
   repo fails SQLite `FOREIGN KEY` constraints unless `tetherd` already tracked
   that repo.
3. **Live local transcript pipeline bugs (`M02-R3`..`R7`, `M04-R3`):**
   - Antigravity `transcript.jsonl` falls back to `file_stem()` (`"transcript"`),
     colliding all conversations and also matching `transcript_full.jsonl`
     (`crates/tether-daemon/src/pipeline.rs`).
   - Copilot CLI (`checkpoints/index.md`) and Command Code (`.meta.json`)
     sidecars are not loaded by `pipeline.rs` (Copilot ingests 0 turns live).
   - Codex incremental tailing past byte `0` falls back to filename stem
     (`rollout-<ts>-<uuid>`) instead of line-1 `session_meta` ID, splitting
     turns into an orphan session.
   - `watcher.rs` enqueues all changed paths under watch roots without checking
     `matches_storage_format`.

### P1 — Missing `OD-xx` wiring & CLI ergonomics
4. **External SQLite readers (`OD-04`, `OD-05`, `M02-R6`):** Add read-only
   readers in `tether-store` (preserving `rusqlite` isolation) for
   `~/.local/share/opencode/opencode.db` and `~/.codex/state_5.sqlite`, and
   wire them into `pipeline.rs` (which currently skips `StorageFormat::Sqlite`).
5. **CLI & MCP completeness (`OD-01`, `OD-07`):** Implement `tether daemon
   install`, wire `mcp_config_path` in `crates/tether-cli/src/adapters.rs`
   (currently unread; only OpenCode gets auto-MCP) plus Claude Desktop
   (`~/.config/Claude/claude_desktop_config.json`), add a session listing
   subcommand (e.g. `tether sessions`) for discovering unlinked web session
   IDs, and schedule `Store::prune_stale_leases` in `tetherd`.

### P2 — Real-world verification
6. **Resource/latency budgets (`specs/architecture.md` §8):** Benchmark idle
   RSS (< 25 MiB), idle CPU (< 0.1%), warm UDS `tether head` (p95 < 15 ms),
   100k-turn FTS5 search (p95 < 25 ms), and hook startup (< 10 ms).
7. **Live WebExtension DOM verification (`M06`):** Validate selectors against
   live `chatgpt.com`, `claude.ai`, `gemini.google.com` pages and hook SPA
   `history.pushState`/`replaceState` navigation in `bridges/browser-ext/src/capture.js`.

## Next task / planned workstreams

Execute all three workstreams in sequence (atomic per-task commits, green
`./scripts/check` at every commit):
1. **L1 Automated Rust E2E + P0/P1 fixes (TDD):** Add multi-harness Rust E2E
   tests reproducing the P0 bugs above, fix all P0 and P1 integration gaps one
   atomic commit at a time, and add `scripts/bench` for `specs/architecture.md`
   §8 budgets.
2. **L2 Automated UI/Extension/Desktop E2E (Mozark AI Optics Framework):**
   Scaffold `tests/e2e-optics/` using `optics-framework` (Playwright driver +
   local mock chat server + live `tetherd` for deterministic CI; `optics mcp`
   agent-authored YAML + self-healing OCR/text locators + Electron driver for
   opt-in local live web chats and desktop IDEs).
3. **L3 Real Coding Agent Canary Suite (`scripts/e2e-agents`):** Run locally
   installed CLI harnesses headlessly against a seeded tempdir repo with
   planted Turn-1 / MCP / branch-isolation canary tokens and deterministic
   exact-string assertions.

## How to resume

1. Read [`AGENTS.md`](AGENTS.md), [`specs/architecture.md`](specs/architecture.md),
   [`specs/open-decisions.md`](specs/open-decisions.md), and (locally)
   `PROJECT_REPORT.md` for the full audit, implemented design, and user flows.
2. Verify hooks are active: `git config core.hooksPath scripts/hooks`.
3. Run `./scripts/check` to confirm the workspace gate is green.
4. Start immediately with **L1 (Rust E2E + P0/P1 fixes)**, then proceed through
   **L2 (Optics Framework E2E)** and **L3 (Agent Canary runner)**.

## Local-only register

Keep `target/`, `reports/`, `PROJECT_REPORT.md` (via `.git/info/exclude`),
`.tether/HEAD.md`, live harness session stores (`~/.claude/`, `~/.codex/`,
`~/.local/share/opencode/`, `~/.commandcode/`, `~/.copilot/`,
`~/.gemini/antigravity/`), ingest bearer tokens, and raw unredacted transcripts
outside tracked files. Only sanitized synthetic fixtures belong in
`fixtures/transcripts/`.
