# M00 Design — Workspace Scaffolding & `tether-core`

## 1. Purpose

Establish the 6-crate Cargo workspace and the pure shared contract in
`crates/tether-core` so that `01-store`, `02-parsers`, and `03-compiler` can
develop independently without circular dependencies or protocol drift.

## 2. Module layout (`crates/tether-core/src/`)

- `lib.rs` — public re-exports of domain IR, RPC protocol, and MCP schemas.
- `model.rs` — `Project`, `Session`, `Turn`, `Role`, `ToolStatus`,
  `BranchLease`, `HeadSnapshot`, `GitState`, `TokenBudget`.
- `protocol.rs` — UDS NDJSON `RpcRequest`, `RpcMethod`, `RpcResponse`,
  `RpcError`, `ErrorCode`, and request/response payload structs.
- `mcp.rs` — `TetherSearchArgs`, `TetherSearchHit`, `TetherGetTurnsArgs`,
  `TetherGetTurnsResult` deriving `Serialize`, `Deserialize`, and
  `schemars::JsonSchema`.
- `error.rs` — `CoreError` (`thiserror`).

## 3. Workspace Cargo conventions

- Root `Cargo.toml` defines `[workspace]` (`resolver = "2"`, `edition = "2024"`
  or `"2021"` matching installed `rustc`), `[workspace.dependencies]`, and
  strict `[workspace.lints.clippy]` (`unwrap_used = "deny"`,
  `expect_used = "deny"`).
- Stub crates (`tether-parsers`, `tether-store`, `tether-compiler`,
  `tether-daemon`, `tether-cli`) start with minimal compiling entry points and
  only their allowed DAG dependencies.

## 4. Failure modes

- **Accidental DAG violation:** caught immediately by `scripts/check-boundaries`
  on `Cargo.toml`.
- **Protocol schema drift:** pinned by round-trip unit tests in
  `tether-core/src/protocol.rs` and `mcp.rs`.

## 5. Open decisions

None. `00-scaffolding` has no blocking `OD-xx` items.
