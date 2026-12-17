# M01 Tasks — `tether-store`

- [ ] **M01-T01** (`M01-R1`, `M01-R8`): Add `rusqlite` (`bundled`) to
  `crates/tether-store/Cargo.toml` and implement `schema.rs` with WAL/pragmas,
  tables, `turns_fts`, and sync triggers.
- [ ] **M01-T02** (`M01-R2`, `M01-R3`, `M01-R7`): Implement `ingest.rs`
  transactional upserts, cursor persistence, and `link_session`, with
  idempotence unit tests.
- [ ] **M01-T03** (`M01-R4`, `M01-R5`): Implement `query.rs` FTS5 BM25 search,
  query sanitization, `get_turns`, and branch-lineage visibility filter, with
  table-driven tests proving sibling unmerged branches are excluded.
- [ ] **M01-T04** (`M01-R6`): Implement `leases.rs` worktree lease upsert,
  stale lease pruning, and sibling file-collision intersection tests.
- [ ] **M01-T05** (`M01-R4`): Implement `load_head_snapshot` producing a
  deterministic `tether_core::HeadSnapshot` ready for `tether-compiler`.
- [ ] **M01-T06** (`M01-R8`): Run `./scripts/check` and verify all offline
  tempdir store tests and boundary checks pass.
