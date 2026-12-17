---
trigger: always_on
---

# Tether Project Invariants

Follow `AGENTS.md`, `specs/agent-practices.md`, and `specs/architecture.md` as
the authoritative project rules.

1. **Strictly passive capture:** Never add MCP write, checkpoint, or note-saving
   tools. All capture is out-of-band via `tetherd`.
2. **Read-only MCP surface:** `tether mcp` exposes only `tether_search` and
   `tether_get_turns`.
3. **Deterministic, lightweight daemon:** Never add local LLMs, neural
   embeddings, or vector databases. Use SQLite FTS5 (BM25) and branch-lineage
   filtering.
4. **Workflow-agnostic core:** Never add milestones, sprints, or ticket boards
   to `tether-core` or the SQLite schema.
5. **Open decisions (`OD-xx`):** Never silently resolve an open decision in
   `specs/open-decisions.md` or a milestone `design.md`. Surface it to the
   owner.
6. **Evidence rule:** Cite a command, file path, or URL for factual claims
   about harnesses, schemas, or performance; otherwise mark them unverified.
7. **Atomic per-task commits:** Commit after **each** completed `Mxx-Tnn` task
   before starting the next one. Never batch a full milestone, multiple new
   source modules, or `HANDOFF.md` updates into one commit. Every commit must
   pass `./scripts/check`, use a conventional subject, and contain zero
   `Co-authored-by:` agent trailers.
