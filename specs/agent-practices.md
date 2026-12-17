# Agent practices

How work is done and how state persists across sessions in Tether.
`AGENTS.md` is the entry point; this file is the normative contract.

Normative code shape lives in [`style-guide.md`](style-guide.md); the system
overview and crate DAG live in [`architecture.md`](architecture.md); harness
capabilities live in [`harness-matrix.md`](harness-matrix.md); owner-reserved
decisions live in [`open-decisions.md`](open-decisions.md).

## 1. Persistence principle

**The repo is the state.** A fresh agent on a fresh machine must be able to
reconstruct: what the project is (`specs/architecture.md`), where the work
stands (`HANDOFF.md` + `specs/<milestone>/tasks.md` + `git log`), what is
decided (`design.md` + `specs/open-decisions.md`), and what must stay local
(`HANDOFF.md` local-only register). Nothing durable lives in chat history or
untracked files.

## 2. Session protocol

1. **Start:** Read `HANDOFF.md` -> `specs/architecture.md` -> active milestone
   `design.md`, `requirements.md`, and `tasks.md` -> `git status --short --branch`
   and `git log --oneline -10`.
2. **Scope:** Name the authorized milestone and task IDs before editing files.
   Work strictly within that scope.
3. **Implement:** Make the smallest coherent change that satisfies the spec.
   Do not pre-build hypothetical future milestones or add unrequested
   abstractions. For bug fixes and new parser/store behavior, write and run the
   test first.
4. **Verify:** Run `./scripts/check` locally before considering any change
   done. Record exact commands and outcomes; never claim an unverified result.
5. **Sync docs:** Update affected specs and tick/annotate every touched task in
   `tasks.md` (with a dated note if adding tasks). Update `HANDOFF.md` if the
   active milestone or next task changed.
6. **Commit:** Stage deliberately, review `git diff --cached`, and create a
   small, single-concern commit. Leave the build green at every commit.

## 3. The evidence rule

Claims about the world (harness storage paths, hook behaviors, SQLite schemas,
benchmark latency, upstream CLI flags) require sources: a command run, a file
path, or a URL. Mark unverified claims explicitly as `Documented (upstream)` or
`unverified`; never assert them as locally verified fact.

## 4. Open decisions (`OD-xx`)

Open decisions live in `specs/open-decisions.md` and at the end of each
milestone's `design.md`.

- An agent must **never** silently resolve an `OD-xx` item.
- If a task depends on an unresolved `OD-xx`, surface it to the owner and keep
  that task blocked until decided.
- Resolving an `OD-xx` is an owner act; when decided, record the decision,
  date, and rationale inline in the spec.

## 5. Commits and PR discipline

- Conventional, human-readable subjects:
  `feat(scope):`, `fix(scope):`, `docs:`, `test:`, `chore:`, `refactor:`, `ci:`.
- Single-layer / single-concern commits; build and tests green at every commit.
- **No `Co-authored-by:` trailers** for agents or tooling. Commits reflect the
  humans responsible. Enforced by `scripts/hooks/commit-msg`.
- Preserve history: amending, rebasing, force-pushing, or pushing to remotes
  requires explicit owner authorization.

## 6. Recorded fixtures and local-only inputs

- Every supported harness parser must have minimal, **sanitized** regression
  fixtures under `fixtures/transcripts/`.
- Never commit raw user transcripts, secrets, bearer tokens, cookies, SQLite
  WAL files, or absolute home paths (`/home/<user>/`, `/Users/<user>/`).
- Keep `target/`, `reports/`, `.tether/HEAD.md`, and live harness databases
  outside tracked files.
- Milestone run reports live in `reports/<milestone>/<YYYY-MM-DD>.md`
  (gitignored) and record commands run, real-input validation, and known gaps.
