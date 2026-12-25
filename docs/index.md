# Documentation

Documentation map for Hippocompass (native Blood host with embedded pure-Blood PsychoScript on the `blood` branch; see [Blood host rewrite](../.agents/notes/implemented/architecture/2026-12-25-blood-host-rewrite.md), [pure-Blood PsychoScript embedding](../.agents/notes/implemented/architecture/2026-12-25-blood-psychoscript-embedding.md), [Blood host performance](../.agents/notes/implemented/architecture/2026-12-25-blood-host-performance.md), and [world-space ink and draw diagnostics](../.agents/notes/implemented/architecture/2026-12-25-blood-world-ink-and-draw-diag.md)). Current behavior is described in present tense; completed milestone history and forward changes are kept separate.

## Current facts and guides

- [README](../README.md): quick start, commands, proof content, hot reload, input hooks, config/state, desktop launcher, headless verification, and fast checks.
- [AGENTS.md](../AGENTS.md): concise always-on agent rules, scope/approval baseline, knowledge model, invariants, commands, and links.
- [docs/AGENTS.md](AGENTS.md): docs current-fact editing rules.
- [Architecture](architecture.md): implemented host structure, ownership boundaries, `RootScene`/nodes/lifecycle/tree-order rendering, empty-workspace invariant, tool layer/menu, native wheel/hooks, camera/grid, content node/error cards/reload transactions, persistence.
- [Scripting](scripting.md): host/script boundary, native wheel default, input/tool dispatch, direct hooks contract, proof contract, `@app/nodes`/`@app/tools`/`@app/config`/`@app/camera` (retired `@app/input`), lifecycle subset, hot state, reload generation transactions, errors/limits.
- [Roadmap](roadmap.md): current status, explicitly deferred/next ideas, and unrecorded-rationale open questions.
- [Open problems](problems.md): current known problems with area, impact, evidence, mitigations, and next investigations (distinct from roadmap deferrals and decision notes).
- [Promotion process](promotion.md): current implementation tier/promotion process and applied native wheel policy status.
- [Upstream updates](upstream-updates.md): current Blood and PsychoScript pins, update checks, upgrade steps, minimal `vendor/psychoscript/` patch surface, and verification gate.
- [Rendering pipeline explainer](reports/render-pipeline.html): static single-page visual walkthrough of the implemented host/Rune rendering pipeline (Milestones 1–2); explanatory, with contracts owned by [Architecture](architecture.md) and [Scripting](scripting.md).

## History and changes

- [History](history.md): completed Milestone 1 and Milestone 2 checklists plus the historical target-design and increment record.
- [Changelog](changelog.md): forward-going changelog with existing history backfilled from real git commits and dates.

## Evidence and historical artifacts

- [Wheel zoom fix audit](reports/wheel-zoom-fix-audit.html): historical trace-driven audit evidence for the symmetric exponential wheel zoom fix.
- [Archived workspace controller](../scripts/archive/workspace-controller/README.md): archived/non-live provenance and retirement record (never loaded by the host).

## Decision notes

Decisions live under `.agents/notes/` by status (`proposed/`, `implemented/`, `rejected/`, `archived/`) and category (`feature`, `bug-fix`, `simplification`, `architecture`, `process`, `testing`). There is no global note index; frontmatter `scope` and topic are the retrieval index. Use the `agent-notes` skill and see [AGENTS.md](../AGENTS.md) for conventions. Implemented notes capture rationale, alternatives, and costs; this `docs/` tree holds current facts and pointers. See [docs/AGENTS.md](AGENTS.md).
