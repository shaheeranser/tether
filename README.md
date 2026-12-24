# Tether

[![Release: v0.1.0 Beta](https://img.shields.io/badge/release-v0.1.0--beta-f59e0b.svg)](https://github.com/shaheeranser/tether/releases/tag/v0.1.0)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Shared, local-first project memory across your AI chats and coding agents.
Brainstorm in ChatGPT, Claude, or Gemini — then jump into any local coding
harness, switch models after a rate limit, or work across parallel
`git worktree` checkouts without copy-pasting prompts or re-explaining your
project.

> **Beta build (`v0.1.0`):** Early beta release for Linux and macOS. See
> [docs/beta-status.md](docs/beta-status.md) for verified harnesses and known
> limitations before `v1.0`.

## What it does

- **Carries web research straight into your repo:** Link a ChatGPT, Claude, or
  Gemini Web conversation to a repository and every local coding agent sees the
  decisions from turn 1.
- **Seamless mid-task handoffs:** Hit a rate limit in one coding agent and open
  another — the fresh session starts with your current git state, recent
  failing errors, and session history automatically.
- **Zero memory overhead:** Capture runs quietly in the background (`tetherd`).
  Agents never spend tokens writing summaries or calling memory write tools.
- **Branch-safe parallel worktrees:** Agents in separate `git worktree`
  checkouts never leak unmerged sibling branch context into each other, while
  still getting warned when two branches edit the same file.
- **Read-only recall on demand:** Agents can search older turns whenever needed
  via `tether mcp` (`tether_search` and `tether_get_turns`) — completely local,
  with no cloud sync or local LLM required.

**Supported coding harnesses:** Claude Code, Codex CLI, GitHub Copilot CLI,
OpenCode, Command Code, Antigravity, Cursor, Kiro, Gemini CLI, Cline, Windsurf,
and Aider — plus ChatGPT, Claude, and Gemini Web via the optional
[browser extension](bridges/browser-ext/README.md).

## Install (`v0.1.0` Beta)

Linux or macOS (`amd64` / `arm64`) — no Rust toolchain or build step:

```sh
curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | bash
```

Verifies the download against published SHA-256 checksums and installs `tether`
and `tetherd` into `~/.local/bin` (no root required).

- Add `--service` on Linux to also install and enable the `systemd --user` unit:
  `... | bash -s -- --service`
- Set `TETHER_INSTALL_DIR=/usr/local/bin` for a system-wide install (handy for
  GUI MCP clients that don't load `~/.profile`).
- Uninstall anytime (add `--purge` to also remove config and database):
  ```sh
  curl -fsSL https://github.com/shaheeranser/tether/releases/download/v0.1.0/install.sh | bash -s -- --uninstall
  ```

## Quick start

```sh
# 1. Start the background daemon (or run `tether daemon install` on Linux)
tetherd

# 2. Initialize Tether in a git repo (auto-detects installed harnesses, keeps git status clean)
cd /path/to/your-repo
tether init

# 3. Check status, or link a captured web brainstorm
tether status
tether sessions --unlinked
tether link <session-id>
```

- **Read-only MCP (`tether mcp`):** `tether init` wires up `tether mcp`
  (`tether_search`, `tether_get_turns`) automatically for repo-local configs
  and Claude Desktop. For global configs or GUI client `PATH` tips, see
  [docs/usage.md](docs/usage.md#connect-read-only-mcp-tether-mcp).
  *(Note: `tetherd` is the background daemon, not an MCP server.)*
- **Web chats:** Load the Manifest V3 extension in
  [`bridges/browser-ext/`](bridges/browser-ext/README.md) to capture ChatGPT,
  Claude, and Gemini Web chats locally.
- **Demo:** Run `./scripts/demo` (offline) or `./scripts/demo --live` to see a
  full interrupted handoff end to end ([`demo/README.md`](demo/README.md)).

## Build from source

Requires Rust 1.88+ and Git (SQLite is bundled):

```sh
cargo install --path crates/tether-daemon
cargo install --path crates/tether-cli
```

## Documentation & contributing

- [Usage & CLI reference](docs/usage.md) — Daemon flags, `systemd --user`,
  `tether` commands, and manual MCP configuration.
- [Beta status & architecture](docs/beta-status.md) — Verification results,
  benchmarks, crate layout, and known `v0.1.0` beta limitations.
- [Architecture & specs](specs/roadmap.md) — Normative design specs and harness
  matrix.
- [CONTRIBUTING.md](CONTRIBUTING.md) · [AGENTS.md](AGENTS.md) ·
  [SECURITY.md](SECURITY.md)

## License

MIT — see [LICENSE](LICENSE).
