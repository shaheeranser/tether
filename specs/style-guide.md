# Style Guide — Rust

Authoritative code standards for all Rust crates in Tether.

## 1. One concern per file and neatcode placement

Each module owns one type, one adapter, or one clearly bounded responsibility.
If a filename needs `utils`, `helpers`, or `common`, split it by concrete
responsibility.

Before adding code, follow the placement protocol:

1. State the responsibility in one sentence (no "and").
2. Match against the crate DAG in [`architecture.md`](architecture.md) §2.
3. Place by responsibility, not by which file happens to be open.
4. Start every module with a one-line `//!` responsibility doc comment. No ASCII
   banners or section divider comments.

Treat ~400 lines per file, ~50 lines per function, and nesting depth > 4 as
cohesion review signals.

## 2. Crate boundary enforcement

- `tether-core`: zero I/O, zero `tokio`, zero `rusqlite`. Pure types, protocol
  frames, and MCP schemas only.
- `tether-parsers`: stateless converters only. Depends only on `tether-core`
  and serialization/decompression crates.
- `tether-store`: the **only** crate permitted to import `rusqlite`.
- `tether-compiler`: pure deterministic rendering from a snapshot + git state.
  Zero filesystem I/O, zero `rusqlite`.
- `tether-daemon`: owns `tokio`, `notify`, `axum`, UDS server, and atomic file
  writes.
- `tether-cli`: thin CLI + stdio `rmcp` shim over UDS. Never imports
  `tether-store`, `tether-parsers`, or `tether-compiler`.

## 3. Error handling and runtime safety

- **No `.unwrap()` or `.expect()` in non-test runtime code.** Use `?`, typed
  errors (`thiserror`), or explicit fallback handling.
- Validate untrusted external inputs (harness logs, SQLite rows, HTTP `/ingest`
  payloads, UDS frames, file paths) once at the boundary; trust validated types
  inward. Malformed log lines or truncated JSONL tails are expected runtime
  conditions — skip or report via `tracing::warn!`, never panic.
- `stdout` is strictly reserved for command output (`tether head`, `tether status`)
  and MCP JSON-RPC (`tether mcp`). All diagnostics go to `stderr` via `tracing`.
- Never log raw transcript content, secrets, or tokens in diagnostics.

## 4. Comments and naming

- Comments explain **why** (invariants, protocol quirks, safety constraints),
  never **what** the code visibly does.
- Keep types and fields private (`pub(crate)` or private) unless a downstream
  crate genuinely needs them.
- Inject clocks, paths, and transport traits so unit tests run 100% offline and
  deterministically without touching `$HOME` or spawning real daemons.

## 5. Testing expectations

- Table-driven tests by default for parser, lineage-filter, and compiler logic.
- Sanitized regression fixtures in `fixtures/transcripts/` for every parser;
  golden snapshot tests for `tether-compiler` `HEAD.md` output and token caps.
- Idempotence tests for `tether-store` ingestion (`(surface, external_id)` +
  `seq`) and property/edge tests for branch-lineage visibility and sibling
  worktree file-collision intersection.
- Bug fixes include a regression test that fails before the fix.
- All unit tests run completely offline and touch only `tempdir` paths.

## 6. Dependencies and concurrency

- Standard library first. Record every new crate in
  [`architecture.md`](architecture.md) §9 with its license before adding it to
  `Cargo.toml`.
- Bound all channels, HTTP request bodies, debounce timers, and query result
  limits. Every spawned async task in `tetherd` must have an owner and clean
  shutdown path.
