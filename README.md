# Tether

[![Release: v0.1.0 Beta](https://img.shields.io/badge/release-v0.1.0--beta-f59e0b.svg)](https://github.com/shaheeranser/tether/releases/tag/v0.1.0)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

**Tether** (`tether` CLI + `tetherd` background daemon) is a lightweight,
local-first Rust context engine that acts as a single source of truth for
project context across disconnected web/desktop AI chats and local coding
harnesses.

> **Beta build (`v0.1.0`):** Tether `0.1.0` is an early **beta** release. The
> core workspace (`M00`–`M06`), local harness ingestion/injection adapters, and
> read-only MCP server are implemented and passing `./scripts/check` (91 Rust
> tests + 10 WebExtension tests), with live Turn-1 injection and branch-lineage
> isolation verified across 6 coding harnesses. Expect rough edges before
> `v1.0` — see [Beta status & known limitations](#beta-status--known-limitations).

## Why Tether

1. **Carry web/desktop research into local coding harnesses** (ChatGPT, Claude,
   Gemini -> local CLI/IDE agents) without lossy manual handoffs or context
   bloat.
2. **Switch coding harnesses seamlessly** (after rate limits, model switches,
   or across parallel `git worktree` checkouts) with deterministic turn-1 state
   injection and zero token overhead spent on writing memory.

## Design invariants

- **Strictly passive capture:** Agents never call MCP write tools to save
  checkpoints or notes. `tetherd` captures out-of-band by watching local
  harness logs/SQLite stores, watching git state, and accepting localhost
  `POST /ingest` payloads.
- **Read-only MCP interface:** `tether mcp` exposes only `tether_search` and
  `tether_get_turns`.
- **Lightweight & deterministic:** Zero local LLMs, zero neural embedding
  servers. Retrieval uses SQLite FTS5 (BM25) + branch-lineage visibility
  filtering; `.tether/HEAD.md` compilation is 100% deterministic (hard ceiling
  3,600 chars, ~700–1,000 tokens).
- **Workflow-agnostic core:** No milestones, sprints, or ticket boards in
  `tether-core` or SQLite.
- **Git-clean local projections:** `.tether/HEAD.md` and projected rule files
  are excluded via `<git-common-dir>/info/exclude` without modifying tracked
  `.gitignore` files.

## Install (`v0.1.0` Beta)

Linux or macOS (`amd64` / `arm64`) — no Rust toolchain, compiler, or build step:

```sh
curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | bash
```

The installer verifies the release archive against the published SHA-256
`checksums.txt`, installs both `tether` and `tetherd` into `~/.local/bin` (no
`sudo` required), and adds `~/.local/bin` to `PATH` in `~/.profile` if needed.
Use `tether --version` and `tetherd --version` to report the installed version
when filing a bug report.

### Installer options

- **Install and enable the `systemd --user` service (Linux):**
  ```sh
  curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | bash -s -- --service
  ```
- **System-wide or custom bin directory:** set `TETHER_INSTALL_DIR` (or pass
  `--dir`):
  ```sh
  TETHER_INSTALL_DIR=/usr/local/bin curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | sudo bash
  ```
- **Select a specific tag or `latest`:** set `TETHER_VERSION` (or pass
  `--version <TAG>`).
- **Uninstall:** removes `tether`, `tetherd`, the `systemd --user` unit, and
  the `PATH` block while leaving `~/.config/tether` and
  `~/.local/share/tether` intact (add `--purge` to also remove config and the
  SQLite database):
  ```sh
  curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | bash -s -- --uninstall
  ```

## Quick start

### 1. Start the background daemon (`tetherd`)

Run `tetherd` in the background (or via `systemd --user` below). Note that
`tetherd` is the out-of-band background daemon, **not** an MCP stdio server —
MCP clients should always launch `tether mcp` (step 4), never `tetherd`.

```sh
tetherd
```

Repositories initialized with `tether init` register themselves dynamically
with `tetherd` (persisted in `~/.config/tether/worktrees.json`). You can also
pass `--worktree <PATH>` (repeatable) at startup to track specific worktrees
explicitly.

On startup, `tetherd`:
- Creates/opens the global SQLite WAL + FTS5 database at
  `$XDG_DATA_HOME/tether/tether.db` (fallback `~/.local/share/tether/tether.db`).
- Binds the owner-only (`0600`) UDS RPC socket at
  `$XDG_RUNTIME_DIR/tether/tetherd.sock` (fallback `~/.tether/tetherd.sock`).
- Generates (or loads) a 256-bit `0600` bearer token at
  `$XDG_CONFIG_HOME/tether/ingest.token` (fallback
  `~/.config/tether/ingest.token`).
- Starts the localhost-only HTTP server on `http://127.0.0.1:7337`
  (`GET /health`, bearer-authenticated `POST /ingest`).
- Scans default local harness stores (`~/.claude/projects`,
  `~/.codex/sessions` + `~/.codex/state_5.sqlite`,
  `~/.local/share/opencode/opencode.db`, `~/.commandcode/projects`,
  `~/.gemini/antigravity/brain`, `~/.copilot/session-state`) and writes
  `.tether/HEAD.md` plus configured rule projections atomically.

Useful `tetherd` flags:

```sh
tetherd \
  --worktree /path/to/repo-a \
  --http-port 7337 \
  --debounce-ms 300 \
  --db ~/.local/share/tether/tether.db \
  --socket ~/.tether/tetherd.sock \
  --token-path ~/.config/tether/ingest.token \
  --watch-root claude-code=~/.claude/projects
```

All daemon logs go to `stderr` (control verbosity with `RUST_LOG=debug` or
`RUST_LOG=info`); `stdout` stays empty. Stop cleanly with `Ctrl+C` (`SIGINT`)
or `SIGTERM`.

#### Optional: run `tetherd` as a `systemd --user` service (Linux)

If you did not pass `--service` to `install.sh`, install the user unit via the
CLI:

```sh
tether daemon install
systemctl --user daemon-reload
systemctl --user enable --now tetherd.service
journalctl --user -u tetherd.service -f
```

(Use `tetherd --print-systemd-unit` to inspect the unit template without
writing it.)

### 2. Initialize a git repository (`tether init`)

From inside a git repository or worktree:

```sh
# Auto-detect installed harnesses, configure turn-1 enforcement + info/exclude,
# register the worktree with tetherd, and refresh .tether/HEAD.md
tether init

# Or target specific harnesses and injection modes (auto | hook-only | rule-only | both)
tether init --harness claude-code --harness codex
tether init --harness cursor --mode both

# Optionally link a previously captured web/global session at init time
tether init --link chatgpt-web:<conversation-id>
```

Supported `--harness` IDs: `claude-code`, `codex`, `opencode`, `command-code`,
`antigravity`, `copilot`, `kiro`, `gemini-cli`, `cline`, `cursor`, `windsurf`,
`aider`.

`tether init` updates `<git-common-dir>/info/exclude` (never tracked
`.gitignore`), writes harness hook configs and/or always-on rule projections,
registers repo-local JSON MCP configs (plus Claude Desktop when
`~/.config/Claude` is present), registers the worktree and its projections with
`tetherd`, and performs an immediate `.tether/HEAD.md` sync if `tetherd` is
running.

### 3. Inspect status, list sessions, render `HEAD.md`, and link web chats

```sh
# Show daemon online/offline status, index counts, active branch, and detected harnesses
tether status

# List indexed sessions (use --unlinked to find pre-repo web brainstorms to link)
tether sessions --unlinked --limit 20

# Print current branch's compiled HEAD.md (falls back to .tether/HEAD.md on disk if offline)
tether head

# Emit harness-specific hook JSON envelopes on stdout
tether head --format claude    # {"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"..."}}
tether head --format codex     # Codex SessionStart JSON envelope
tether head --format copilot   # {"additionalContext":"..."}
tether head --format gemini    # {"additionalContext":"..."}
tether head --format cursor    # {"additionalContext":"..."}
tether head --json             # shorthand for --format json
tether head --branch main      # override branch

# Bind a global/web session ID to the current git repository
tether link chatgpt-web:<conversation-id>
```

Global flags available on every `tether` subcommand: `--socket <PATH>` and
`--path <DIR>`.

### 4. Connect read-only MCP (`tether mcp`)

`tether mcp` runs a stateless stdio MCP server exposing **only** two read-only
lookup tools (no write, delete, or checkpoint tools exist):

- `tether_search(query, project_path?, branch?, surface?, limit?)` — BM25
  full-text search across branch-visible session turns.
- `tether_get_turns(session_id, start_seq?, end_seq?, limit?)` — bounded,
  ordered turns for a specific session ID from `.tether/HEAD.md` or
  `tether_search`.

`tether init` automatically registers `tether mcp` in repo-local JSON configs
(`.mcp.json`, `opencode.json`, `.commandcode/mcp.json`, `.cursor/mcp.json`,
`.kiro/settings/mcp.json`, `.gemini/settings.json`, `.cline/mcp.json`) and in
Claude Desktop (`~/.config/Claude/claude_desktop_config.json`) when detected.
For user-global configs (`~/.codex/config.toml`,
`~/.gemini/config/mcp_config.json`, `~/.copilot/mcp-config.json`,
`~/.codeium/windsurf/mcp_config.json`), register `tether mcp` manually:

JSON (`mcpServers` schema):

```json
{
  "mcpServers": {
    "tether": {
      "command": "tether",
      "args": ["mcp"]
    }
  }
}
```

> **GUI MCP clients (`PATH` tip):** Desktop apps launched from a GUI (Claude
> Desktop, Cursor, LobeHub Desktop) often do not source `~/.profile` and may
> not have `~/.local/bin` on their inherited `PATH`. If a GUI client reports
> `tether` not found, either set `"command"` to the full path returned by
> `command -v tether` or install into `/usr/local/bin` via
> `TETHER_INSTALL_DIR=/usr/local/bin`.

TOML (`~/.codex/config.toml` — Codex CLI):

```toml
[mcp_servers.tether]
command = "tether"
args = ["mcp"]
```

### 5. Optional: capture web chats (`bridges/browser-ext/`)

Load the Manifest V3 WebExtension in `bridges/browser-ext/` to passively
capture chats from `chatgpt.com`, `claude.ai`, and `gemini.google.com` into
`http://127.0.0.1:7337/ingest`. See
[`bridges/browser-ext/README.md`](bridges/browser-ext/README.md) for Chromium
and Firefox setup steps, token configuration, and per-conversation pause
controls.

### 6. Try the interrupted-handoff demo

Run the self-contained demo showing web brainstorm -> interrupted harness ->
sibling collision warning -> clean-slate pickup in a second harness (see
[`demo/README.md`](demo/README.md)):

```sh
./scripts/demo          # deterministic offline run
./scripts/demo --live   # live fresh-session pickup via copilot -p
```

## Build from source

### Prerequisites

- **OS:** Linux or macOS (Unix domain sockets and `/dev/urandom` token generation)
- **Rust:** 1.88+ (workspace uses Rust Edition 2024 and let-chains; SQLite is
  bundled via `rusqlite`, so no system `libsqlite3` is required)
- **Git:** available on `$PATH`
- **Node.js (optional):** 18+ to run offline WebExtension tests under
  `bridges/browser-ext/`

### Compile & install

```sh
cargo build --release
```

Binaries are written to `target/release/tetherd` and `target/release/tether`.
To install them onto `~/.cargo/bin`:

```sh
cargo install --path crates/tether-daemon
cargo install --path crates/tether-cli
```

## Architecture

6-crate one-way Cargo workspace ([`specs/architecture.md`](specs/architecture.md)):

- `crates/tether-core` — Pure domain IR, UDS NDJSON RPC protocol, read-only MCP
  schemas (zero I/O, zero `tokio`, zero `rusqlite`).
- `crates/tether-parsers` — Stateless vendor log/export converters backed by
  sanitized regression fixtures in `fixtures/transcripts/`.
- `crates/tether-store` — Embedded SQLite (`bundled`, WAL + FTS5), idempotent
  ingest cursors, branch-lineage filtering, sibling worktree collision leases,
  and read-only external SQLite readers (`opencode.db`, Codex `state_5.sqlite`;
  the only crate importing `rusqlite`).
- `crates/tether-compiler` — Pure deterministic `.tether/HEAD.md` and rule
  projection renderer.
- `crates/tether-daemon` (`tetherd`) — `tokio`, `notify` watchers, debounced
  atomic writes, `0600` UDS RPC, and localhost `axum` `/ingest`.
- `crates/tether-cli` (`tether`) — Thin CLI (`init`, `link`, `head`, `status`,
  `sessions`, `daemon install`) and stateless `tether mcp` stdio shim.
- `bridges/browser-ext/` — Manifest V3 WebExtension (Chromium & Firefox)
  posting ChatGPT, Claude, and Gemini Web turns to `127.0.0.1` `/ingest`.

## Beta status & known limitations

Tether `v0.1.0` is a **beta** build. All 7 planned milestones (`M00`–`M06`) and
core end-to-end integration workstreams are implemented and passing
`./scripts/check` (**91 Rust tests + 10 WebExtension tests = 101 passing**),
live Turn-1 injection + branch isolation are verified across 6 harnesses
(Claude Code, Codex CLI, GitHub Copilot CLI, OpenCode, Command Code,
Antigravity), and an isolated release 100k-turn benchmark measured
`idle_rss_mib=8.19` (< 25 MiB), `head_uds_p95_ms=7.85` (< 15 ms), and
`search_100k_p95_ms=0.24` (< 25 ms).

Known beta limitations remaining before `v1.0`:

- **WebExtension live DOM selectors:** `bridges/browser-ext/` passes offline
  unit tests and mock-ingest E2E (`tests/e2e-optics/run_ci.py`), but selectors
  against live `chatgpt.com`, `claude.ai`, and `gemini.google.com` markup have
  not yet been verified in a live browser session and may require updates when
  upstream site DOM changes.
- **macOS background supervision:** `install.sh --service` and
  `tether daemon install` configure `systemd --user` on Linux; macOS `launchd`
  plist generation is not yet automated (start `tetherd` directly or via your
  preferred supervisor).
- **Hook CLI startup latency:** Release benchmark measured
  `hook_cli_p95_ms=10.63 ms` (just above the `< 10 ms` target in
  `specs/architecture.md` §8; warm UDS `tether head` is `7.85 ms`).
- **Beta ergonomics:** CLI flags, projection formats, and parser edge cases may
  evolve as beta feedback arrives before `v1.0`.

## Documentation

- [`specs/architecture.md`](specs/architecture.md) — System design, crate DAG,
  SQLite schema, worktree model, and resource budgets.
- [`specs/harness-matrix.md`](specs/harness-matrix.md) — Verified local and
  documented upstream integration paths across CLI, IDE, and web/desktop
  harnesses.
- [`specs/roadmap.md`](specs/roadmap.md) — Numbered milestones (`M00`–`M06`)
  with `requirements.md`, `design.md`, and `tasks.md`.
- [`specs/open-decisions.md`](specs/open-decisions.md) — Owner-resolved design
  choices (`OD-01`–`OD-07`).
- [`bridges/browser-ext/README.md`](bridges/browser-ext/README.md) — Web chat
  bridge setup and testing.
- [`demo/README.md`](demo/README.md) — Reproducible interrupted-handoff demo.
- [`CONTRIBUTING.md`](CONTRIBUTING.md) & [`SECURITY.md`](SECURITY.md) —
  Contribution workflow and security reporting.

## Verification

Activate the repository Git hooks once per clone and run the full verification
gate:

```sh
git config core.hooksPath scripts/hooks
./scripts/check
```

## License

MIT — see [`LICENSE`](LICENSE).
