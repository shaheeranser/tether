# Roadmap

Milestone plan for Tether, ordered along the 6-crate one-way DAG in
[`architecture.md`](architecture.md) §2. A later milestone may depend on an
earlier one; earlier milestones never depend on later ones.

Each milestone directory contains:
- `requirements.md` — EARS-style testable acceptance criteria (`Mxx-Rn`)
- `design.md` — rationale, interfaces, failure modes, and gating `OD-xx` items
- `tasks.md` — ordered implementation checklist (`Mxx-Tnn`)

## Milestone sequence

| Milestone | Scope | Depends on | Gating ODs | Status |
| --- | --- | --- | --- | --- |
| [`00-scaffolding`](00-scaffolding/design.md) | 6-crate Cargo workspace, `tether-core` IR, UDS NDJSON protocol, MCP schemas, green `./scripts/check` | Phase 1 specs | None | Planned |
| [`01-store`](01-store/design.md) | `tether-store`: SQLite WAL/FTS5, idempotent cursors, branch-lineage visibility, worktree `branch_leases` | `00-scaffolding` | `OD-03` | Planned |
| [`02-parsers`](02-parsers/design.md) | `tether-parsers`: `HarnessIngestAdapter` registry + stateless parsers for verified local harnesses | `00-scaffolding` | `OD-02`, `OD-04`, `OD-05` | Planned |
| [`03-compiler`](03-compiler/design.md) | `tether-compiler`: pure deterministic 700–1,000 token `.tether/HEAD.md` renderer + golden tests | `00-scaffolding` | None | Planned |
| [`04-daemon`](04-daemon/design.md) | `tether-daemon` (`tetherd`): `tokio`, `notify` watchers, debounced atomic writes, UDS RPC, `axum` `/ingest` | `01-store`, `02-parsers`, `03-compiler` | `OD-01`, `OD-06`, `OD-07` | Planned |
| [`05-cli-and-mcp`](05-cli-and-mcp/design.md) | `tether-cli` (`tether`): `init`/`link`/`head`/`status`, `HarnessInjectAdapter` registry, `tether mcp` stdio shim | `00-scaffolding`, `04-daemon` | `OD-02`, `OD-07` | Planned |
| [`06-bridges`](06-bridges/design.md) | `bridges/browser-ext/`: deferred WebExtension for ChatGPT/Claude/Gemini Web -> `POST /ingest` | `04-daemon` | `OD-01`, `OD-06` | Deferred |

## Parallel workstreams

Once `00-scaffolding` is complete, `01-store`, `02-parsers`, and `03-compiler`
have **zero inter-dependencies** (each depends only on `tether-core`) and may
be implemented in parallel. `04-daemon` integrates them, and `05-cli-and-mcp`
wires user-facing commands, harness turn-1 enforcement, and read-only MCP.
