# Tether Web Bridge (`bridges/browser-ext`)

Manifest V3 WebExtension (Chromium & Firefox) that passively captures
conversations from `chatgpt.com`, `claude.ai`, and `gemini.google.com` and posts
normalized payloads to your local `tetherd` daemon at
`http://127.0.0.1:7337/ingest`.

## Prerequisites

1. Build and start `tetherd` locally (see the root [`README.md`](../../README.md)):
   ```sh
   tetherd --worktree /path/to/your-repo
   ```
2. Read your auto-generated 256-bit bearer token (`0600`):
   ```sh
   cat ~/.config/tether/ingest.token
   ```
   (Or `$XDG_CONFIG_HOME/tether/ingest.token` if `XDG_CONFIG_HOME` is set.)

## Security & privacy guarantees

- **Localhost only (`M06-R4`):** Host permissions are strictly restricted to
  `chatgpt.com`, `claude.ai`, `gemini.google.com`, and `http://127.0.0.1/*`.
  Conversation data is never transmitted to any remote server.
- **Bearer token auth (`OD-06`):** All `POST /ingest` calls authenticate with
  the local 256-bit bearer token from `~/.config/tether/ingest.token` (`0600`)
  and originate from the extension background worker (`chrome-extension://` or
  `moz-extension://`).
- **Silent offline fallback (`M06-R3`):** If `tetherd` is stopped or
  unreachable, the extension never interrupts the chat page and reports offline
  status only in the popup.

## Load unpacked

### Chromium / Chrome / Brave / Edge
1. Open `chrome://extensions` and enable **Developer mode**.
2. Click **Load unpacked** and select `bridges/browser-ext/`.
3. Open the extension popup, confirm the port (default `7337`), paste the token
   from `~/.config/tether/ingest.token`, and click **Save & Check**.

### Firefox (128+)
1. Open `about:debugging#/runtime/this-firefox`.
2. Click **Load Temporary Add-on…** and select `bridges/browser-ext/manifest.json`.
3. Open the extension popup, confirm the port, paste the bearer token, and
   click **Save & Check**.

## Usage & linking conversations to a repository

1. Open a conversation on `chatgpt.com/c/<id>`, `claude.ai/chat/<id>`, or
   `gemini.google.com/app/<id>`.
2. The content script passively observes completed turns (debounced 1,200 ms)
   and posts them idempotently to `POST http://127.0.0.1:<port>/ingest`.
3. Open the extension popup to:
   - Check daemon health (`Online` / `Offline`), daemon version, and last sync
     time.
   - Toggle **Exclude / Pause this conversation** to suppress capture for a
     sensitive chat.
   - View the **Active chat** session ID (for example `chatgpt-web:<id>`,
     `claude-web:<id>`, or `gemini-web:<id>`).
4. Captured web conversations are stored globally (`project_id = NULL`) until
   you link them to a local git repository that `tetherd` is tracking:
   ```sh
   cd /path/to/your-repo
   tether link chatgpt-web:<id>
   ```
   Once linked, the conversation appears in `.tether/HEAD.md` and is searchable
   from local coding harnesses via `tether_search` and `tether_get_turns`.

## Verification status & tests

Zero external npm dependencies; runs offline with Node's built-in test runner
(Node.js 18+):

```sh
cd bridges/browser-ext && npm test
```

> **Note:** All 10 offline unit/flow tests (manifest permissions, `127.0.0.1`
> guard, DOM normalization, deduplication, pause control, and offline fallback)
> run in `./scripts/check`. Live DOM selectors against production `chatgpt.com`,
> `claude.ai`, and `gemini.google.com` markup have not yet been end-to-end
> verified in a live browser session and may require adjustment if upstream
> site markup changes.
