# Roadmap

Current status and explicitly deferred/next ideas on the `blood` branch (native Blood host + embedded pure-Blood PsychoScript; see [Architecture](../specs/architecture.md), [Scripting](../specs/scripting.md), and `.agents/notes/implemented/`). Completed Rust/Rune M1–M2 checklists live in [History](../history/history.md); landed changes are in [Changelog](../history/changelog.md); known current problems live in [Open problems](problems.md).

## Current status (`blood` branch)

- **Native Blood host + embedded PsychoScript:** `src/*.blood`, `package.blood`, `workspace.blood`, and `vendor/psychoscript/` (`caps: []`, zero FFI) on Blood `pkg/ui`, `pkg/ui/app`, `ui.tokens`, and `pkg/svg`. Implements `Viewport`/`CameraController`/`ViewTransform`, atomic `state/workspace-view.json` and schema-v1 `state/workspace.json` persistence, 9-level power-of-4 `SpatialIndex`, native default wheel policy + magnify, tolerant `config.json` + unified `input.keymap` (with legacy `input.bindings` translation), Layer-1 `PointerGestureRecognizer` (`Raw`/`Managed` lanes, `LONG_PRESS_CLICK_SLOP`, sub-slop replay, immediate `pointer.move`) + `InputStateMachine` (leaders/contexts), `CommandRegistry`, `SlotRegistry`, `OverlayRegistry`, always-present 7-kind `RootScene` with explicit `LifecycleState`, spatial-index-backed click selection, adaptive `Grid` (`GridPrimCache` + `View.begin_memo`), persistent `DrawingDocument` (`f64` world/stroke precision, `PenWidthMode`, select/move/restyle/delete/erase/undo/redo, `ActiveStrokeFilter`, C1-smooth prefix-stable streaming 4-LOD simplification, per-LOD tile-local `InkPrimCache` tiling `256`/`1024`/`4096`/`131072` + `sync_active_only` fast path), opt-in `HIPPOCOMPASS_DRAW_LOG`, `--tool` content + `--extensions` multi-extension + `scene.nodes` VMs (`@rune/ui` + `@app/{camera,config,nodes,signals,tools,commands,slots,overlays,ink,history,selection,clipboard,input}`), per-Element node VMs with virtual-clock pause/wake and `saveHotState`/`loadHotState` hibernation, reload generation transactions, and `ui.app.Runner` startup tick arming.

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

- [x] Multi-document / multi-world state + nested portal child worlds (`src/space.blood`, `WorldRecord` hot-swap, `WorldPortal` compositor with `MAX_PORTAL_DEPTH = 4` and hysteresis-guarded `auto_portal_rebase`, `CMD_WORLD_*`, and additive `state/worlds/world-<id>.json` persistence; see [implemented multi-world infinite zoom & portals note](../../.agents/notes/implemented/architecture/2027-01-02-multi-world-infinite-zoom-and-portals.md)).
- [x] Living persistent workspace (Phases A, B1, and B2 complete: default off-screen/sub-pixel pause, `keepAlive`, lazy VM boot, `saveHotState`/`loadHotState` hibernation, 9-level power-of-4 `SpatialIndex`, explicit `LifecycleState`, region-level scene hibernation, and schema-v1 atomic `state/workspace.json` persistence; see [implemented living-workspace note](../../.agents/notes/implemented/architecture/2026-12-28-living-workspace-persistence-and-hibernation.md) and [implemented Phase A note](../../.agents/notes/implemented/architecture/2026-12-28-offscreen-deactivation-and-vm-hibernation.md)).
- [x] Stage 4 true infinite zoom via telescoping `2^20` `SpaceFrame` tiers (`zoom_infinite_at_screen`, empty-frame pruning, ancestor `superzoom`, `< 36 px` `FrameImpostor` proxies, and `MAX_SPACE_LRU_CACHES = 16` LRU cache eviction; see [implemented multi-world infinite zoom & portals note](../../.agents/notes/implemented/architecture/2027-01-02-multi-world-infinite-zoom-and-portals.md)).
- [x] Unlimited zoom Stages 1–3: `f64` camera-relative projection, `ElementScreenLod` with hysteresis, and togglable `PenWidthMode` ([implemented Stage 1 note](../../.agents/notes/implemented/architecture/2026-12-28-unlimited-zoom-stage1-and-pen-width-mode.md)), multi-scale ink pyramid / `[1e-6, 1e6]` `f64` `log_zoom` / adaptive smoothing / `f64` `SpatialIndex` ([implemented Stage 2 note](../../.agents/notes/implemented/architecture/2026-12-29-multiscale-ink-pyramid-and-log-zoom.md)), and nested `CoordinateFrame` + LCA conversion, camera anchor rebasing with hysteresis (`ViewState` v2 migrating v1), unbounded logarithmic grid wrapping (`octave` + `minor_alpha`), `camera.{enterFrame,jumpToParent,jumpToRoot,zoomToFit,zoomToSelection}`, `ZuiLandmark` cues, and opt-in `scripts/extensions/zui-nav/init.js` ([implemented Stage 3 note](../../.agents/notes/implemented/architecture/2026-12-31-stage3-camera-rebasing-and-zui-navigation.md); supersedes [rejected unlimited-zoom note](../../.agents/notes/rejected/architecture/2026-12-28-unlimited-zoom-and-screen-size-lod.md)).
- [x] Native SVG rendering, GPU vector paths, ink-to-SVG export, deep-zoom cropping, `<text>` overlay lift, and decoupled headless SVG test suite (pure Blood via `pkg/svg` + `pkg/ui`, zero FFI; see [implemented native SVG note](../../.agents/notes/implemented/architecture/2026-12-28-native-svg-rendering-and-export.md)).
- [ ] Further grid/background options beyond current color/visibility overrides.
- [ ] Richer opt-in extension UI (floating toolbars, style palettes, shape/sticky-note tools) built on `@app/overlays` + `@app/ink` + `lane: "raw"`.

### Nodes, input, and tools

- [ ] Multi-version migrations and undo-tree history serialization beyond `state/workspace.json` schema v1.
- [ ] Variable-width / pressure / velocity-sensitive freehand ink rendering, laser pointer, collaboration, and PNG/PDF export.
- [ ] Node catalog or additional node kinds beyond the generic `Element`.
- [ ] 3D editor, 3D nodes/transforms, or 3D navigation/tools (2D only).
- [ ] General arbitrary subtree and script-runtime serialization beyond schema-v1 `state/workspace.json` (ink, host-owned `Element` nodes, and `ScriptUnit` hot states are persisted; `SceneOp` undo/redo is in `UndoTree`).
- [ ] Live coding-agent wiring or no-reload live execution of agent-authored PsychoScript UI (experimental opt-in branch `exp/opencode-canvas-studio` prototypes local OpenCode v2.6.7 loopback MCP + playground staging + `agent-studio` extension; see [implemented canvas studio note](../../.agents/notes/implemented/architecture/2026-12-29-opencode-canvas-studio.md)).
- [ ] Selection/focus auto-pruning on general host node detach beyond content generation cleanup.
- [ ] Time-windowed scripted tool diagnostics.
- [ ] Broader controller parent command set beyond narrow `Background`/`Grid` commands.
- [ ] Multiple mounted `--tool` content nodes / child worlds beyond `--extensions`.
- [ ] Fixed time steps and group VMs/connections (groups remain tags).
- [ ] Preview/process isolation.

### Capabilities and scale

- [ ] Coding-agent capability.
- [ ] File capabilities.
- [ ] Spatial culling/virtualization beyond per-Element bounds visibility, render culling, and per-LOD ink tiling.

### Polish

- [ ] Documentation and test polish.
