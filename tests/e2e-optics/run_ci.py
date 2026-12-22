#!/usr/bin/env python3
"""CI-ready runner for Tether L2 Optics mock server + live tetherd round-trip."""

from __future__ import annotations

import json
import shutil
import socket
import subprocess
import tempfile
import threading
import time
import urllib.request
from http.server import HTTPServer
from pathlib import Path

from mock_server import MOCK_PAGES, MockChatHandler

ROOT = Path(__file__).resolve().parent.parent.parent


def find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def main() -> int:
    tetherd = ROOT / "target/debug/tetherd"
    tether = ROOT / "target/debug/tether"
    if not tetherd.exists() or not tether.exists():
        subprocess.run(["cargo", "build", "--workspace"], cwd=ROOT, check=True)

    mock_port = find_free_port()
    mock_server = HTTPServer(("127.0.0.1", mock_port), MockChatHandler)
    mock_thread = threading.Thread(target=mock_server.serve_forever, daemon=True)
    mock_thread.start()

    with tempfile.TemporaryDirectory(prefix="tether-optics-ci-") as tmp_str:
        tmp = Path(tmp_str)
        db_path = tmp / "tether.db"
        sock_path = tmp / "tetherd.sock"
        token_path = tmp / "ingest.token"
        http_port = find_free_port()

        daemon = subprocess.Popen(
            [
                str(tetherd),
                "--db", str(db_path),
                "--socket", str(sock_path),
                "--http-port", str(http_port),
                "--token-path", str(token_path),
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            for _ in range(100):
                if sock_path.exists() and token_path.exists():
                    break
                time.sleep(0.05)

            # 1. Verify all mock DOM routes serve expected canary text.
            for route in MOCK_PAGES:
                with urllib.request.urlopen(f"http://127.0.0.1:{mock_port}{route}", timeout=5) as resp:
                    assert resp.status == 200, f"unexpected status on {route}: {resp.status}"
                    body = resp.read().decode("utf-8")
                    assert "OPTICS_CANARY_" in body, f"missing canary in {route}"

            # 2. Verify live tetherd /ingest accepts normalized extension payload.
            token = token_path.read_text(encoding="utf-8").strip()
            payload = json.dumps({
                "surface": "chatgpt-web",
                "external_id": "mock-chatgpt-1",
                "title": "Mock ChatGPT Architecture",
                "turns": [
                    {"role": "user", "content": "Explain OPTICS_CANARY_CHATGPT_001 design."},
                    {"role": "assistant", "content": "Tether keeps capture strictly passive."},
                ],
            }).encode("utf-8")
            req = urllib.request.Request(
                f"http://127.0.0.1:{http_port}/ingest",
                data=payload,
                method="POST",
                headers={
                    "Content-Type": "application/json",
                    "Authorization": f"Bearer {token}",
                    "Origin": "chrome-extension://tether-optics-ci",
                },
            )
            with urllib.request.urlopen(req, timeout=5) as resp:
                assert resp.status == 200, f"ingest failed: {resp.status}"

            # 3. Verify `tether sessions --unlinked` surfaces the ingested web session.
            sessions_out = subprocess.check_output(
                [str(tether), "--socket", str(sock_path), "sessions", "--unlinked"],
                text=True,
                timeout=5,
            )
            assert "chatgpt-web:mock-chatgpt-1" in sessions_out, sessions_out

            if shutil.which("optics"):
                print("optics binary found: ready to execute YAML scenarios")
            else:
                print("L2 CI smoke PASSED (mock server + live tetherd /ingest + tether sessions); optics CLI not installed")
        finally:
            daemon.terminate()
            try:
                daemon.wait(timeout=5)
            except subprocess.TimeoutExpired:
                daemon.kill()
            mock_server.shutdown()
            mock_server.server_close()

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
