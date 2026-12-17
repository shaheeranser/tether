---
trigger: glob
globs: crates/**/*.rs,Cargo.toml,crates/*/Cargo.toml
---

# Rust Crate Boundaries & Runtime Safety

Enforce the one-way 6-crate DAG defined in `specs/architecture.md` §2 and
`specs/style-guide.md`:

- `tether-core`: zero I/O, zero `tokio`, zero `rusqlite`.
- `tether-parsers`: stateless converters only; depends only on `tether-core`
  and serialization/decompression crates. Every parser requires sanitized
  regression fixtures in `fixtures/transcripts/`.
- `tether-store`: the **only** crate permitted to import `rusqlite`.
- `tether-compiler`: pure deterministic renderer; depends only on `tether-core`.
- `tether-daemon`: owns `tokio`, `notify`, `axum`, UDS server, atomic writes.
- `tether-cli`: thin CLI + stdio `rmcp` shim; depends only on `tether-core`.

Runtime rules:
- **No `.unwrap()` or `.expect()`** in non-test runtime code.
- `stdout` is reserved for protocol/command output; all diagnostics go to
  `stderr` via `tracing`.
- Start every module with a one-line `//!` responsibility doc comment.
- Run `./scripts/check` before finishing any Rust change.
