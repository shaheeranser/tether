# Architecture

Tether (`tether` CLI + `tetherd` background daemon) is a lightweight, local-first
Rust context engine that acts as a single source of truth for project context
across disconnected web/desktop AI chats and local coding harnesses.

Tether solves two problems:

1. Carrying full research and engineering context from web/desktop chats
   (ChatGPT, Claude, Gemini) into local coding harnesses without lossy manual
   handoffs or context bloat.
2. Continuing work seamlessly across different coding harnesses (after rate
   limits, model switches, or parallel git worktrees) with deterministic turn-1
   state injection and zero token overhead spent on writing memory.

## 1. Non-negotiable invariants

1. **Strictly passive capture.** Agents never call MCP write tools to save
   checkpoints, summaries, or notes. All capture happens out-of-band by
   `tetherd` (tailing local harness logs/SQLite stores, watching git state, and
   accepting HTTP `POST /ingest` payloads from browser/desktop bridges).
2. **Read-only agent interface.** `tether mcp` exposes only read-only lookup
   tools (`tether_search` and `tether_get_turns`).
3. **Lightweight, deterministic daemon.** Zero local LLMs and zero neural
   embedding servers in `tetherd`. Retrieval uses SQLite FTS5 (BM25) plus
   structured branch-lineage filtering. `.tether/HEAD.md` compilation is 100%
   deterministic.
4. **Workflow-agnostic core.** Do not bake personal workflow abstractions
   (milestones, sprints, ticket boards) into `tether-core` or the SQLite schema.
5. **Native Rust runtime discipline.** No `.unwrap()` or `.expect()` in
   non-test runtime code. `stdout` carries only protocol or command results
   (MCP JSON-RPC on `tether mcp`, compiled markdown on `tether head`); all
   diagnostics go to `stderr` via `tracing`.

## 2. Workspace layout and one-way crate DAG

Tether is a 6-crate Cargo workspace with strict one-way dependency isolation.
No crate may depend on a sibling at the same layer or higher in the DAG.

```text
crates/
├── tether-core/       Pure domain IR, UDS NDJSON RPC protocol, MCP schemas
├── tether-parsers/    Stateless vendor log/export -> tether-core turn converters
├── tether-store/      SQLite DDL, WAL/FTS5, idempotent cursors, lineage & lease queries
├── tether-compiler/   Pure deterministic renderer: snapshot + git state -> HEAD.md
├── tether-daemon/     tetherd binary: tokio, notify, axum /ingest, UDS RPC, atomic writes
└── tether-cli/        tether binary: thin CLI (init, link, head, status) + stdio MCP shim
fixtures/
└── transcripts/       Sanitized regression fixtures for every supported parser
bridges/
└── browser-ext/       (Deferred) WebExtension posting browser chats to /ingest
```

### Dependency matrix (enforced by `scripts/check`)

| Crate | Allowed workspace dependencies | Forbidden dependencies |
| --- | --- | --- |
| `tether-core` | *(none)* | `tokio`, `rusqlite`, `axum`, `notify`, filesystem/network I/O |
| `tether-parsers` | `tether-core` | `tokio`, `rusqlite`, `axum`, `notify` |
| `tether-store` | `tether-core` | `tokio`, `axum`, `notify`, `tether-parsers`, `tether-compiler` |
| `tether-compiler` | `tether-core` | `tokio`, `rusqlite`, `axum`, `notify`, `tether-store` |
| `tether-daemon` | `tether-core`, `tether-parsers`, `tether-store`, `tether-compiler` | `tether-cli` |
| `tether-cli` | `tether-core` | `rusqlite`, `axum`, `notify`, `tether-store`, `tether-parsers`, `tether-compiler`, `tether-daemon` |

`tether-store` is the **only** crate permitted to import `rusqlite`.

### Capability-driven adapter registry

Both **session ingestion** (`tether-parsers` + daemon watcher config) and
**turn-1 context enforcement** (`tether-compiler` + `tether init`) are modeled
as capability-driven registries rather than hardcoded tool lists:

- **Ingestion adapter (`HarnessIngestAdapter`)**: declares `surface_id`,
  discovery root templates (using XDG / home-relative resolution), storage
  format (`jsonl`, `jsonl_zst`, `sqlite`, `http_ingest`), incremental cursor
  strategy (byte offset, rowid/seq, or mtime+hash), and a stateless parser
  producing `Vec<Turn>`.
- **Injection adapter (`HarnessInjectAdapter`)**: declares `surface_id`,
  capability tier (`Full`, `PushOnly`, `PullOnly`, `Unsupported`), preferred
  runtime hook target (invoking `tether head`), fallback always-on rule/steering
  projection path, and MCP registration target.

Adding a new harness requires registering an adapter implementation and adding
sanitized fixtures in `fixtures/transcripts/` without modifying core storage,
RPC, or compiler logic.

## 3. Domain IR (`tether-core`)

Core types are pure data structures (`Serialize`/`Deserialize`, `schemars::JsonSchema`
where exposed via MCP):

- `Project`: `project_id` (stable hash of canonical git common dir or global
  sentinel), `name`, `repo_root` (optional for pre-repo global brainstorms),
  `default_branch`.
- `Session`: `session_id`, `project_id` (nullable until linked), `surface`
  (e.g. `claude-code`, `codex`, `opencode`, `command-code`, `antigravity`,
  `chatgpt-web`), `external_id`, `branch` (nullable for web/pre-repo sessions),
  `worktree_path` (nullable), `title`, `created_at`, `updated_at`.
- `Turn`: `turn_id`, `session_id`, `seq` (monotonic per session), `role`
  (`user`, `assistant`, `tool`, `system`), `content`, `tool_name` (optional),
  `tool_status` (`ok`, `error`, `unknown`), `files_touched` (`Vec<String>`),
  `timestamp`.
- `BranchLease`: `project_id`, `worktree_path`, `branch`, `dirty_files`
  (`Vec<String>`), `updated_at`. Used to detect active sibling worktree file
  collisions without inter-agent locking.

## 4. SQLite schema and visibility model (`tether-store`)

Database connections configure:

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA busy_timeout = 5000;
PRAGMA foreign_keys = ON;
```

### Core tables

- `projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, git_common_dir TEXT UNIQUE, default_branch TEXT NOT NULL, created_at INTEGER NOT NULL)`
- `sessions (id TEXT PRIMARY KEY, project_id TEXT REFERENCES projects(id), surface TEXT NOT NULL, external_id TEXT NOT NULL, branch TEXT, worktree_path TEXT, title TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, UNIQUE(surface, external_id))`
- `turns (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, seq INTEGER NOT NULL, role TEXT NOT NULL, content TEXT NOT NULL, tool_name TEXT, tool_status TEXT, files_touched_json TEXT, ts INTEGER NOT NULL, UNIQUE(session_id, seq))`
- `ingest_cursors (source_key TEXT PRIMARY KEY, surface TEXT NOT NULL, byte_offset INTEGER NOT NULL DEFAULT 0, last_seq INTEGER NOT NULL DEFAULT 0, mtime_ns INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL)`
- `branch_leases (project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE, worktree_path TEXT NOT NULL, branch TEXT NOT NULL, dirty_files_json TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(project_id, worktree_path))`
- `turns_fts` (`VIRTUAL TABLE turns_fts USING fts5(content, tool_name, content='turns', content_rowid='id', tokenize='porter unicode61')`) kept in sync via `AFTER INSERT`, `AFTER DELETE`, and `AFTER UPDATE` triggers.

### Idempotent ingestion

All writes are idempotent on `(surface, external_id)` for sessions and
`(session_id, seq)` for turns. Re-reading a file from offset 0 or receiving a
duplicate HTTP `/ingest` payload must produce zero duplicate rows.

### Branch-lineage visibility filter

When querying or compiling for a worktree on branch `B` (with default branch
`D`, typically `main`, and merged ancestor branches `M` resolved from git):

A session is **visible** iff:

1. `session.project_id = P` (or `session.project_id IS NULL` only when
   explicitly queried in global scope), AND
2. `session.branch IS NULL` (web/desktop brainstorms linked to the project), OR
   `session.branch = D`, OR
   `session.branch IN M` (branches already merged into `B`), OR
   `session.branch = B`.

Unmerged sibling feature branches are excluded by default so parallel worktree
agents do not cross-contaminate each other's context, while active file edits
on sibling worktrees are surfaced exclusively as collision warnings via
`branch_leases`.

## 5. Multi-branch and parallel worktree model

- Parallel agents run in separate `git worktree` checkouts.
- Every worktree resolves its shared repository identity via
  `git rev-parse --git-common-dir`. All worktrees of the same repository share
  one SQLite store (location governed by `OD-03`).
- Pre-repo web/desktop brainstorms live in Tether's global store until linked
  to a repository via `tether init --link <session-id>` or `tether link`.
- Each worktree gets its own branch-scoped `.tether/HEAD.md` (and any projected
  harness rule files), excluded from `git status` via the repository's
  `.git/info/exclude` (never dirtying tracked `.gitignore` unless the user opts
  in).

## 6. Deterministic compiler (`tether-compiler`)

`tether-compiler` is a pure function:
`compile_head(snapshot: &HeadSnapshot, git: &GitState, budget: TokenBudget) -> String`.

Target budget: **700–1,000 tokens** (deterministic character/word cap, e.g.
default 3,600 chars hard ceiling with per-section budgets).

Sections (in priority order; lower-priority sections truncate first):

1. **Workspace & git state**: repo name, current branch, HEAD commit short SHA,
   uncommitted modified/untracked files (capped list).
2. **Sibling worktree collision warnings**: intersection of current worktree
   dirty files (or recent turns) with active `branch_leases` from other
   worktrees in the same repo.
3. **Recent execution tail**: latest turns on the current branch, preserving
   failing tool traces (`tool_status = error`) verbatim up to section budget.
4. **Session catalog**: 1-line-per-session summary (`session_id`, `surface`,
   `branch`, `updated_at`, `title` or first user prompt snippet) so the agent
   knows what to look up via `tether_search` / `tether_get_turns`.

Every generated `.tether/HEAD.md` and projected rule file is written atomically
(write temp file in same directory + `fsync` + `rename`) by `tetherd` after a
debounce window (default 300 ms).

## 7. IPC, HTTP ingest, and MCP boundary

### Unix domain socket RPC (`~/.tether/tetherd.sock` or `$XDG_RUNTIME_DIR/tether/tetherd.sock`)

Line-delimited JSON (NDJSON) request/response protocol defined in `tether-core`:

- Request: `{"id": 1, "method": "search" | "get_turns" | "head" | "status" | "link", "params": {...}}`
- Response: `{"id": 1, "ok": true, "result": {...}}` or `{"id": 1, "ok": false, "error": {"code": "...", "message": "..."}}`

Socket permissions are strictly `0600` (owner-only).

### Local HTTP ingest (`axum`, bound to `127.0.0.1` only)

- `POST /ingest`: accepts normalized or surface-tagged conversation payloads
  from browser/desktop bridges, authenticated with a local per-user bearer
  token (see `OD-06`), validated at the boundary, and written idempotently via
  `tether-store`.
- `GET /health`: returns daemon version and readiness state without leaking
  project or session contents.

### Read-only MCP server (`tether mcp`)

Thin stdio shim using `rmcp` + `schemars` in `tether-cli` that forwards tool
calls over the UDS to `tetherd`:

- `tether_search(query, project_path?, branch?, surface?, limit?)` -> BM25
  ranked snippets with `session_id`, `seq`, `surface`, `branch`, `timestamp`.
- `tether_get_turns(session_id, start_seq?, end_seq?, limit?)` -> ordered turns
  for a specific session, bounded by max payload size.

No MCP write, delete, or checkpoint tools exist.

## 8. Resource budgets

| Metric | Target |
| --- | --- |
| `tetherd` idle RSS | < 25 MiB |
| `tetherd` idle CPU | < 0.1% of one logical CPU |
| `tether head` latency (warm UDS) | p95 < 15 ms |
| `tether_search` latency (100k turns, FTS5) | p95 < 25 ms |
| `.tether/HEAD.md` compiled size | 700–1,000 tokens (hard cap 3,600 chars) |
| Binary startup overhead on hook call | < 10 ms |

## 9. Approved dependency baseline

Every workspace dependency must be justified and recorded before import:

- `serde`, `serde_json` (MIT/Apache-2.0): IR, NDJSON RPC, parser deserialization
- `schemars` (MIT): JSON Schema generation for MCP tool parameters
- `rmcp` (MIT): Rust MCP stdio server transport
- `rusqlite` with `bundled` feature (MIT): embedded SQLite + WAL + FTS5 (`tether-store` only)
- `tokio` (MIT): async runtime (`tether-daemon` and thin async shim in `tether-cli` if required by `rmcp`)
- `axum` (MIT): localhost HTTP `/ingest` server (`tether-daemon` only)
- `notify` (CC0-1.0 / Artistic-2.0): filesystem/git watchers (`tether-daemon` only)
- `clap` (MIT/Apache-2.0): CLI argument parsing (`tether-cli` and `tether-daemon`)
- `tracing`, `tracing-subscriber` (MIT): structured stderr diagnostics
- `thiserror` (MIT/Apache-2.0): typed library errors
- `zstd` (MIT): streaming decompression for Codex `.jsonl.zst` archived rollouts (`tether-parsers` only; see `OD-04`)
