# Tether Copilot Instructions

Follow `AGENTS.md`, `HANDOFF.md`, `specs/architecture.md`, and
`specs/agent-practices.md` as the authoritative project rules.

- Respect the 6-crate one-way DAG (`tether-store` is the only crate importing
  `rusqlite`; no `.unwrap()`/`.expect()` in non-test runtime code).
- Commit atomically after **each** completed `Mxx-Tnn` task before starting the
  next one; never batch multiple new modules or handoff docs into one commit.
- Run `./scripts/check` before every commit and never add `Co-authored-by:`
  agent trailers.
