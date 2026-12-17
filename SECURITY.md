# Security Policy

## Supported versions

Tether is pre-1.0. Only `main` at the current commit and the latest published
release (once tagged) are supported.

## Reporting a vulnerability

Please **do not open a public issue** for a security problem.

Use GitHub's private vulnerability reporting on this repository:
[Report a vulnerability](https://github.com/shaheeranser/tether/security/advisories/new).
If that form is unavailable, email `shaheer.anser@gmail.com` with
`tether security` in the subject.

Include, as far as you can: the commit or version, the affected crate/component,
a minimal reproduction, and the impact you believe it has.

## Scope

Tether processes local AI chat transcripts, watches git repositories, and
exposes local IPC surfaces. High-priority security boundaries include:

- **Localhost HTTP `/ingest` (`tetherd`):** bound strictly to `127.0.0.1` with
  bearer-token authentication and request size caps. Cross-origin or
  DNS-rebinding bypasses are in scope.
- **Unix domain socket (`tetherd.sock`):** owner-only `0600` permissions and
  strictly read-only MCP exposure (`tether_search`, `tether_get_turns`).
- **Untrusted transcript/log parsing (`tether-parsers`):** crafted JSONL,
  compressed `.jsonl.zst`, or SQLite rows must never panic `tetherd`, exhaust
  memory, or cause path traversal.
- **Privacy & diagnostics:** raw transcript contents, secrets, and bearer
  tokens must never be logged to `stderr` or leaked via `GET /health`.
