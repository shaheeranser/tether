# M06 Design — `bridges/browser-ext/` (Deferred Web Chat Bridge)

> **Status:** Deferred until M00–M05 core engine is complete and validated.

## 1. Purpose

Bridge disconnected web AI chats (ChatGPT, Claude, Gemini) passively into
Tether's local `POST /ingest` endpoint without manual copy-paste handoffs or
brittle Electron cache scraping (`OD-01`).

## 2. Architecture

- Manifest V3 WebExtension under `bridges/browser-ext/` (Chromium + Firefox
  compatible).
- Minimal host permissions limited to `chatgpt.com`, `claude.ai`,
  `gemini.google.com`, and `http://127.0.0.1/*`.
- Per-site DOM/network adapter modules emitting the normalized `http_ingest`
  JSON schema validated by `tether-parsers::http_ingest`.
- Popup UI displaying `GET /health` status, bearer token configuration, and a
  per-conversation "Exclude / Pause" toggle.

## 3. Open decisions

- **`OD-01`**: Confirms browser/bridge-only capture for Web & Desktop chats.
- **`OD-06`**: Bearer-token auth and `Origin` allowlist for extension IDs.
