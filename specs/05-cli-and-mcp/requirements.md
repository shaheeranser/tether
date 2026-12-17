# M05 Requirements — `tether-cli` (`tether` CLI & Read-Only MCP Shim)

## Acceptance criteria

- **M05-R1:** WHEN `tether init [--link <session-id>] [--harness <id>...]` runs
  in a git repository, THE SYSTEM SHALL register the repository with `tetherd`,
  exclude `.tether/HEAD.md` and projected rule files via
  `<git-common-dir>/info/exclude`, configure turn-1 enforcement through the
  capability-driven `HarnessInjectAdapter` registry (hooks and/or always-on
  rule projections per `specs/harness-matrix.md`), and optionally link a
  pre-repo session.
- **M05-R2:** WHEN `tether link <session-id>` runs inside a git repository,
  THE SYSTEM SHALL forward a `link` RPC to `tetherd` binding that global
  session to the current project.
- **M05-R3:** WHEN `tether head` runs (directly or from a harness `SessionStart`
  / `PromptSubmit` hook), THE SYSTEM SHALL print the current branch's compiled
  `HEAD.md` to `stdout` (with optional `--json` hook envelope formatting for
  harnesses requiring JSON `additionalContext`) and fall back gracefully to
  `.tether/HEAD.md` on disk if `tetherd.sock` is unavailable (per `OD-07`).
- **M05-R4:** WHEN `tether status` runs, THE SYSTEM SHALL query `tetherd` over
  UDS and display daemon health, indexed session/turn counts, active worktree
  branch, and detected harness adapters.
- **M05-R5:** WHEN `tether mcp` runs over stdio using `rmcp`, THE SYSTEM SHALL
  advertise and serve **only** `tether_search` and `tether_get_turns`,
  forwarding every call over UDS to `tetherd`, with zero write/checkpoint tools.
- **M05-R6:** WHEN `tether mcp` runs, THE SYSTEM SHALL reserve `stdout`
  exclusively for MCP JSON-RPC frames and write all diagnostics to `stderr`.
- **M05-R7:** WHEN `tether-cli` is inspected, THE SYSTEM SHALL depend only on
  `tether-core` among workspace crates (never importing `tether-store`,
  `tether-parsers`, `tether-compiler`, or `tether-daemon`).
