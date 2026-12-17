# M00 Requirements — Workspace Scaffolding & `tether-core`

## Acceptance criteria

- **M00-R1:** WHEN `cargo check --workspace --all-targets` runs, THE SYSTEM SHALL
  compile all six crates (`tether-core`, `tether-parsers`, `tether-store`,
  `tether-compiler`, `tether-daemon`, `tether-cli`) with zero warnings.
- **M00-R2:** WHEN `./scripts/check` runs, THE SYSTEM SHALL enforce the one-way
  crate DAG (`specs/architecture.md` §2), reject `.unwrap()`/`.expect()` in
  non-test runtime code, and pass `cargo fmt --all -- --check`, `cargo clippy`,
  and `cargo test --workspace`.
- **M00-R3:** WHEN domain IR types (`Project`, `Session`, `Turn`, `Role`,
  `ToolStatus`, `BranchLease`) are serialized and deserialized via `serde_json`,
  THE SYSTEM SHALL preserve all fields losslessly with deterministic field names.
- **M00-R4:** WHEN UDS NDJSON RPC frames (`RpcRequest`, `RpcResponse`,
  `RpcError`) are encoded, THE SYSTEM SHALL serialize each frame as a single
  JSON line with no embedded unescaped newlines and support `search`,
  `get_turns`, `head`, `status`, and `link` methods.
- **M00-R5:** WHEN MCP tool input schemas (`TetherSearchArgs`,
  `TetherGetTurnsArgs`) are generated via `schemars`, THE SYSTEM SHALL expose
  only read-only lookup parameters and zero write/checkpoint/note schemas.
- **M00-R6:** WHEN `tether-core` is inspected, THE SYSTEM SHALL contain zero
  dependencies on `tokio`, `rusqlite`, `axum`, `notify`, or filesystem/network
  I/O.
