# Documentation

Documentation map for Hippocompass (native Blood host with embedded pure-Blood PsychoScript on the `blood` branch). `docs/` holds living current-state documentation; `.agents/notes/` holds the immutable dated+categorized engineering decision log.

## Specs (living contracts)

- [Architecture](specs/architecture.md): ownership boundaries, `src/*.blood` module map, empty-workspace invariant, layered input pipeline, camera/persistence, rendering/ink invariants, and config schema.
- [Scripting](specs/scripting.md): host/script boundary, pure-Blood PsychoScript sandbox, native wheel default, `@app/*` capability matrix, per-Element node VMs, reload generation transactions, and `scripts/proof/` contract.
- [Promotion process](specs/promotion.md): PsychoScript-vs-native tier promotion process and applied native wheel policy status.

## Internals (living implementation details)

- [Input pipeline](internals/input-pipeline.md): Layer-1 `PointerGestureRecognizer` (`Raw`/`Managed` lanes, sub-slop replay, immediate `pointer.move`), `InputStateMachine`, `KeymapState`, and Layer-2 `HostState` `ActiveDrag` dispatch.
- [Ink pipeline](internals/ink-pipeline.md): `f64` world/stroke precision, `DrawingDocument` raw samples/`PenWidthMode`, 3-stage C1-smooth prefix-stable streaming LOD (`Detail`/`Fine`/`Medium`/`Coarse`), `InkPrimCache` per-LOD tile-local `InkTile` layout (`256`/`1024`/`4096`/`131072`), `SpatialIndex` hit-testing, `UndoTree` `InkOp`s, `state/workspace.json` persistence, and `to_svg` export.
- [Rendering and caching](internals/render-caching.md): `host_draw` order, `Style.scale` O(1) per-tile camera-relative `world_ink_transform_at`, `InkPrimCache` (`sync_with_diag` + `sync_active_only`), `GridPrimCache` (`View.begin_memo`), `RenderPlanCache`, and `ui.app.Runner` timer arming.
- [Script runtime](internals/script-runtime.md): `vendor/psychoscript/` bridge (`HippoPsHost`, zero-clone take/return), `@rune/ui` surface/canvas translation, per-Element node VMs with virtual-clock pause/wake, and reload generation transactions.

## Guides

- [README](../README.md): overview, quick start, build/test commands, credits, and license.
- [Development, diagnostics, and profiling](guides/development.md): Linux GUI (`wgpu-native`) setup, desktop launcher, env/CLI flags, `HIPPOCOMPASS_DRAW_LOG`, `HIPPOCOMPASS_PERF_PROBE`, and `HIPPOCOMPASS_SEED_STROKES`.
- [Upstream updates](guides/upstream-updates.md): Blood and PsychoScript pins, update checks, upgrade steps, minimal `vendor/psychoscript/` patches, and verification gate.
- [Extension development](guides/extensions.md): authoring, testing (headless render + playground staging), hot reload, and common pitfalls for PsychoScript extensions.
- [AGENTS.md](../AGENTS.md) and [docs/AGENTS.md](AGENTS.md): agent-agnostic workflow rules and docs editing conventions.

## Planning

- [Roadmap](planning/roadmap.md): explicitly deferred/next ideas and open rationale questions.
- [Open problems](planning/problems.md): current known problems with area, impact, evidence, mitigations, and next investigations.

## History and reports

- [Changelog](history/changelog.md): forward-going changelog.
- [History](history/history.md): completed Milestone 1 and Milestone 2 record (historical).
- [Rendering pipeline explainer](reports/render-pipeline.html): static single-page visual walkthrough.
- [Interactive architecture explorer](reports/architecture.html): interactive single-page diagram, subsystem simulators, and module map.
- [Wheel zoom fix audit](reports/wheel-zoom-fix-audit.html): historical trace-driven audit evidence.
- [Archived workspace controller](../scripts/archive/workspace-controller/README.md): retired non-live controller record.

## References

- [Code Mode](references/codemode.md): agent tool-execution reference.
- [OpenCode Reloaded](references/opencode-reloaded.md): hot-reloading plugins and registries via composable `State` transformations.
- [Agent canvas research](references/agent-canvas-research.md): Hex Annotate, OpenCode v2.6.7 loopback/MCP/free-model specs, and Godot inter-scene communication patterns.
- [OpenCode plugin system](references/opencode-plugin-system.md): OpenCode's config-driven plugin model (local dirs, npm, git specs, cache, load order, hooks, approval, hot reload) and its mapping to Hippocompass extensions.
- [Async extension fetching research](references/async-extension-fetching-research.md): non-blocking remote plugin/extension fetching across OpenCode, LazyVim/`lazy.nvim`, Zed, VS Code, and Neovim `vim.pack`, mapped to Blood's `std.sys.spawn_io` (`IoChild`).
- [Stage 3 ZUI rebasing research](references/stage3-zui-rebasing-research.md): nested local coordinate frames, camera anchor rebasing, and desert-fog navigation safeguards for the remaining Stage 3 proposal.

## Decision log (`.agents/notes/`)

Dated, categorized engineering decision log under `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md` (`proposed/`, `implemented/`, `rejected/`). There is no global note index; frontmatter `scope` and topic are the retrieval index (see `.agents/skills/agent-notes/SKILL.md`).
