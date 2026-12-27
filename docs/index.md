# Documentation

Documentation map for Hippocompass (native Blood host with embedded pure-Blood PsychoScript on the `blood` branch). Current behavior is described in present tense; completed milestone history and forward changes are kept separate.

## Current facts and guides

- [README](../README.md): overview, quick start, build/test commands, credits, and license.
- [Development, diagnostics, and profiling](development.md): Linux GUI (`wgpu-native`) setup, desktop launcher, environment variables, `HIPPOCOMPASS_DRAW_LOG`, `HIPPOCOMPASS_PERF_PROBE`, and `HIPPOCOMPASS_SEED_STROKES`.
- [AGENTS.md](../AGENTS.md): concise agent-agnostic rules, approval gate, invariants, commands, and skills map.
- [docs/AGENTS.md](AGENTS.md): docs current-fact editing rules.
- [Architecture](architecture.md): implemented host structure, ownership boundaries, `RootScene`/nodes/lifecycle/tree-order rendering, empty-workspace invariant, tool layer/menu, input/ink pipelines, camera/grid, content reloads, and persistence.
- [Scripting](scripting.md): host/script boundary, capabilities, reload generation transactions, errors/limits.
- [Roadmap](roadmap.md): current status, explicitly deferred/next ideas, and open rationale questions.
- [Open problems](problems.md): current known problems with area, impact, evidence, mitigations, and next investigations.
- [Promotion process](promotion.md): implementation tier/promotion process and applied native wheel policy status.
- [Upstream updates](upstream-updates.md): Blood and PsychoScript pins, update checks, upgrade steps, minimal `vendor/psychoscript/` patches, and verification gate.
- [Rendering pipeline explainer](reports/render-pipeline.html): static single-page visual walkthrough of the rendering pipeline.

## References

- [Code Mode](references/codemode.md): agent tool-execution reference.

## History and changes

- [History](history.md): completed Milestone 1 and Milestone 2 checklists plus the historical target-design and increment record.
- [Changelog](changelog.md): forward-going changelog.

## Evidence and historical artifacts

- [Wheel zoom fix audit](reports/wheel-zoom-fix-audit.html): historical trace-driven audit evidence for the symmetric exponential wheel zoom fix.
- [Archived workspace controller](../scripts/archive/workspace-controller/README.md): archived/non-live provenance and retirement record (never loaded by the host).

## Decision notes

Decisions live under `.agents/notes/` by status (`proposed/`, `implemented/`, `rejected/`, `archived/`) and category (`feature`, `bug-fix`, `simplification`, `architecture`, `process`, `testing`). There is no global note index; frontmatter `scope` and topic are the retrieval index. Use `.agents/skills/agent-notes/SKILL.md` and see [AGENTS.md](../AGENTS.md) and [docs/AGENTS.md](AGENTS.md).
