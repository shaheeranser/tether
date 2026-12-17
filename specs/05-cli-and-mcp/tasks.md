# M05 Tasks — `tether-cli` (`tether` CLI & Read-Only MCP Shim)

- [x] **M05-T01** (`M05-R7`): Implement `client.rs` UDS NDJSON client with
  mock-socket round-trip and offline-daemon error tests.
- [x] **M05-T02** (`M05-R1`): Implement `adapters.rs` `HarnessInjectAdapter`
  registry (idempotent hook registration + rule projection config + capability
  tier reporting) with tempdir tests.
- [x] **M05-T03** (`M05-R1`, `M05-R2`, `M05-R3`, `M05-R4`): Implement
  `commands/{init,link,head,status}.rs` including `tether head` `--format`
  envelopes and offline `.tether/HEAD.md` fallback.
- [x] **M05-T04** (`M05-R5`, `M05-R6`): Implement `mcp.rs` using `rmcp` +
  `schemars` exposing only `tether_search` and `tether_get_turns`, with a
  stdio protocol test verifying stdout purity and exact tool list.
- [x] **M05-T05** (`M05-R7`): Run `./scripts/check` and end-to-end smoke test
  (`tetherd` + `tether init` + `tether head` + `tether mcp` initialize/list/call).
