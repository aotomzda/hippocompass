# Roadmap

Current status and explicitly deferred/next ideas on the `blood` branch (native Blood host + embedded pure-Blood PsychoScript; see [Architecture](../specs/architecture.md), [Scripting](../specs/scripting.md), and `.agents/notes/implemented/`). Completed Rust/Rune M1–M2 checklists live in [History](../history/history.md); landed changes are in [Changelog](../history/changelog.md); known current problems live in [Open problems](problems.md).

## Current status (`blood` branch)

- **Native Blood host + embedded PsychoScript:** `src/*.blood`, `package.blood`, `workspace.blood`, and `vendor/psychoscript/` (`caps: []`, zero FFI) on Blood `pkg/ui`, `pkg/ui/app`, and `ui.tokens`. Implements `Viewport`/`CameraController`/`ViewTransform`, atomic `state/workspace-view.json` persistence, native default wheel policy + magnify, tolerant `config.json` + unified `input.keymap` (with legacy `input.bindings` translation), Layer-1 `PointerGestureRecognizer` (`Raw`/`Managed` lanes, `LONG_PRESS_CLICK_SLOP`, sub-slop replay, immediate `pointer.move`) + `InputStateMachine` (leaders/contexts), `CommandRegistry`, `SlotRegistry`, `OverlayRegistry`, always-present 7-kind `RootScene`, bounds-based click selection, adaptive `Grid` (`GridPrimCache` + `View.begin_memo`), session-only `DrawingDocument` (select/move/restyle/delete/erase/undo/redo, `ActiveStrokeFilter`, prefix-stable streaming 4-LOD simplification, `1024×1024` world-space `InkPrimCache` tiling + `sync_active_only` fast path), opt-in `HIPPOCOMPASS_DRAW_LOG`, `--tool` content + `--extensions` multi-extension VMs (`@rune/ui` + `@app/{camera,config,nodes,signals,tools,commands,slots,overlays,ink,selection,input}`), per-Element node VMs with virtual-clock pause/wake, reload generation transactions, and `ui.app.Runner` startup tick arming.

## Deferred / next ideas

Unchecked items are explicitly deferred or next-idea candidates, not commitments.

### Blood host follow-ups

- [ ] Real-window desktop smoke test and GPU paint timing capture via `HIPPOCOMPASS_DRAW_LOG=stderr blood run --release -- --tool scripts/proof` (see [Open problems](problems.md)).
- [ ] OS-level cursor/pointer lock past viewport edges for unpressed `pointer.move` once upstream `pkg/ui` exposes it.
- [ ] Raw/relative hardware pointer deltas (`XI_RawMotion` / `zwp_relative_pointer_v1` / `WM_INPUT` / `CGEvent`) for sub-pixel raw mouse ink registration once upstream `pkg/ui` exposes them (screen-pixel quantization is currently smoothed via `Stroke.capture_zoom`).
- [ ] Retire `vendor/psychoscript/` and the extra workspace member in `workspace.blood` once upstream `anomalyco/psychoscript` addresses `#512` (pure-Blood `ps.Host` session API) and `#513` (direct `.Git`/`blood pkg lock` consumption); see [upstream-updates.md](../guides/upstream-updates.md).

### Architecture and promotion

- [ ] Future promotions of other script-owned mechanisms beyond the applied workspace wheel policy (candidate following [promotion.md](../specs/promotion.md), not committed).

### UI and workspace

- [ ] Multi-document / multi-workspace state.
- [ ] Living persistent workspace Phase B: durable versioned workspace disk store and O(visible) spatial index (Phase A default off-screen/sub-pixel deactivation, `keepAlive`, lazy VM boot, and `saveHotState`/`loadHotState` hibernation landed; see [proposed living-workspace note](../../.agents/notes/proposed/architecture/2026-12-28-living-workspace-persistence-and-hibernation.md) and [implemented Phase A note](../../.agents/notes/implemented/architecture/2026-12-28-offscreen-deactivation-and-vm-hibernation.md)).
- [ ] Unlimited zoom Stages 2–3: multi-scale ink pyramid and nested coordinate frames with camera rebasing (Stage 1 `[0.001, 1000.0]` zoom, `f64` camera-relative projection, `ElementScreenLod` with hysteresis, and togglable `PenWidthMode` landed; see [proposed unlimited-zoom note](../../.agents/notes/proposed/architecture/2026-12-28-unlimited-zoom-and-screen-size-lod.md) and [implemented Stage 1 note](../../.agents/notes/implemented/architecture/2026-12-28-unlimited-zoom-stage1-and-pen-width-mode.md)).
- [ ] Further grid/background options beyond current color/visibility overrides.
- [ ] Richer opt-in extension UI (floating toolbars, style palettes, shape/sticky-note tools) built on `@app/overlays` + `@app/ink` + `lane: "raw"`.

### Nodes, input, and tools

- [ ] Persistent drawing/document files (versioned save/load schema).
- [ ] Variable-width / pressure / velocity-sensitive freehand ink rendering, laser pointer, collaboration, and PNG/SVG/PDF export.
- [ ] Node catalog or additional node kinds beyond the generic `Element`.
- [ ] 3D editor, 3D nodes/transforms, or 3D navigation/tools (2D only).
- [ ] General node serialization and scene-level undo/history beyond session ink.
- [ ] Live coding-agent wiring or no-reload live execution of agent-authored PsychoScript UI.
- [ ] Selection/focus auto-pruning on general host node detach beyond content generation cleanup.
- [ ] Time-windowed scripted tool diagnostics.
- [ ] Broader controller parent command set beyond narrow `Background`/`Grid` commands.
- [ ] Multiple mounted `--tool` content nodes / child worlds beyond `--extensions`.
- [ ] Fixed time steps and group VMs/connections (groups remain tags).
- [ ] Preview/process isolation.

### Capabilities and scale

- [ ] Coding-agent capability.
- [ ] File capabilities.
- [ ] Spatial culling/virtualization beyond per-Element bounds visibility, render culling, and `1024×1024` ink tiling.

### Polish

- [ ] Documentation and test polish.
