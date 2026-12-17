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
3. **Per-task loop (repeat for each `Mxx-Tnn`):**
   - Implement the smallest coherent change for **one** task/module. Do not
     pre-build future milestones or add unrequested abstractions. For bug fixes
     and new parser/store behavior, write and run the test first.
   - Verify with `./scripts/check` and record exact commands/outcomes.
   - Stage deliberately, review `git diff --cached`, and create **one atomic
     commit** for that task before starting the next task.
4. **Sync docs (separate commit):** After all targeted tasks are committed,
   update affected specs (`tasks.md`, `roadmap.md`) and `HANDOFF.md` in a
   dedicated `docs(handoff):` commit. Leave the build green.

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

## 5. Atomic commits and PR discipline

An **atomic commit** is the smallest self-contained change that addresses one
concern (`Mxx-Tnn` task, module, or test suite), passes `./scripts/check` on its
own, and can be reviewed, reverted, or `git bisect`ed independently.

- **Commit per task, never per milestone:** Finish `Mxx-T01` -> `./scripts/check`
  -> commit, then start `Mxx-T02`. Do not bundle multiple new source modules,
  separate integration test suites, or `HANDOFF.md` updates into one commit.
  Enforced by `scripts/hooks/pre-commit`.
- Conventional, human-readable subjects:
  `feat(scope):`, `fix(scope):`, `docs:`, `test:`, `chore:`, `refactor:`, `ci:`.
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
