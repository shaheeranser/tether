# M02 Requirements — `tether-parsers` (Adapter Registry & Verified Parsers)

## Acceptance criteria

- **M02-R1:** WHEN a new harness ingestion source is registered, THE SYSTEM
  SHALL expose it through a capability-driven `HarnessIngestAdapter` trait and
  `ParserRegistry` without changing `tether-core` or `tether-store`.
- **M02-R2:** WHEN `claude-code` JSONL transcripts are parsed, THE SYSTEM SHALL
  extract `sessionId`, `cwd`, `gitBranch`, `ai-title`, user/assistant turns,
  and failing tool traces (`is_error: true` / `toolUseResult`) deterministically.
- **M02-R3:** WHEN `codex` rollout transcripts (`.jsonl` and, if `OD-04`
  approves, `.jsonl.zst`) are parsed, THE SYSTEM SHALL extract `session_meta`
  (`id`, `cwd`) and `response_item` (`message`) turns ordered by `ordinal`.
- **M02-R4:** WHEN `command-code` JSONL transcripts + `.meta.json` are parsed,
  THE SYSTEM SHALL extract `session` (`id`, `cwd`) and `message` records into
  ordered `Turn` values.
- **M02-R5:** WHEN `antigravity` `transcript.jsonl` files are parsed, THE
  SYSTEM SHALL map `USER_INPUT`, `PLANNER_RESPONSE`, and `GENERIC` records
  ordered by `step_index` into `Turn` values.
- **M02-R6:** WHEN `opencode` SQLite row exports/records (v1 and v2 per `OD-05`)
  are converted, THE SYSTEM SHALL map `session`/`session_v2`,
  `message`/`session_message`, and `part`/`session_part` JSON payloads into
  `Session` and `Turn` values without importing `rusqlite` into `tether-parsers`.
- **M02-R7:** WHEN `copilot-cli` `workspace.yaml` and `checkpoints/index.md`
  are parsed (per `OD-02`), THE SYSTEM SHALL extract session metadata and
  checkpoint summaries into `Session` and `Turn` values.
- **M02-R8:** WHEN any parser encounters a truncated trailing JSONL line or
  unknown event `type`, THE SYSTEM SHALL skip it cleanly without panicking and
  return the exact safe byte offset for incremental tailing.
- **M02-R9:** WHEN `cargo test -p tether-parsers` runs, THE SYSTEM SHALL
  validate every supported parser against its sanitized regression fixture in
  `fixtures/transcripts/`.
