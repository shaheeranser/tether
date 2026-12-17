# M06 Requirements — `bridges/browser-ext/` (Deferred Web Chat Bridge)

> **Status:** Deferred until M00–M05 core engine is complete and validated.

## Acceptance criteria

- **M06-R1:** WHEN the user is active on a supported web chat surface
  (`chatgpt.com`, `claude.ai`, `gemini.google.com`) with capture enabled for
  the tab, THE EXTENSION SHALL passively extract normalized conversation turns
  and `POST` them to `http://127.0.0.1:<port>/ingest` with the user's local
  bearer token (`OD-06`).
- **M06-R2:** WHEN a conversation is updated across multiple turns, THE
  EXTENSION SHALL send stable `(surface, external_id)` and monotonic `seq`
  numbers so `tetherd` ingests updates idempotently without duplicating turns.
- **M06-R3:** WHEN `tetherd` is unreachable, THE EXTENSION SHALL fail silently
  in the page without breaking chat UI and surface connection status only in
  the extension popup.
- **M06-R4:** WHEN the extension runs, THE EXTENSION SHALL never transmit
  conversation data to any remote host (strictly `127.0.0.1` only).
