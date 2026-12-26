# Roadmap

Current status and explicitly deferred/next ideas on the `blood` branch (native Blood host core + embedded pure-Blood PsychoScript + O(1) world-space ink + opt-in draw diagnostics; see [Blood host rewrite](../.agents/notes/implemented/architecture/2026-12-25-blood-host-rewrite.md), [pure-Blood PsychoScript embedding](../.agents/notes/implemented/architecture/2026-12-25-blood-psychoscript-embedding.md), [Blood host performance](../.agents/notes/implemented/architecture/2026-12-25-blood-host-performance.md), and [world-space ink and draw diagnostics](../.agents/notes/implemented/architecture/2026-12-25-blood-world-ink-and-draw-diag.md)). Completed Rust/Rune M1–M2 checklists live in [History](history.md); landed changes are in [Changelog](changelog.md); rationale, alternatives, and costs live in `.agents/notes/implemented/`. Known current problems with evidence and mitigations live in [Open problems](problems.md).

## Current status (Blood branch)

- **Native Blood host + embedded PsychoScript:** root `package.blood`, `workspace.blood`, `vendor/psychoscript/`, and `src/*.blood` on `pkg/ui`, `pkg/ui/app`, and `ui.tokens`. Implements `Viewport`/`CameraController`/`ViewTransform`, atomic `state/workspace-view.json` persistence, native default wheel policy + magnify, tolerant `config.json` (cached `encoded`) + `input.bindings`, always-present `RootScene` (`Camera`, `Background`, `Grid`, generic `Element`, `Background`/`Grid` controller commands, `ElementMeta`, `RenderPlanCache`), bounds-based click selection + `editor.selection` outline, adaptive `grid` + `GridCache`/`GridPrimCache`, session-only `DrawingDocument` + incremental `ActiveStrokeFilter` + `InkWorldCache` + revision-keyed world-space `InkPrimCache` (transformed in O(1) across pan/zoom/resize via `Style.scale` + `View.begin_memo` and `<= 256`-stroke chunked `canvas_static` layers), opt-in `HIPPOCOMPASS_DRAW_LOG` monitor (`src/draw_diag.blood`), `ToolLayer` + scripted tools + world-anchored hold-left `editor.menu`, pure-Blood PsychoScript content/node VMs (`@app/camera`, `@app/config.changed`, `@app/nodes`, `@app/signals`, `@app/tools`, `@rune/ui`), reload generation transactions, zero-clone live/hook bridges, memoized dirty-only Element surface rendering, adaptive `FrameTick`, and opt-in direct input hooks.
- **Prior Rust/Rune reference:** Milestone 1–2 host history and reference contracts originated on `exp/thin-host`; see [History](history.md).

## Deferred / next ideas

Unchecked items are explicitly deferred or next-idea candidates, not commitments.

### Blood host follow-ups

- [ ] Real-window desktop smoke test and GPU paint timing capture via `HIPPOCOMPASS_DRAW_LOG=stderr blood run --release -- --tool scripts/proof`.
- [ ] Arm initial `PollTick`/`FrameTick` before the first UI message in `src/main.blood` if `ui.app.run` does not emit a startup event.
- [ ] Headless CLI inspection flags (`--tree`/`--snap`/`--script`) or Blood-native replacement for `scripts/dev/fast-content-check.py`.
- [ ] Retire `vendor/psychoscript/` and the extra workspace member in `workspace.blood` once upstream `anomalyco/psychoscript` addresses `#512` (pure-Blood `ps.Host` session API) and `#513` (direct `.Git`/`blood pkg lock` consumption); see [upstream-updates.md](upstream-updates.md).

### Architecture and promotion

- [ ] Future promotions of other script-owned mechanisms beyond the applied workspace wheel policy (candidate following [promotion.md](promotion.md), not committed).

### UI and workspace

- [ ] Opt-in screen overlays/panels beyond the host hold-left menu (no default panels, toolbars, HUD, or overlays).
- [ ] Further grid/background options beyond current color/visibility overrides.
- [ ] Tool selection UI, shortcut system, custom/scripted menu items, or scripted menu customization.
- [ ] Multi-document/workspace state.

### Nodes, input, and tools

- [ ] Node catalog or additional node kinds beyond the generic `Element` (no catalog).
- [ ] 3D editor, 3D nodes/transforms, or 3D navigation/tools (2D only).
- [ ] Arbitrary script node mutation, general node serialization, or undo/history.
- [ ] Live coding-agent wiring or no-reload live execution of agent-authored PsychoScript UI.
- [ ] Input hook points beyond `wheel`.
- [ ] Separate runtime/gameplay input layer and scripted long-press dispatch while native `hold-menu` is inactive.
- [ ] Persistent drawing files/save-load and document schema versioning.
- [ ] Excalidraw-inspired stroke editing: selecting/moving/restyling/deleting existing strokes, undo/redo history, clear/erase commands, variable-width/pressure/perfect-freehand rendering and smoothing tuning, drawing tool modes/toolbar/style controls, laser/collaboration/PDF-image export.
- [ ] Selection/focus auto-pruning on general host node detach beyond content generation cleanup.
- [ ] Time-windowed scripted tool diagnostics.
- [ ] Broader controller parent command set beyond narrow `Background`/`Grid` commands.
- [ ] Multiple mounted content nodes/children worlds.
- [ ] Fixed time steps and group VMs/connections (groups remain tags).
- [ ] Preview/process isolation.

### Capabilities and scale

- [ ] OpenCode capability.
- [ ] File capabilities.
- [ ] Spatial culling/virtualization beyond per-Element bounds visibility, render culling, and viewport stroke clipping.

### Polish

- [ ] Documentation and test polish.


Phase 1 (in progress): native command registry, unified keymap schema/state machine, and host dispatch scaffolding landed; see changelog.
