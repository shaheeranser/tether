# M01 Design — `tether-store` (SQLite, FTS5, Lineage & Leases)

## 1. Purpose

Provide a deterministic, embedded SQLite storage engine (`rusqlite` with
`bundled` feature) that owns all persistence, full-text search, branch-lineage
visibility, ingest cursors, and sibling worktree collision tracking.

## 2. Module layout (`crates/tether-store/src/`)

- `lib.rs` — public `Store` handle and re-exports.
- `schema.rs` — embedded SQL DDL (`projects`, `sessions`, `turns`,
  `ingest_cursors`, `branch_leases`, `turns_fts` + sync triggers) and
  idempotent migration runner.
- `ingest.rs` — transactional batch upsert (`upsert_project`, `upsert_session`,
  `ingest_turns_with_cursor`, `link_session`).
- `query.rs` — `search_turns` (FTS5 BM25 + branch-lineage predicate),
  `get_turns` (bounded by `start_seq`, `end_seq`, `limit`), and
  `load_head_snapshot` (returning `tether_core::HeadSnapshot`).
- `leases.rs` — `upsert_branch_lease`, `prune_stale_leases`, and
  `find_sibling_collisions`.
- `error.rs` — `StoreError` (`thiserror`).

## 3. FTS5 query hygiene

User or agent search strings frequently contain punctuation (`::`, `-`, `/`,
quotes) that raw SQLite FTS5 treats as syntax operators. `query.rs` must
tokenize and quote raw terms safely (or support explicit safe FTS query
construction) so arbitrary search strings never return a SQLite syntax error.

## 4. Failure modes

- **Concurrent reader/writer contention:** mitigated by WAL mode and
  `busy_timeout = 5000`; lock timeouts return typed `StoreError::Busy` rather
  than panicking.
- **Interrupted ingest:** cursor advancement and turn insertion happen in a
  single SQLite transaction.

## 5. Open decisions

- **`OD-03`** (`specs/open-decisions.md`): Global single SQLite DB vs. hybrid
  global + per-repo DB topology. `Store::open(path)` itself is path-agnostic,
  but `link_session` semantics and default path resolution depend on `OD-03`.
