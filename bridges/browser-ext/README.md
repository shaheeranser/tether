# Tether Web Bridge (`bridges/browser-ext`)

Manifest V3 WebExtension (Chromium & Firefox) that passively captures
conversations from `chatgpt.com`, `claude.ai`, and `gemini.google.com` and posts
normalized payloads to your local `tetherd` daemon at
`http://127.0.0.1:7337/ingest`.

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
3. Open the extension popup, paste the token from `~/.config/tether/ingest.token`,
   and click **Save & Check**.

### Firefox (128+)
1. Open `about:debugging#/runtime/this-firefox`.
2. Click **Load Temporary Add-on…** and select `bridges/browser-ext/manifest.json`.
3. Configure the bearer token in the extension popup.

## Tests

Zero external npm dependencies; runs offline with Node's built-in test runner:

```sh
cd bridges/browser-ext && npm test
```
