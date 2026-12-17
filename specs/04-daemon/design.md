# M04 Design — `tether-daemon` (`tetherd`)

## 1. Purpose

Single lightweight background binary (`tetherd`) owning the `tokio` runtime,
`notify` filesystem/git watchers, debounced atomic `.tether/HEAD.md`
compilation, UDS NDJSON RPC server, and localhost `axum` `/ingest` server.

## 2. Module layout (`crates/tether-daemon/src/`)

- `main.rs` — CLI flags, `tracing` stderr setup, signal handling, task
  supervision and clean shutdown.
- `config.rs` — XDG path resolution, port/socket defaults, registered projects
  and enabled projection targets.
- `git.rs` — `git rev-parse --git-common-dir`, current branch, merged ancestor
  branches, `git status --porcelain`, and idempotent `<common-dir>/info/exclude`
  writer.
- `watcher.rs` — `notify` watchers for harness log roots and registered git
  worktrees, coalescing events through a bounded debounce channel.
- `pipeline.rs` — orchestrates incremental parse -> `tether-store` ingest ->
  `branch_leases` update -> `tether-compiler` -> atomic file write.
- `uds.rs` — `0600` Unix domain socket listener + NDJSON dispatcher.
- `http.rs` — `axum` router bound strictly to `127.0.0.1` (`POST /ingest` with
  bearer-token middleware + body limit, `GET /health`).
- `atomic.rs` — same-directory temp file + `fsync` + `rename` writer.

## 3. Concurrency and bounds

- All internal `tokio::sync::mpsc` channels are bounded (preventing unbounded
  memory growth during bursty tool output).
- `POST /ingest` enforces a strict request body cap (e.g., 4 MiB).
- Every spawned task receives a `CancellationToken` / shutdown receiver.

## 4. Failure modes

- **Harness log rotation/truncation:** if `file_len < cursor.byte_offset`,
  reset cursor to `0` and rely on `(surface, external_id)` + `(session_id, seq)`
  idempotency.
- **Corrupt or missing git worktree:** log warning via `tracing::warn!` and
  skip that worktree without crashing the daemon.

## 5. Open decisions

- **`OD-01`**: Desktop Electron cache exclusion (confirming `POST /ingest` only).
- **`OD-06`**: Local HTTP `/ingest` bearer-token auth and `Origin` policy.
- **`OD-07`**: `systemd --user` unit installation vs. on-demand auto-spawn.
