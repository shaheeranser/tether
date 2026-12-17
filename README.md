# Tether

**Tether** (`tether` CLI + `tetherd` background daemon) is a lightweight,
local-first Rust context engine that acts as a single source of truth for
project context across disconnected web/desktop AI chats and local coding
harnesses.

> **Status:** Core workspace (`M00`–`M06`) implemented and green under
> `./scripts/check` (78 Rust tests + 10 WebExtension tests), **not yet
> production-complete** — several end-to-end daemon/CLI integration gaps remain
> before v1.0 (see [Current status & known gaps](#current-status--known-gaps)).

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
  harness logs, watching git state, and accepting localhost `POST /ingest`
  payloads.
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

## Prerequisites

- **OS:** Linux or macOS (Unix domain sockets and `/dev/urandom` token generation)
- **Rust:** 1.88+ (workspace uses Rust Edition 2024 and let-chains; SQLite is
  bundled via `rusqlite`, so no system `libsqlite3` is required)
- **Git:** available on `$PATH`
- **Node.js (optional):** 18+ to run offline WebExtension tests under
  `bridges/browser-ext/`

## Build & install

Build both binaries (`tetherd` and `tether`) from the workspace root:

```sh
cargo build --release
```

Binaries are written to `target/release/tetherd` and `target/release/tether`.
To install them onto your Cargo `PATH` (`~/.cargo/bin`):

```sh
cargo install --path crates/tether-daemon
cargo install --path crates/tether-cli
```

## Quick start

### 1. Start the background daemon (`tetherd`)

Pass `--worktree <PATH>` (repeatable) for each git repository or worktree you
want `tetherd` to track and continuously compile `.tether/HEAD.md` for:

```sh
tetherd --worktree /path/to/your-repo
```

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
- Scans default local harness log roots (`~/.claude/projects`,
  `~/.codex/sessions`, `~/.commandcode/projects`,
  `~/.gemini/antigravity/brain`, `~/.copilot/session-state`) and writes
  `.tether/HEAD.md` atomically in each configured `--worktree`.

Useful `tetherd` flags:

```sh
tetherd \
  --worktree /path/to/repo-a \
  --worktree /path/to/repo-b-worktree \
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

> Note: `tether daemon install` (`OD-07`) is not yet implemented in the CLI.
> Generate and install the unit template manually:

```sh
mkdir -p ~/.config/systemd/user
tetherd --print-systemd-unit > ~/.config/systemd/user/tetherd.service
```

Edit `~/.config/systemd/user/tetherd.service` and append `--worktree /path/to/repo`
to `ExecStart=` for every repository you want continuously compiled, then
enable it:

```sh
systemctl --user daemon-reload
systemctl --user enable --now tetherd.service
journalctl --user -u tetherd.service -f
```

### 2. Initialize a git repository (`tether init`)

From inside a git repository or worktree:

```sh
# Auto-detect installed harnesses and configure turn-1 enforcement + info/exclude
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
`.gitignore`), writes harness hook configs and/or rule projection files, and
performs an immediate `.tether/HEAD.md` sync if `tetherd` is running.

### 3. Inspect status, render `HEAD.md`, and link web sessions

```sh
# Show daemon online/offline status, index counts, active branch, and detected harnesses
tether status

# Print current branch's compiled HEAD.md (falls back to .tether/HEAD.md on disk if tetherd is offline)
tether head

# Emit harness-specific hook JSON envelopes on stdout
tether head --format claude    # {"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"..."}}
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

### 4. Connect read-only MCP (`tether mcp`) to your harnesses

`tether mcp` runs a stateless stdio MCP server exposing **only**
`tether_search` and `tether_get_turns`.

> Note: `tether init` automatically writes MCP config for OpenCode
> (`opencode.json`). For other harnesses (Claude Code `.mcp.json`, Claude
> Desktop `~/.config/Claude/claude_desktop_config.json`, Cursor
> `.cursor/mcp.json`, Antigravity `~/.gemini/config/mcp_config.json`, Copilot
> `~/.copilot/mcp-config.json`), register `tether mcp` manually:

JSON (`mcpServers` schema — Claude Code, Claude Desktop, Cursor, Antigravity,
Gemini CLI, Cline, Kiro, Windsurf):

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

## Architecture

6-crate one-way Cargo workspace ([`specs/architecture.md`](specs/architecture.md)):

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
- `bridges/browser-ext/` — Manifest V3 WebExtension (Chromium & Firefox)
  posting ChatGPT, Claude, and Gemini Web turns to `127.0.0.1` `/ingest`.

## Current status & known gaps

All 7 planned milestones (`M00`–`M06`) are implemented and pass `./scripts/check`
(78 Rust tests + 10 WebExtension tests), and all core architectural invariants
hold. However, an end-to-end audit against the specs identified the following
gaps remaining before v1.0 daily-driver completeness:

- **Dynamic worktree & rule-projection registration (`M04-R3`, `M05-R1`):**
  `tether init` does not yet persist registered repositories or enabled rule
  projections to `tetherd`. `tetherd` currently requires `--worktree <PATH>`
  flags at startup and initializes `projections` to empty, so rule-projection
  files created by `tether init` (Antigravity, Cursor, Kiro, Copilot, Cline,
  Windsurf) remain static placeholders until projection config is wired into
  `tetherd`.
- **SQLite-backed harness readers (`OD-04`, `OD-05`, `M02-R6`):**
  `tether-parsers::opencode` converts OpenCode v1/v2 row dumps, but
  `tether-store` / `tetherd` do not yet read `~/.local/share/opencode/opencode.db`
  or enrich Codex sessions from `~/.codex/state_5.sqlite`.
- **Live local transcript pipeline edge cases:**
  - Antigravity `transcript.jsonl` files currently fall back to the filename
    stem (`"transcript"`) rather than extracting `<conversation-id>` from the
    parent directory path, causing multiple Antigravity sessions to collide.
  - Copilot CLI (`checkpoints/index.md`) and Command Code (`.meta.json`)
    sidecar files are parsed in unit tests but not yet loaded alongside
    primary files by `tetherd`'s watcher pipeline.
  - Incremental tailing of Codex `.jsonl` files past byte offset 0 can fall
    back to the filename stem instead of reusing the line-1 `session_meta` ID.
- **CLI ergonomics & MCP auto-registration (`OD-01`, `OD-07`):**
  - `tether daemon install` (`OD-07`) is not yet implemented (use
    `tetherd --print-systemd-unit` manually).
  - Automatic MCP registration in `tether init` is only implemented for
    OpenCode; other harnesses and Claude Desktop (`OD-01`) require manual MCP
    configuration.
  - `tether link` / `tether init --link` requires the target repository to
    already exist in `tetherd`'s `projects` table (start `tetherd --worktree
    <repo>` first), and there is no `tether sessions` command yet to list
    unlinked session IDs.
- **Unverified budgets & live web DOM selectors:**
  - Resource/latency budgets in `specs/architecture.md` §8 (idle RSS < 25 MiB,
    100k-turn FTS5 search p95 < 25 ms, warm UDS `tether head` p95 < 15 ms) have
    not yet been benchmarked.
  - `bridges/browser-ext/` DOM adapters are verified against offline fixtures
    only, not live `chatgpt.com`, `claude.ai`, or `gemini.google.com` sessions.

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
