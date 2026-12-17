# M05 Design — `tether-cli` (`tether` CLI & Read-Only MCP Shim)

## 1. Purpose

Thin, fast-starting user and harness interface (`tether`) providing repository
initialization, harness turn-1 enforcement registration, `tether head` hook
output, `tether status`, `tether link`, and the stateless `tether mcp` stdio
server (`rmcp` + `schemars`).

## 2. Module layout (`crates/tether-cli/src/`)

- `main.rs` — `clap` command routing, `tracing` stderr init, exit codes.
- `client.rs` — synchronous/async UDS NDJSON client talking to `tetherd.sock`.
- `adapters.rs` — capability-driven `HarnessInjectAdapter` registry covering
  the harnesses in `specs/harness-matrix.md` (Claude Code, Codex, OpenCode,
  Command Code, Antigravity, Copilot CLI/VS Code, Kiro, Gemini CLI, Cline,
  Cursor, Windsurf, Aider) with explicit capability tier reporting.
- `commands/` — thin handlers (`init.rs`, `link.rs`, `head.rs`, `status.rs`).
- `mcp.rs` — stateless `rmcp` stdio server registering exclusively
  `tether_search` and `tether_get_turns`.

## 3. Hook output modes (`tether head`)

Different harnesses consume `SessionStart` / `PromptSubmit` stdout differently:
- Plain markdown (`tether head`) for harnesses that inject raw stdout.
- Structured JSON envelope (`tether head --format claude|copilot|gemini|cursor`)
  for harnesses expecting `{"additionalContext": "..."}` or equivalent strict
  JSON on stdout.

## 4. Failure modes

- **`tetherd` offline during `tether head`:** read `.tether/HEAD.md` directly
  from disk and exit `0` within < 5 ms so session startup is never blocked;
  emit a single concise warning to `stderr`.
- **`tetherd` offline during `tether mcp`:** return a structured MCP tool error
  telling the agent `tetherd` is not running without crashing the stdio loop.

## 5. Open decisions

- **`OD-02`**: Dual-mode hook + rule projection default for Copilot/Cursor/Kiro.
- **`OD-07`**: Disk fallback vs. on-demand `tetherd` auto-spawn.
