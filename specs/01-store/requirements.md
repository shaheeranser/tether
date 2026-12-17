# M01 Requirements — `tether-store` (SQLite, FTS5, Lineage & Leases)

## Acceptance criteria

- **M01-R1:** WHEN `Store::open(path)` initializes a database, THE SYSTEM SHALL
  enable `PRAGMA journal_mode = WAL`, `PRAGMA synchronous = NORMAL`,
  `PRAGMA busy_timeout = 5000`, and `PRAGMA foreign_keys = ON`, and apply
  idempotent schema migrations.
- **M01-R2:** WHEN a session or turn is ingested repeatedly with the same
  `(surface, external_id)` or `(session_id, seq)`, THE SYSTEM SHALL upsert
  idempotently without duplicating rows or corrupting `turns_fts`.
- **M01-R3:** WHEN `ingest_cursors` are read and updated, THE SYSTEM SHALL
  persist `(source_key, byte_offset, last_seq, mtime_ns)` transactionally
  alongside ingested turns so crashes never skip or duplicate turns.
- **M01-R4:** WHEN `search` or `head_snapshot` queries sessions for project `P`
  on branch `B` (default branch `D`, merged ancestors `M`), THE SYSTEM SHALL
  return only sessions where `branch IS NULL`, `branch = D`, `branch IN M`, or
  `branch = B`, strictly excluding unmerged sibling feature branches.
- **M01-R5:** WHEN `search` executes an FTS5 query, THE SYSTEM SHALL rank
  matches via BM25 over `turns_fts` (`porter unicode61`), sanitize malformed
  FTS5 syntax gracefully without errors, and honor result limits.
- **M01-R6:** WHEN `update_branch_lease` records dirty files for a worktree and
  `sibling_collisions` is queried for another worktree of the same project,
  THE SYSTEM SHALL return the exact non-empty file path intersection along with
  the sibling branch and worktree path.
- **M01-R7:** WHEN `link_session(session_id, project_id)` is called on an
  unlinked global session (`project_id IS NULL`), THE SYSTEM SHALL bind it to
  `project_id` atomically so it becomes visible in project queries.
- **M01-R8:** WHEN `tether-store` is inspected, THE SYSTEM SHALL be the only
  workspace crate importing `rusqlite` (`bundled`), with zero `tokio`, `axum`,
  or `notify` dependencies.
