# M04 Requirements — `tether-daemon` (`tetherd`)

## Acceptance criteria

- **M04-R1:** WHEN `tetherd` starts, THE SYSTEM SHALL bind the Unix domain
  socket at the configured path (`~/.tether/tetherd.sock` or
  `$XDG_RUNTIME_DIR/tether/tetherd.sock`) with mode `0600`, removing any stale
  socket only after verifying no live daemon holds it.
- **M04-R2:** WHEN `tetherd` receives an NDJSON RPC request (`search`,
  `get_turns`, `head`, `status`, `link`) over UDS, THE SYSTEM SHALL execute it
  against `tether-store` / `tether-compiler` and return a single-line JSON
  response within the latency budget (`p95 < 25 ms`).
- **M04-R3:** WHEN watched harness log files or git worktree state (`HEAD`,
  index, working tree) change, THE SYSTEM SHALL debounce events (default
  300 ms), ingest incrementally via `tether-parsers` + `tether-store`, update
  `branch_leases`, and atomically rewrite `.tether/HEAD.md` (and any enabled
  rule projections) via temp-file + `fsync` + `rename`.
- **M04-R4:** WHEN `tetherd` manages `.tether/HEAD.md` or rule projections in
  a git repository, THE SYSTEM SHALL ensure those paths are listed in
  `<git-common-dir>/info/exclude` without modifying tracked `.gitignore`.
- **M04-R5:** WHEN `POST /ingest` receives a conversation payload on
  `127.0.0.1`, THE SYSTEM SHALL enforce bearer-token authentication (per
  `OD-06`), validate payload size and schema at the boundary, and ingest
  idempotently into `tether-store`.
- **M04-R6:** WHEN `GET /health` is called, THE SYSTEM SHALL return daemon
  version and readiness status without leaking project names, paths, or turn
  contents.
- **M04-R7:** WHEN `tetherd` receives `SIGINT` or `SIGTERM`, THE SYSTEM SHALL
  cancel all background watchers/tasks cleanly, flush pending writes, remove
  its UDS socket, and exit `0`.
- **M04-R8:** WHEN `tetherd` runs, THE SYSTEM SHALL write all diagnostics to
  `stderr` via `tracing` and never log raw transcript text or bearer tokens.
