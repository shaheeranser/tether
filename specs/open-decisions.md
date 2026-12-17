# Open Decisions

Owner-reserved architectural and policy decisions surfaced during Phase 0/1
audit and local harness discovery. Per `specs/agent-practices.md` §2, agents
must never resolve an `OD-xx` item silently. When resolved, record the decision,
date, and rationale inline here.

---

### OD-01 — Desktop app Electron cache access (Claude Desktop, ChatGPT Desktop)
- **Context:** Local inspection of `~/.config/Claude/` shows Chromium/Electron
  `IndexedDB`, `Cache`, and `blob_storage` directories, plus
  `claude_desktop_config.json` (which natively supports `tether mcp`). Reading
  Chromium LevelDB/IndexedDB caches directly is brittle across Electron updates
  and may hit encrypted or locked files while the app is open.
- **Options:**
  1. *(Recommended)* Treat Desktop chat apps strictly as `POST /ingest` bridge
     (or manual export import) targets for capture, while registering
     `tether mcp` in `claude_desktop_config.json` for read-only recall. Never
     scrape Electron caches.
  2. Build an experimental read-only LevelDB/IndexedDB reader behind an opt-in
     flag.
- **Status:** Resolved (2026-12-17) — **Option 1** adopted by owner. Treat
  Desktop chat apps strictly as `POST /ingest` bridge (or manual export) targets
  for capture and register `tether mcp` in `claude_desktop_config.json`; never
  scrape Chromium/Electron caches.

### OD-02 — Dual-mode fallback for harnesses with unreliable `sessionStart` hooks (Copilot, Cursor) and Copilot CLI transcript gap
- **Context:** Both GitHub Copilot (`.github/hooks/*.json`, `~/.copilot/hooks/`)
  and Cursor (`.cursor/hooks.json`) document `sessionStart` hooks, but
  real-world reliability varies across editor/CLI versions. Additionally, local
  inspection of `~/.copilot/session-state/<uuid>/` on this machine found
  `workspace.yaml` and `checkpoints/index.md` with zero `events.jsonl` files.
- **Options:**
  1. *(Recommended)* For harnesses where hooks are newer or less predictable
     (Copilot, Cursor, Kiro), have `tether init` register **both** the runtime
     hook and the git-excluded always-on rule projection, with a single-line
     dedup guard or configurable preference (`hook-only`, `rule-only`, `both`).
     For Copilot CLI capture, ingest `checkpoints/index.md` + `workspace.yaml`
     when `events.jsonl` is absent.
  2. Use hooks exclusively where documented and only project rules for
     hook-less harnesses (Antigravity, OpenCode, Aider).
- **Status:** Resolved (2026-12-17) — **Option 1** adopted by owner. Register
  both runtime hook and git-excluded always-on rule projection (configurable
  `hook-only`, `rule-only`, `both`) for harnesses with newer/unreliable hooks,
  and ingest Copilot CLI `checkpoints/index.md` + `workspace.yaml` when
  `events.jsonl` is absent.

### OD-03 — Global vs. repository-local SQLite database topology
- **Context:** Worktrees of a repo share a `.git` common directory, while
  pre-repo web brainstorms have no repository yet and are later linked via
  `tether init --link`.
- **Options:**
  1. *(Recommended)* **Single global SQLite database** at
     `~/.local/share/tether/tether.db` (respecting `$XDG_DATA_HOME`), keyed by
     `projects.git_common_dir`. Linking a pre-repo web session to a repo is a
     single atomic `UPDATE sessions SET project_id = ? WHERE id = ?` with zero
     cross-DB migration, and `tetherd` manages one WAL file and one FTS5 index.
  2. **Hybrid:** Global DB for unlinked web sessions + per-repo SQLite DB
     inside `<git-common-dir>/tether/tether.db`, copying rows on `tether link`.
- **Status:** Resolved (2026-12-17) — **Option 1** adopted by owner. Use a
  single global SQLite database at `~/.local/share/tether/tether.db` (respecting
  `$XDG_DATA_HOME`), keyed by `projects.git_common_dir`, so `tether link` is a
  single atomic `UPDATE` with one WAL and one FTS5 index.

### OD-04 — Codex `.jsonl.zst` archived rollout support in `tether-parsers`
- **Context:** Local inspection of `~/.codex/sessions/YYYY/MM/DD/` verified
  that Codex stores active rollouts as `.jsonl` and compresses older rollouts
  as `.jsonl.zst`. It also maintains `~/.codex/state_5.sqlite` (`threads`) and
  `~/.codex/thread_history_1.sqlite` (`thread_turns`, `thread_items`).
- **Options:**
  1. *(Recommended)* Support streaming `.jsonl` and `.jsonl.zst` in
     `tether-parsers` (adding the `zstd` crate) while using `state_5.sqlite`
     read-only for `git_branch` / `cwd` enrichment when missing from early
     rollout lines.
  2. Parse only active uncompressed `.jsonl` rollouts and skip `.jsonl.zst`
     archives.
- **Status:** Resolved (2026-12-17) — **Option 1** adopted by owner. Support
  streaming `.jsonl` and `.jsonl.zst` in `tether-parsers` (with `zstd`) and use
  `state_5.sqlite` read-only for `git_branch` / `cwd` enrichment when missing.

### OD-05 — OpenCode SQLite v1 vs. v2 table preference
- **Context:** Local inspection of `~/.local/share/opencode/opencode.db`
  verified both v1 (`session`, `message`, `part`: 49 sessions, 7,039 messages)
  and v2 (`session_v2`, `session_message`, `session_part`: 58 sessions, 7,967
  messages) tables coexisting in the same database.
- **Options:**
  1. *(Recommended)* Read `session_v2` / `session_message` / `session_part` as
     primary, and fall back to `session` / `message` / `part` for any
     `session_id` not present in `session_v2` (deduplicated by `external_id`).
  2. Support `session_v2` only and ignore legacy v1 tables.
- **Status:** Resolved (2026-12-17) — **Option 1** adopted by owner. Read
  `session_v2` / `session_message` / `session_part` as primary and fall back to
  v1 (`session` / `message` / `part`) for any `session_id` absent from
  `session_v2`.

### OD-06 — Local HTTP `/ingest` authentication and port binding
- **Context:** `tetherd` exposes `POST /ingest` on `127.0.0.1` for the future
  browser WebExtension and desktop bridges. Any local process or malicious web
  page (via DNS rebinding / CORS) could probe a well-known localhost port.
- **Options:**
  1. *(Recommended)* Bind strictly to `127.0.0.1` (configurable port, default
     `7337`), generate a 256-bit random bearer token stored in
     `~/.config/tether/ingest.token` (`0600`), reject requests without
     `Authorization: Bearer <token>`, and reject non-extension `Origin` headers.
  2. Bind to `127.0.0.1` without a token for simpler local testing.
- **Status:** Resolved (2026-12-17) — **Option 1** adopted by owner. Bind
  strictly to `127.0.0.1` (default port `7337`), enforce a 256-bit bearer token
  in `~/.config/tether/ingest.token` (`0600`), and reject non-extension `Origin`
  headers.

### OD-07 — `tetherd` process supervision and auto-start behavior
- **Context:** Users run `tether head` and `tether mcp` from hooks and IDEs; if
  `tetherd` is not running, hook calls must degrade gracefully and fast.
- **Options:**
  1. *(Recommended)* Ship an optional `systemd --user` unit (`tetherd.service`)
     installed via `tether daemon install`, AND allow `tether head` to fall
     back to reading `.tether/HEAD.md` directly from disk if `tetherd.sock` is
     unavailable (returning in < 5 ms rather than blocking session startup).
  2. Auto-spawn `tetherd` on demand from `tether head` / `tether mcp` if the
     socket is unreachable.
- **Status:** Resolved (2026-12-17) — **Option 1** adopted by owner. Ship an
  optional `systemd --user` unit (`tetherd.service`) via `tether daemon install`
  and allow `tether head` to fall back to reading `.tether/HEAD.md` from disk if
  `tetherd.sock` is unavailable.
