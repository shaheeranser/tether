#!/usr/bin/env python3
"""Deterministic local mock chat server for Tether L2 Optics/Playwright E2E tests."""

from __future__ import annotations

import argparse
from http.server import BaseHTTPRequestHandler, HTTPServer

MOCK_PAGES = {
    "/c/mock-chatgpt-1": """<!doctype html>
<html><head><title>Mock ChatGPT Architecture</title></head>
<body>
  <main>
    <article data-message-author-role="user">
      <div>Explain OPTICS_CANARY_CHATGPT_001 design.</div>
    </article>
    <article data-message-author-role="assistant">
      <div>Tether keeps capture strictly passive via tetherd.</div>
    </article>
  </main>
</body></html>
""",
    "/chat/mock-claude-1": """<!doctype html>
<html><head><title>Mock Claude Review</title></head>
<body>
  <main>
    <div data-testid="user-message">Check OPTICS_CANARY_CLAUDE_001 invariant.</div>
    <div class="font-claude-message">Read-only MCP exposes only search and get_turns.</div>
  </main>
</body></html>
""",
    "/u/0/app/mock-gemini-1": """<!doctype html>
<html><head><title>Mock Gemini Notes</title></head>
<body>
  <main>
    <user-query>Summarize OPTICS_CANARY_GEMINI_001 routing.</user-query>
    <model-response>Branch-lineage filtering excludes unmerged sibling branches.</model-response>
  </main>
</body></html>
""",
}


class MockChatHandler(BaseHTTPRequestHandler):
    def do_GET(self) -> None:  # noqa: N802
        if self.path == "/health":
            body = b'{"status":"ok"}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return

        html = MOCK_PAGES.get(self.path)
        if html is None:
            self.send_response(404)
            self.end_headers()
            return

        body = html.encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format: str, *args: object) -> None:
        return


def main() -> int:
    parser = argparse.ArgumentParser(description="Serve mock chat DOM pages on 127.0.0.1.")
    parser.add_argument("--port", type=int, default=7447)
    args = parser.parse_args()
    server = HTTPServer(("127.0.0.1", args.port), MockChatHandler)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
