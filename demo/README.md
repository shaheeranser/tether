# Tether Demo — Interrupted Harness Handoff

A reproducible, self-contained demo showing Tether's core workflow:

1. **Web brainstorm (`POST /ingest`):** A ChatGPT Web conversation decides the
   HMAC webhook signature requirements (`HMAC-SHA256`, constant-time compare,
   reject empty signatures).
2. **Repo setup (`tether init --link`):** Links the web session, configures
   Claude Code + GitHub Copilot CLI hooks/rules, and keeps `git status` clean
   via `.git/info/exclude`.
3. **Parallel sibling worktree (`feat/billing-csv`):** A sibling agent edits
   `webhook.py` (creating a file collision) and logs a private branch token
   (`BILLING_PRIVATE_991`) that must stay isolated from `main`.
4. **Harness A interrupted mid-task (rate limit):** Claude Code starts working,
   hits a failing test trace (`AssertionError: empty signature was accepted`),
   and stops on a simulated `429 rate_limit_error`. `tetherd` passively
   captures the transcript and recompiles `.tether/HEAD.md`.
5. **Harness B picks up in a fresh session (zero manual handoff):** GitHub
   Copilot CLI (or the deterministic runner) starts fresh on `main`, sees the
   failing test trace, sibling collision warning, and linked web brainstorm —
   with zero sibling branch leakage — and recalls deeper details via read-only
   `tether_search`.

## Run

### Deterministic (offline, zero API tokens)

```sh
./scripts/demo
```

### Live (`copilot -p` fresh pickup session)

```sh
./scripts/demo --live
```

Use `--keep` to preserve the temporary demo directory for manual inspection.
