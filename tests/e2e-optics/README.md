# Tether L2 E2E Suite (Mozark AI Optics Framework)

Playwright-driven YAML E2E tests for `bridges/browser-ext/` against a local mock
chat server and live `tetherd`, plus opt-in local live-profile / Electron
configurations for verifying real `chatgpt.com`, `claude.ai`,
`gemini.google.com`, and desktop IDE surfaces.

## Layout

- `mock_server.py` — Deterministic local HTTP server serving sanitized mock
  ChatGPT, Claude, and Gemini conversation DOMs with a streaming toggle.
- `run_ci.py` — Spawns `tetherd` (ephemeral DB/socket/port/token) + `mock_server.py`
  and verifies the Optics YAML scenarios against them.
- `config.ci.yaml` — CI-ready Optics Framework config (Playwright driver, headless).
- `config.live.example.yaml` — Opt-in local live-profile / Electron config template
  (never runs in CI; requires user-authenticated browser profile).
- `scenarios/` — Declarative Optics YAML test flows:
  - `browser_ext_mock_ingest.yaml` — Mock chat -> extension DOM capture ->
    `POST /ingest` -> `tether sessions --unlinked` check.
  - `live_web_chats.example.yaml` — Opt-in live selector verification template.

## Running

### CI-ready mock server + `tetherd` smoke check (zero external network)

```sh
python3 tests/e2e-optics/run_ci.py
```

### With Optics Framework installed

```sh
pip install optics-framework playwright
playwright install chromium
optics test tests/e2e-optics/scenarios/browser_ext_mock_ingest.yaml \
  --config tests/e2e-optics/config.ci.yaml
```

### Opt-in local live verification (never committed credentials/profiles)

Copy `config.live.example.yaml` to `config.live.local.yaml` (ignored or kept
outside git), point `profile_dir` at a dedicated test browser profile, and run:

```sh
optics test tests/e2e-optics/scenarios/live_web_chats.example.yaml \
  --config tests/e2e-optics/config.live.local.yaml
```
