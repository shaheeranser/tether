# M02 Tasks — `tether-parsers`

- [x] **M02-T01** (`M02-R1`): Define `HarnessIngestAdapter`, `ParseBatch`, and
  `ParserRegistry` in `crates/tether-parsers/src/lib.rs`.
- [x] **M02-T02** (`M02-R2`, `M02-R8`, `M02-R9`): Implement `claude_code.rs`
  with incremental byte-offset tailing and fixture test against
  `fixtures/transcripts/claude-code/session-sample.jsonl`.
- [x] **M02-T03** (`M02-R3`, `M02-R8`, `M02-R9`): Implement `codex.rs` (with
  `.jsonl.zst` per `OD-04` Option 1) and fixture test against
  `fixtures/transcripts/codex/rollout-sample.jsonl`.
- [x] **M02-T04** (`M02-R4`, `M02-R8`, `M02-R9`): Implement `command_code.rs`
  and fixture test against `fixtures/transcripts/command-code/`.
- [x] **M02-T05** (`M02-R5`, `M02-R8`, `M02-R9`): Implement `antigravity.rs`
  and fixture test against `fixtures/transcripts/antigravity/transcript-sample.jsonl`.
- [x] **M02-T06** (`M02-R6`, `M02-R9`): Implement `opencode.rs` stateless
  v1/v2 row converter and fixture test matching
  `fixtures/transcripts/opencode/schema-sample.sql`.
- [x] **M02-T07** (`M02-R7`, `M02-R9`): Implement `copilot_cli.rs` and
  `http_ingest.rs` with fixture and malformed-input tests.
- [x] **M02-T08** (`M02-R9`): Run `./scripts/check` and confirm zero
  `rusqlite`/`tokio` leaks in `tether-parsers` and all fixture tests green.
