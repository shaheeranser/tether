# M04 Tasks — `tether-daemon` (`tetherd`)

- [ ] **M04-T01** (`M04-R4`): Implement `git.rs` (common-dir resolution, branch
  + merged-branch discovery, dirty files, idempotent `info/exclude` updater)
  and `atomic.rs` with tempdir git tests.
- [ ] **M04-T02** (`M04-R1`, `M04-R2`): Implement `uds.rs` (`0600` socket,
  stale-socket check, NDJSON RPC dispatch for `search`, `get_turns`, `head`,
  `status`, `link`) with integration tests.
- [ ] **M04-T03** (`M04-R5`, `M04-R6`): Implement `http.rs` (`axum` on
  `127.0.0.1`, `POST /ingest` auth + size cap, `GET /health`) with offline
  router tests.
- [ ] **M04-T04** (`M04-R3`): Implement `watcher.rs` and `pipeline.rs`
  (debounced `notify` ingestion, lease updates, atomic `.tether/HEAD.md` +
  projection writes).
- [ ] **M04-T05** (`M04-R7`, `M04-R8`): Wire `main.rs` with `tracing` stderr
  logging, graceful `SIGINT`/`SIGTERM` shutdown, and optional `systemd --user`
  unit template (per `OD-07`).
- [ ] **M04-T06** (`M04-R2`, `M04-R8`): Run `./scripts/check` and end-to-end
  local smoke test against a temporary git worktree + fixture transcripts.
