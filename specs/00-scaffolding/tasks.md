# M00 Tasks — Workspace Scaffolding & `tether-core`

- [ ] **M00-T01** (`M00-R1`, `M00-R2`): Create root `Cargo.toml` with
  6-crate workspace members, shared dependency versions, and Clippy lints.
- [ ] **M00-T02** (`M00-R1`, `M00-R6`): Scaffold empty compiling library/binary
  crates under `crates/{tether-core,tether-parsers,tether-store,tether-compiler,tether-daemon,tether-cli}`.
- [ ] **M00-T03** (`M00-R3`, `M00-R6`): Implement `tether-core::model`
  (`Project`, `Session`, `Turn`, `BranchLease`, `HeadSnapshot`, `GitState`,
  `TokenBudget`) with serde round-trip tests.
- [ ] **M00-T04** (`M00-R4`): Implement `tether-core::protocol` NDJSON RPC
  request/response/error types with round-trip and single-line framing tests.
- [ ] **M00-T05** (`M00-R5`): Implement `tether-core::mcp` read-only tool
  schemas (`tether_search`, `tether_get_turns`) with `schemars` snapshot tests.
- [ ] **M00-T06** (`M00-R1`, `M00-R2`): Run `./scripts/check` and confirm
  boundary check, `cargo fmt`, `cargo clippy -D warnings`, and `cargo test`
  all pass.
