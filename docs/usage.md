# Tether Usage & Reference Guide

Detailed CLI, daemon, MCP, WebExtension, and source-build documentation for
Tether (`v0.1.0` beta).

## Installer options (`install.sh`)

Default per-user install (Linux & macOS, `amd64` / `arm64`, installs `tether`
and `tetherd` into `~/.local/bin` after verifying SHA-256 `checksums.txt`):

```sh
curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | bash
```

- **Install and enable the `systemd --user` service (Linux):**
  ```sh
  curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | bash -s -- --service
  ```
- **System-wide or custom bin directory** (`TETHER_INSTALL_DIR` or `--dir`):
  ```sh
  TETHER_INSTALL_DIR=/usr/local/bin curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | sudo bash
  ```
- **Pin a specific tag or `latest`:** `TETHER_VERSION=<TAG>` or `--version <TAG>`.
- **Uninstall** (removes `tether`, `tetherd`, the `systemd --user` unit, and the
  `PATH` block in `~/.profile`; leaves config and SQLite data intact unless
  `--purge` is passed):
  ```sh
  curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | bash -s -- --uninstall
  ```
- Use `tether --version` and `tetherd --version` when filing bug reports.

## Background daemon (`tetherd`)

`tetherd` is the out-of-band background daemon (**not** an MCP stdio server —
MCP clients always invoke `tether mcp`).

```sh
tetherd
```

Repositories initialized with `tether init` register dynamically in
`~/.config/tether/worktrees.json`. You can also pass `--worktree <PATH>`
(repeatable) at startup.

### Runtime files & watched stores

- **SQLite database (WAL + FTS5):** `$XDG_DATA_HOME/tether/tether.db`
  (fallback `~/.local/share/tether/tether.db`)
- **Owner-only (`0600`) UDS RPC socket:** `$XDG_RUNTIME_DIR/tether/tetherd.sock`
  (fallback `~/.tether/tetherd.sock`)
- **Bearer token (`0600`) & worktree registry:**
  `$XDG_CONFIG_HOME/tether/ingest.token` and `worktrees.json`
  (fallback `~/.config/tether/`)
- **Localhost HTTP ingest:** `http://127.0.0.1:7337` (`GET /health`,
  bearer-authenticated `POST /ingest`)
- **Default local harness stores watched:**
  - `~/.claude/projects` (Claude Code)
  - `~/.codex/sessions` + `~/.codex/state_5.sqlite` (Codex CLI)
  - `~/.local/share/opencode/opencode.db` (OpenCode v2/v1 SQLite)
  - `~/.commandcode/projects` (Command Code + `.meta.json`)
  - `~/.gemini/antigravity/brain` (Antigravity)
  - `~/.copilot/session-state` (GitHub Copilot CLI `workspace.yaml` +
    `checkpoints/index.md`)

### Flags & logging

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

All daemon diagnostics go to `stderr` (control verbosity with `RUST_LOG=debug`
or `RUST_LOG=info`); `stdout` stays empty. Stop cleanly with `SIGINT` or
`SIGTERM`.

### Running `tetherd` as a `systemd --user` service (Linux)

If you did not pass `--service` to `install.sh`:

```sh
tether daemon install
systemctl --user daemon-reload
systemctl --user enable --now tetherd.service
journalctl --user -u tetherd.service -f
```

Use `tetherd --print-systemd-unit` to inspect the unit template without writing
it.

## CLI reference (`tether`)

Global flags available on every subcommand: `--socket <PATH>` and
`--path <DIR>`.

### Initialize a repository (`tether init`)

```sh
# Auto-detect installed harnesses, update info/exclude, register worktree, sync HEAD.md
tether init

# Target specific harnesses and injection modes (auto | hook-only | rule-only | both)
tether init --harness claude-code --harness codex
tether init --harness cursor --mode both

# Link a pre-repo web/global session at init time
tether init --link chatgpt-web:<conversation-id>
```

Supported `--harness` IDs: `claude-code`, `codex`, `opencode`, `command-code`,
`antigravity`, `copilot`, `kiro`, `gemini-cli`, `cline`, `cursor`, `windsurf`,
`aider`.

`tether init` keeps tracked `.gitignore` untouched by writing exclusions only to
`<git-common-dir>/info/exclude`.

### Status, sessions, `HEAD.md`, and linking

```sh
tether status                         # daemon health, index counts, branch, detected harnesses
tether sessions --unlinked --limit 20 # list captured pre-repo/web sessions
tether link chatgpt-web:<id>          # bind a global/web session to the current repo

tether head                           # print branch HEAD.md (falls back to disk if offline)
tether head --branch main             # override branch
tether head --format claude           # Claude Code SessionStart JSON envelope
tether head --format codex            # Codex SessionStart JSON envelope
tether head --format copilot          # {"additionalContext":"..."}
tether head --format gemini           # {"additionalContext":"..."}
tether head --format cursor           # {"additionalContext":"..."}
tether head --json                    # shorthand for --format json
```

## Connect read-only MCP (`tether mcp`)

`tether mcp` runs a stateless stdio MCP server exposing **only** two read-only
tools (no write, delete, or checkpoint tools exist):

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

TOML (`~/.codex/config.toml` — Codex CLI):

```toml
[mcp_servers.tether]
command = "tether"
args = ["mcp"]
```

> **GUI MCP clients (`PATH` tip):** Desktop apps launched from a GUI (Claude
> Desktop, Cursor, LobeHub Desktop) often do not source `~/.profile` and may
> not have `~/.local/bin` on their inherited `PATH`. If a GUI client reports
> `tether` not found, set `"command"` to the full path returned by
> `command -v tether` or install into `/usr/local/bin` via
> `TETHER_INSTALL_DIR=/usr/local/bin`.

## Build from source & verification

### Prerequisites

- **OS:** Linux or macOS (Unix domain sockets and `/dev/urandom`)
- **Rust:** 1.88+ (Edition 2024; SQLite is bundled via `rusqlite`, so no system
  `libsqlite3` is required)
- **Git:** on `$PATH`
- **Node.js (optional):** 18+ for offline WebExtension tests under
  `bridges/browser-ext/`

### Build & test

```sh
cargo build --release
cargo install --path crates/tether-daemon
cargo install --path crates/tether-cli

# Full repository verification gate
git config core.hooksPath scripts/hooks
./scripts/check
```

## Related docs

- [`docs/beta-status.md`](beta-status.md) — `v0.1.0` beta verification status,
  benchmarks, architecture summary, and known limitations.
- [`bridges/browser-ext/README.md`](../bridges/browser-ext/README.md) — Web chat
  bridge setup (ChatGPT, Claude, Gemini Web).
- [`demo/README.md`](../demo/README.md) — Reproducible interrupted-handoff demo.
- [`specs/architecture.md`](../specs/architecture.md) — System design, crate
  DAG, SQLite schema, and resource budgets.
- [`specs/harness-matrix.md`](../specs/harness-matrix.md) — Verified local and
  upstream harness integration paths.
