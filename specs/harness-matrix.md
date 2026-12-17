# Harness Capability & Integration Matrix

This specification maps **session ingestion** (passive out-of-band capture)
and **turn-1 context enforcement** (deterministic startup injection + MCP
registration) across the AI coding and chat ecosystem.

Per the evidence rule (`specs/agent-practices.md`), every entry explicitly
separates:

- **Verified (local)**: observed directly on the development machine on
  2026-12-17 (paths, file formats, and SQLite/JSONL schemas inspected on disk).
- **Documented (upstream)**: derived from official vendor documentation; must
  be locally verified before promoting a parser fixture to golden status.

## 1. Capability tiers

| Tier | Meaning |
| --- | --- |
| **Full** | Passive local capture + deterministic turn-1 injection (hook and/or always-on rule projection) + read-only MCP (`tether_search`, `tether_get_turns`). |
| **PushOnly** | Deterministic turn-1 injection (always-on rule/file injection) and/or passive local capture, but no native MCP client support. |
| **PullOnly** | MCP supported, or passive capture via HTTP `/ingest` bridge, without deterministic turn-1 hook/rule injection. |
| **BridgeOnly** | No local transcript files; passive capture requires browser WebExtension or desktop bridge posting to `POST /ingest`. |
| **Unsupported** | Closed cloud runtime with no local filesystem, hook, or MCP surface. |

## 2. Turn-1 context enforcement strategy

Tether never relies on a prompt asking a model to "please read
`.tether/HEAD.md`." Enforcement follows a two-tier hierarchy:

1. **Runtime lifecycle hooks (preferred when reliable):** Register `tether head`
   on session startup/resume/prompt hooks so the harness runtime injects
   `.tether/HEAD.md` verbatim into the model's turn-1 context.
2. **Atomic always-on rule/steering projection (required where hooks are absent
   or unreliable):** `tetherd` atomically projects `.tether/HEAD.md` (with
   harness-specific frontmatter when required) into the harness's always-on
   instruction slot, and registers that path in `.git/info/exclude`.

---

## 3. CLI / Terminal Harnesses

### 3.1 Claude Code — **Verified (local)** — Tier: `Full`
- **Local binary:** `~/.local/bin/claude` (observed).
- **Session storage (verified):**
  - `~/.claude/projects/<encoded-cwd>/<session-uuid>.jsonl`
  - Record `type` values observed: `user`, `assistant`, `attachment`,
    `file-history-snapshot`, `ai-title`, `tools-used`, `last-prompt`,
    `permission-mode`, `mode`, `api-request`, `api-request-blob`,
    `api-request-shape`.
  - Relevant turn fields: `sessionId`, `uuid`, `parentUuid`, `cwd`, `gitBranch`,
    `timestamp`, `isSidechain`, `message` (Anthropic message object with `role`
    and `content` blocks), `toolUseResult`.
- **Turn-1 injection:**
  - Hook (preferred, documented): `~/.claude/settings.json` or
    `.claude/settings.json` `hooks.SessionStart` running `tether head`.
  - Fallback rule projection: `.claude/rules/tether-head.md` (git-excluded).
- **MCP config:** `~/.claude.json` (user scope, observed) or `.mcp.json`
  (project scope, documented).

### 3.2 Codex CLI / Codex App Server — **Verified (local)** — Tier: `Full`
- **Session storage (verified):**
  - Active rollouts: `~/.codex/sessions/YYYY/MM/DD/rollout-<ts>-<uuid>.jsonl`
  - Archived rollouts: `~/.codex/sessions/YYYY/MM/DD/rollout-<ts>-<uuid>.jsonl.zst`
    (zstd-compressed JSONL — requires streaming `zstd` decode; see `OD-04`).
  - Metadata index: `~/.codex/state_5.sqlite` (`threads` table: `id`,
    `rollout_path`, `cwd`, `git_branch`, `git_sha`, `title`, `updated_at_ms`).
  - Projected history: `~/.codex/thread_history_1.sqlite` (`thread_turns`,
    `thread_items`).
  - Rollout JSONL record `type` values observed: `session_meta`, `turn_context`,
    `response_item` (`payload.type`: `message`, `reasoning`, `additional_tools`),
    `event_msg` (`task_started`, `item_completed`, `task_complete`,
    `token_count`), `world_state`, `token_usage_record`.
- **Turn-1 injection:**
  - Hook (preferred, documented): `~/.codex/config.toml` / `.codex/hooks.json`
    `SessionStart` hook running `tether head`.
  - Fallback: `AGENTS.md` / `.codex/` rule projection if hook disabled.
- **MCP config:** `~/.codex/config.toml` (`[mcp_servers.tether]`, observed file
  path; documented TOML schema).

### 3.3 OpenCode — **Verified (local)** — Tier: `Full`
- **Local binary:** `/usr/local/bin/opencode` (observed).
- **Session storage (verified):**
  - SQLite database: `~/.local/share/opencode/opencode.db` (also shared with
    OpenCode Desktop `~/.config/ai.opencode.desktop/`).
  - Contains both v1 tables (`session`, `message`, `part`) and v2 tables
    (`session_v2`, `session_message`, `session_part`) with `id`, `directory`,
    `title`, `time_created`, `time_updated`, `seq`/`ordinal`, `type`, `call_id`,
    and JSON `data` payloads.
  - Parser must handle both v1 and v2 tables cleanly (preferring `session_v2` /
    `session_message` / `session_part` when populated for a session, falling
    back to `session` / `message` / `part`).
- **Turn-1 injection:**
  - Auto-loaded instruction projection (preferred, documented):
    `~/.config/opencode/opencode.jsonc` (observed) or project `opencode.json`
    `"instructions": [".tether/HEAD.md"]`.
- **MCP config:** `~/.config/opencode/opencode.jsonc` or project `opencode.json`
  (`"mcp": {"tether": {"type": "local", "command": ["tether", "mcp"]}}`).

### 3.4 Command Code — **Verified (local)** — Tier: `Full`
- **Local binary:** `/usr/local/bin/command-code` (observed).
- **Session storage (verified):**
  - `~/.commandcode/projects/<slug>/<session-uuid>.jsonl`
  - Sibling files: `<session-uuid>.meta.json` (`entrypoint`),
    `<session-uuid>.checkpoints.jsonl`, `config.json`.
  - JSONL record `type` values observed:
    - `session`: `id`, `cwd`, `timestamp`, `version`
    - `message`: `id`, `parentId`, `timestamp`, `model`, `message`, `usage`
- **Turn-1 injection:**
  - Hook (preferred, documented): `SessionStart` hook invoking `tether head`.
  - Fallback: `.commandcode/` instruction/taste projection if hook unavailable.
- **MCP config:** `~/.commandcode/` or project `.commandcode/` MCP config
  (exact filename to be verified on first `tether init` smoke test).

### 3.5 GitHub Copilot CLI — **Partially Verified (local)** — Tier: `Full` (with fallback)
- **Local binary:** `/usr/local/bin/copilot` (observed).
- **Session storage (verified on local install):**
  - `~/.copilot/session-state/<session-uuid>/workspace.yaml` (`id`, `cwd`,
    `client_name`, `created_at`, `updated_at`) and `checkpoints/index.md`.
  - `~/.copilot/logs/process-*.log` (runtime process logs).
  - Note: No `events.jsonl` was present in local `~/.copilot/session-state/*/`
    directories on this machine; transcript capture for Copilot CLI requires
    verifying whether newer/active sessions emit `events.jsonl` or if checkpoint
    markdown files are the only persisted artifacts (see `OD-02`).
- **Turn-1 injection (documented):**
  - Hook: `.github/hooks/*.json` (repo scope) or `~/.copilot/hooks/` (user
    scope) using `sessionStart` event (`stdout` `additionalContext`).
  - Fallback rule projection (recommended alongside hook due to hook
    reliability variance; see `OD-02`): `.github/copilot-instructions.md` or
    `.github/instructions/tether-head.instructions.md` (git-excluded).
- **MCP config (documented):** `~/.copilot/mcp-config.json`.

### 3.6 Kiro CLI — **Documented (upstream)** — Tier: `Full`
- **Session storage (documented / unverified locally):** SQLite / local state
  under `~/.kiro/` (exact schema unverified; Kiro is not installed on this
  machine — parser deferred until local capture is obtained).
- **Turn-1 injection (documented):**
  - Hook: `.kiro/hooks/tether-head.json` or `~/.kiro/hooks/` using
    `PromptSubmit` / `UserPromptSubmit` trigger.
  - Rule projection (reliable always-on): `.kiro/steering/tether-head.md` with
    YAML frontmatter `inclusion: always` (git-excluded).
- **MCP config (documented):** `.kiro/settings/mcp.json` or
  `~/.kiro/settings/mcp.json`.

### 3.7 Gemini CLI — **Documented (upstream)** — Tier: `Full`
- **Session storage (documented / unverified locally):** `~/.gemini/tmp/` or
  checkpoint files created via `/chat save` (Gemini CLI binary not installed
  on this machine; `~/.gemini/` here belongs to Antigravity).
- **Turn-1 injection (documented):**
  - Hook: `.gemini/settings.json` or `~/.gemini/settings.json` under `"hooks"`
    with `SessionStart` event (strict JSON on `stdout`).
  - Fallback rule projection: `GEMINI.md` / `AGENTS.md` context inclusion.
- **MCP config (documented):** `~/.gemini/settings.json` or
  `.gemini/settings.json` (`"mcpServers"`).

### 3.8 Cline CLI — **Documented (upstream)** — Tier: `Full`
- **Session storage (documented / unverified locally):**
  `~/.cline/data/db/sessions.db` and `~/.cline/data/sessions/`.
- **Turn-1 injection (documented):**
  - Hook: executable script in `.cline/hooks/` or `~/.cline/hooks/` for
    `TaskStart` / `UserPromptSubmit` (`stdin`/`stdout` JSON).
  - Fallback rule projection: `.cline/rules/tether-head.md` or `.clinerules`
    (git-excluded).
- **MCP config (documented):** `~/.cline/data/settings/cline_mcp_settings.json`
  or `.cline/mcp.json`.

### 3.9 Aider — **Documented (upstream)** — Tier: `PushOnly`
- **Session storage (documented):** `.aider.chat.history.md` in repo root
  (markdown transcript; parseable passively when present).
- **Turn-1 injection (documented):** `.aider.conf.yml` `read: [".tether/HEAD.md"]`
  deterministically loads `.tether/HEAD.md` as read-only context on every run.
- **MCP config:** **Gap — No native MCP client support.** Aider receives turn-1
  compiled context (`PushOnly`) and passive history capture, but cannot call
  `tether_search` or `tether_get_turns`.

---

## 4. IDE / Agentic Editors

### 4.1 Antigravity — **Verified (local)** — Tier: `Full`
- **Session storage (verified):**
  - `~/.gemini/antigravity/brain/<conversation-id>/.system_generated/logs/transcript.jsonl`
    (compact) and `transcript_full.jsonl` (untruncated).
  - Conversation index: `~/.gemini/antigravity/conversation_summaries.db`.
  - Transcript JSONL `type` values observed: `USER_INPUT`, `PLANNER_RESPONSE`,
    `GENERIC` with `step_index`, `created_at`, `source`, `status`, `content`,
    `thinking`, `tool_calls`, `truncated_fields`.
- **Turn-1 injection (verified mechanism):**
  - Auto-loaded rule projection (preferred): `.agents/rules/tether-head.md`
    with YAML frontmatter `trigger: always_on` (git-excluded).
- **MCP config (verified path):** `~/.gemini/config/mcp_config.json`.

### 4.2 Cursor — **Documented (upstream)** — Tier: `Full` (with fallback)
- **Session storage (documented / unverified locally):** VS Code-derived
  `state.vscdb` SQLite store (`~/.config/Cursor/User/workspaceStorage/*/state.vscdb`
  and `globalStorage/state.vscdb`). Not installed on this machine.
- **Turn-1 injection (documented):**
  - Hook: `.cursor/hooks.json` or `~/.cursor/hooks.json` (`version: 1`,
    `hooks.sessionStart`).
  - Always-on rule projection (recommended alongside hook; see `OD-02`):
    `.cursor/rules/tether-head.mdc` with YAML frontmatter `alwaysApply: true`
    (git-excluded).
- **MCP config (documented):** `.cursor/mcp.json` or `~/.cursor/mcp.json`.

### 4.3 Kiro IDE — **Documented (upstream)** — Tier: `Full`
- Shares `.kiro/hooks/` (`PromptSubmit`), `.kiro/steering/tether-head.md`
  (`inclusion: always`), and `.kiro/settings/mcp.json` with Kiro CLI (§3.6).
- Local session transcript storage path unverified (not installed locally).

### 4.4 GitHub Copilot (VS Code & Cloud Agent) — **Documented (upstream)** — Tier: `Full` (VS Code) / `Unsupported` (Cloud Agent)
- **VS Code Copilot Chat:**
  - Local storage: `~/.config/Code/User/workspaceStorage/<hash>/chatSessions/`
    (VS Code is installed locally; exact chatSessions JSON schema to be verified
    when VS Code Copilot parser is scheduled).
  - Turn-1 injection: `.github/hooks/*.json` (`sessionStart`) + fallback
    `.github/instructions/tether-head.instructions.md` (`applyTo: "**"`) or
    `.github/copilot-instructions.md` (git-excluded).
  - MCP config: `.vscode/mcp.json` or VS Code user `settings.json`.
- **GitHub Copilot Cloud Agent:**
  - **Gap — `Unsupported`.** Executes in an ephemeral remote sandbox with no
    access to local `tetherd.sock` or local SQLite DB.

### 4.5 Windsurf — **Documented (upstream)** — Tier: `Full`
- **Session storage (documented / unverified locally):**
  `~/.windsurf/transcripts/` (not installed locally).
- **Turn-1 injection (documented):**
  - Hook: `~/.codeium/windsurf/hooks.json` (`pre_user_prompt`).
  - Always-on rule projection: `.windsurfrules` or `.windsurf/rules/tether-head.md`
    (git-excluded).
- **MCP config (documented):** `~/.codeium/windsurf/mcp_config.json`.

### 4.6 Cline (VS Code / JetBrains) — **Documented (upstream)** — Tier: `Full`
- Shares `~/.cline/data/` session storage, `.cline/hooks/`,
  `.cline/rules/tether-head.md` (`.clinerules`), and
  `cline_mcp_settings.json` with Cline CLI (§3.8).

---

## 5. Web & Desktop Chat Surfaces

### 5.1 ChatGPT (Web & Desktop) — Tier: `BridgeOnly`
- **Web (`chatgpt.com`):** No local transcript files. Captured passively via
  `bridges/browser-ext/` (deferred phase) posting conversation payloads to
  `POST http://127.0.0.1:<port>/ingest`, or one-shot import of exported
  `conversations.json`.
- **Desktop:** macOS/Windows/Electron caches are undocumented and potentially
  encrypted/volatile (see `OD-01`). Treated as `BridgeOnly` until/unless a
  stable read-only local format is verified.

### 5.2 Claude (Web & Desktop) — **Partially Verified (local)** — Tier: `PullOnly` / `BridgeOnly`
- **Web (`claude.ai`):** Captured via `bridges/browser-ext/` -> `POST /ingest`
  or export import.
- **Claude Desktop (verified local config dir):**
  - `~/.config/Claude/claude_desktop_config.json` (observed) supports MCP
    (`tether mcp`), giving Claude Desktop read-only `PullOnly` access to local
    project context!
  - Local Electron cache (`~/.config/Claude/Cache`, `IndexedDB`,
    `blob_storage`) is opaque/volatile; Claude Desktop also maintains
    `~/.config/Claude/claude-code-sessions/` for embedded Claude Code runs.
    Direct Electron cache scraping is gated on `OD-01`.

### 5.3 Gemini (Web) — Tier: `BridgeOnly`
- **Web (`gemini.google.com`):** No local transcript files. Captured passively
  via `bridges/browser-ext/` -> `POST /ingest`.

---

## 6. Summary capability table

| Surface | Category | Evidence | Capture Source | Turn-1 Injection | MCP | Tier |
| --- | --- | --- | --- | --- | --- | --- |
| Claude Code | CLI | Verified local | `~/.claude/projects/*/*.jsonl` | `SessionStart` hook + `.claude/rules/` | Yes | `Full` |
| Codex CLI/App | CLI | Verified local | `~/.codex/sessions/**/*.jsonl[.zst]` + `state_5.sqlite` | `SessionStart` hook | Yes | `Full` |
| OpenCode | CLI/Desktop | Verified local | `~/.local/share/opencode/opencode.db` (v1+v2) | `opencode.jsonc` `instructions` | Yes | `Full` |
| Command Code | CLI | Verified local | `~/.commandcode/projects/*/*.jsonl` | `SessionStart` hook | Yes | `Full` |
| Antigravity | IDE | Verified local | `~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl` | `.agents/rules/tether-head.md` (`always_on`) | Yes | `Full` |
| GitHub Copilot CLI | CLI | Partial local | `~/.copilot/session-state/` (see `OD-02`) | `sessionStart` hook + `.github/instructions/` | Yes | `Full` |
| Kiro CLI / IDE | CLI/IDE | Documented | Unverified locally | `PromptSubmit` hook + `.kiro/steering/` | Yes | `Full` |
| Gemini CLI | CLI | Documented | Unverified locally | `SessionStart` hook + `GEMINI.md` | Yes | `Full` |
| Cline (CLI/IDE) | CLI/IDE | Documented | `~/.cline/data/` (unverified) | `TaskStart` hook + `.cline/rules/` | Yes | `Full` |
| Cursor | IDE | Documented | `state.vscdb` (unverified) | `sessionStart` hook + `.cursor/rules/*.mdc` | Yes | `Full` |
| Windsurf | IDE | Documented | `~/.windsurf/transcripts/` (unverified) | `pre_user_prompt` hook + `.windsurfrules` | Yes | `Full` |
| VS Code Copilot | IDE | Partial local | `workspaceStorage/*/chatSessions/` | `sessionStart` hook + `.github/instructions/` | Yes | `Full` |
| Aider | CLI | Documented | `.aider.chat.history.md` | `.aider.conf.yml` `read:` | No | `PushOnly` |
| Claude Desktop | Desktop | Partial local | `POST /ingest` (see `OD-01`) | N/A | Yes | `PullOnly` |
| ChatGPT / Claude / Gemini Web | Web | Documented | `POST /ingest` (browser bridge) | N/A | No | `BridgeOnly` |
| Copilot Cloud Agent | Cloud | Documented | None | None | No | `Unsupported` |
