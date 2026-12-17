# Sanitized Transcript Fixtures

Minimal, deterministic regression fixtures for `tether-parsers`.

Every fixture in this directory mirrors the **exact on-disk record shape**
verified locally on 2026-12-17 (see `specs/harness-matrix.md`), with all
identifying data replaced by synthetic values:

- Paths use `/workspace/demo-repo` (never real home directories).
- IDs use deterministic synthetic UUIDs (`00000000-0000-4000-8000-...`).
- Message bodies use minimal synthetic coding exchanges including a failing
  tool trace to exercise `tether-compiler` error-tail preservation.

| Directory | Surface | Verified Source Shape |
| --- | --- | --- |
| `claude-code/` | `claude-code` | `~/.claude/projects/<encoded-cwd>/<uuid>.jsonl` |
| `codex/` | `codex` | `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` |
| `command-code/` | `command-code` | `~/.commandcode/projects/<slug>/<uuid>.jsonl` + `.meta.json` |
| `opencode/` | `opencode` | `~/.local/share/opencode/opencode.db` (v1 + v2 SQL seed) |
| `antigravity/` | `antigravity` | `~/.gemini/antigravity/brain/<id>/.system_generated/logs/transcript.jsonl` |
| `copilot-cli/` | `copilot-cli` | `~/.copilot/session-state/<uuid>/{workspace.yaml,checkpoints/index.md}` |
