# M02 Design — `tether-parsers` (Adapter Registry & Verified Parsers)

## 1. Purpose

Convert raw vendor session logs, rollouts, and normalized HTTP `/ingest`
payloads into `tether-core` `Session` and `Turn` values using pure, stateless
parsers backed by sanitized fixtures.

## 2. Crate boundary note for SQLite-backed harnesses (OpenCode, Codex `state_5.sqlite`)

Per `specs/architecture.md` §2, `tether-store` is the **only** crate permitted
to import `rusqlite`. Therefore:

- `tether-parsers` defines pure row-to-turn converters (e.g.,
  `opencode::parse_rows(rows: OpenCodeRawSession) -> ParsedSession`) operating
  on plain Rust structs/JSON strings.
- Read-only SQLite reading of external harness DBs (OpenCode `opencode.db`,
  Codex `state_5.sqlite`) is either performed via a read-only reader helper in
  `tether-store` (returning raw row structs to `tether-daemon`, which passes
  them to `tether-parsers`) so the `rusqlite` isolation invariant holds 100%.

## 3. Module layout (`crates/tether-parsers/src/`)

- `lib.rs` — `HarnessIngestAdapter`, `IngestCapability`, `ParseBatch`,
  `ParserRegistry`.
- `claude_code.rs` — JSONL incremental parser (`~/.claude/projects/*/*.jsonl`).
- `codex.rs` — JSONL (+ optional `.jsonl.zst` streaming) rollout parser.
- `command_code.rs` — JSONL + `.meta.json` parser.
- `antigravity.rs` — `transcript.jsonl` parser.
- `opencode.rs` — stateless v1/v2 JSON row-to-turn converter.
- `copilot_cli.rs` — `workspace.yaml` + `checkpoints/index.md` parser.
- `http_ingest.rs` — normalized `POST /ingest` payload validator/converter for
  browser/desktop bridges.
- `error.rs` — `ParseError` (`thiserror`).

## 4. Incremental byte-offset tailing

Each JSONL parser accepts `(&[u8], start_offset: u64)` and returns
`ParseBatch { session_meta, turns, next_offset }`. If the final line lacks a
trailing `\n` or fails JSON parsing at EOF (mid-write by a live harness),
`next_offset` stops at the end of the last complete line so the next tail tick
retries cleanly.

## 5. Open decisions (resolved 2026-12-17)

- **`OD-02`** (Option 1): Ingest Copilot CLI `workspace.yaml` +
  `checkpoints/index.md` when `events.jsonl` is absent.
- **`OD-04`** (Option 1): Support streaming `.jsonl.zst` decompression via
  `zstd` alongside active `.jsonl` rollouts.
- **`OD-05`** (Option 1): Prefer OpenCode v2 (`session_v2` / `session_message`
  / `session_part`) and fall back to v1 for any `session_id` absent from
  `session_v2`.
