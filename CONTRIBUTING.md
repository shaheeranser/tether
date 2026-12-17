# Contributing to Tether

Thank you for your interest in contributing to Tether.

## Before you start

1. Read [`specs/architecture.md`](specs/architecture.md) for the non-negotiable
   invariants and 6-crate one-way DAG.
2. Read [`specs/style-guide.md`](specs/style-guide.md) and
   [`specs/agent-practices.md`](specs/agent-practices.md).
3. Check [`specs/roadmap.md`](specs/roadmap.md) and the active milestone's
   `design.md`, `requirements.md`, and `tasks.md`.
4. Do not silently resolve owner-reserved open decisions (`OD-xx` in
   [`specs/open-decisions.md`](specs/open-decisions.md)). Open an issue or
   discussion if your work depends on one.

## Local setup

Prerequisites: Rust 1.88+ (Edition 2024), Git, and optionally Node.js 18+ for
the WebExtension tests under `bridges/browser-ext/`.

Activate the repository Git hooks once per clone:

```sh
git config core.hooksPath scripts/hooks
```

Run the full verification gate before opening a pull request:

```sh
./scripts/check
```

This enforces crate dependency boundaries, bans `.unwrap()`/`.expect()` in
non-test runtime code, and runs `cargo fmt --all -- --check`,
`cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`, and `node --test bridges/browser-ext/tests/*.test.js`
(when Node.js is available).

## Adding a harness adapter

Every new harness parser must include:

- Verified path/schema notes in [`specs/harness-matrix.md`](specs/harness-matrix.md).
- Minimal, **sanitized** regression fixtures under `fixtures/transcripts/`
  (never commit raw user transcripts, secrets, or absolute home paths).
- Offline unit tests in `tether-parsers`.

## Commit hygiene

- Use small, single-concern conventional commits (`feat(scope):`, `fix(scope):`,
  `docs:`, `test:`, `chore:`, `refactor:`, `ci:`).
- Leave `./scripts/check` green at every commit.
- Do not add `Co-authored-by:` trailers for AI agents or tooling.
- Sign off commits (`git commit -s`) when contributing patches.
