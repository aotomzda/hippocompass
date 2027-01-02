# Architecture

Current architecture of the native Blood host (`src/*.blood`) on the `blood` branch, built on Blood's `pkg/ui` and `pkg/ui/app` with embedded pure-Blood PsychoScript (`vendor/psychoscript/`, MIT, `caps: []`, zero FFI). Rationale and trade-offs live in `.agents/notes/implemented/architecture/`.

## Ownership boundaries

Hippocompass is a thin, generic microkernel host for a 2D world-space workspace. Users customize or replace workspace behavior in PsychoScript without recompiling the host; no proof- or app-specific logic lives in `src/*.blood`.

- **`Viewport` (`src/viewport.blood`):** owns runtime surface size in logical points only (never persisted) and the canonical `ViewTransform` (`world <-> viewport`, exact inverse, `LayerTransform`, `visible_world_rect`).
- **`CameraController` (`src/camera.blood`):** owns local/world `Camera` pose (`center`, `center_f64`, `log_zoom_f64` / `zoom` clamped to `1e-6..=1e6`), optional nested `CameraAnchor` (`auto_rebase` with hysteresis across `[0.25, 4.0]`), editor policy commands, incremental pan drag state, and atomic persistence (`state/workspace-view.json`, schema v2 with v1 migration).
- **`World` (`src/world.blood`), `SpaceTree` / `WorldRecord` (`src/space.blood`), `RootScene` (`src/scene.blood`), and `SpatialIndex` (`src/spatial.blood`):** `World` identifies the active world; `SpaceTree` manages sparse power-of-2 (`2^20`) telescoping `SpaceFrame` tiers (removing the `[1e-6, 1e6]` ceiling via lazy child/parent frames, cached `< 36 px` `FrameImpostor` proxies, and `MAX_SPACE_LRU_CACHES = 16` LRU cache eviction) and nested `WorldPortal` child-world references; `HostState.worlds` parks dormant `WorldRecord`s for zero-clone hot-swap (`create_world`, `switch_world`, `enter_portal_at`, `exit_portal`, hysteresis-guarded `auto_portal_rebase`). `RootScene` owns the always-present 7-kind node tree (`RootScene`, `Camera`, `Background`, `Grid`, `Content`, `Controller`, `Element`), uses `key_to_id` as the single key-uniqueness index (no duplicate `keys` set), optional per-node `CoordinateFrame` (`offset`, uniform positive `scale`) with step-by-step LCA conversion (`convert_point_between_frames` / `relative_frame_transform`, `frame_breadcrumbs`, `frame_child_at`), explicit four-state `LifecycleState` (`Active`, `KeepAlive`, `Hidden`, `Suspended`), pre-order `render_nodes()`, and an unbounded dynamic `f64` power-of-4 `SpatialIndex` (`Rectd`, `Map<i32, SpatialLevel>`, levels `-20..=20`) for O(visible) element/hit queries.
- **`WorkspaceStore` (`src/workspace_store.blood`):** versioned atomic JSON store (`state/workspace.json`, schema v1) encoded as compact single-line JSON from borrowed live slices (`encode_live_workspace_json` / `WorkspaceStore.save_encoded`, debounced in `main.blood` via `flush_workspace_debounced` with `WORKSPACE_SAVE_DEBOUNCE_MS = 1500`) persisting completed ink strokes + pen defaults (`widthMode`), host-owned placed `Element` nodes, `ScriptUnit` bounds/lifecycle flags/hot-state snapshots, `workspaceApps` (with per-app hot states kept separate from `scenes[]`), `sharedResources`, `shapes`, `archivedSketches`, and optional additive `spaceFrames`, `portals`, and secondary `worlds` manifest (saving secondary worlds under `state/worlds/world-<id>.json` and keeping root `state/workspace.json` intact when saved from inside a secondary world) while preserving the Day-0 blank workspace invariant.
- **`ToolLayer` (`src/tools.blood`):** host-owned controller above the scene (not a scene node) owning built-in native tools (`navigation`, `middle-pan`, `hold-menu`), scripted tools, `EditorSession` (`active_tool`, `selected_node`, `focused_node`, `capture`), `CommandRegistry`, `SlotRegistry`, and the world-anchored hold-left placeholder menu (`editor.menu`).
- **Input pipeline (`src/input.blood`, `src/bindings.blood`):** Layer-1 `PointerGestureRecognizer` owns raw screen-space pointer disambiguation (`Raw` vs. `Managed` lanes, `LONG_PRESS_CLICK_SLOP = 6.0` logical px, immediate `pointer.move`); `InputStateMachine` owns `Map`-backed contexts, leader sequences, context guards, and capture; `KeymapState` parses `input.keymap`, translates legacy `input.bindings`, and maintains a pre-indexed `KeymapIndex` (`by_trigger`, pre-parsed `WhenAtom` guards, `has_pointer_move`).
- **`HostState` (`src/host.blood`):** Layer-2 coordinator wiring `Viewport`, `CameraController`, `RootScene`, `ToolLayer`, `DrawingDocument`, `ShapeDocument`, `SketchArchive`, `WorkspaceBus`, `OpenCodeBridgeState` (pure `Discard`, zero FDs), `HistorySession` (`UndoTree<HistoryBatch>`), `OverlayRegistry`, `ConfigStore`, render caches, unified `units: Vec<ScriptUnit>` (shared across `--tool`, `--extensions`, `config.json` `extensions`, `scene.nodes`, and `WorkspaceApp`), thin `ExtensionsPipeline`, `ConfigExtensionsPipeline`, and config-driven `SceneNodesPipeline`. Dispatches pointer behavior strictly on resolved `PointerAction`s.
- **Ink (`src/drawing.blood`):** `DrawingDocument` stores raw world-space stroke samples (`points` + `f64` `points_f64`), style, `PenWidthMode` (`World` vs. capture-time `Screen`), and selected stroke; persisted in schema-v1 `state/workspace.json` (`PersistedInk`). Reversible `InkOp` deltas feed the unified system-wide undo tree (`src/history.blood`). Hit-testing uses `DrawingDocument.hit_test_d` / `SpatialIndex` (`Rectd`, `f64`), export uses `DrawingDocument.to_svg`, and derived geometry uses `ActiveStrokeFilter`, `InkPrimCache.base_entries`, adaptive Stage-1 smoothing, and scale-relative C1-smooth streaming simplification (`InkRelLod`: `Full`/`Mid`/`Low`).
- **Unified undo tree (`src/history.blood`):** generic domain-agnostic `UndoTree<T>` (bounded at `MAX_HISTORY_NODES = 1024`, non-destructive branching, `active_child`, `source_id` provenance, `merge_key` coalescing, `LCA` `goto`, `drop`, `cherryPick`, `rebase`) driving `HistoryBatch` / `HistoryOp` (`Ink`, `Scene`, `Shape`, `Plugin`) with one symmetric 3-function contract (`forward`, `backward`, `reapply`).
- **View & entry point (`src/view.blood`, `src/main.blood`):** `main.blood` drives `ui.app.Runner` with declarative `PollTick` (200 ms watch cadence) and `FrameTick` (node-VM timer wake). `host_draw` renders `RootScene` in tree order followed by non-interactive overlays and topmost UI.

## Module map (`src/*.blood`)

| Module | Responsibility |
| --- | --- |
| `main.blood` | Desktop `ui.app.Runner` loop, `PollTick`/`FrameTick` arming, `HIPPOCOMPASS_SEED_STROKES`, `draw_diag` timing |
| `host.blood` | `HostState`, Layer-2 `dispatch_pointer_action`, command execution, `sync_caches` / `sync_active_ink_if_unmonitored`, watch/frame polling |
| `view.blood` | `host_draw`, `host_on`, `InkPrimCache` (intrinsic scale-octave `ScaleOctave`/`ScaleTile` `[0, 256]` pyramid + lazy `Full`/`Mid`/`Low` tiers + O(1) sub-pixel cull + `sync_superzoom` `f64` clipper + `world_ink_transform_scaled` + `sync_active_only`), `GridPrimCache` (`View.begin_memo`), `RenderPlanCache`, `draw_script_svg` (cropped + lifted `<text>`) |
| `svg_cache.blood` | Pure-Blood `pkg/svg` zoom-bucketed LRU `SvgTextureCache` (mip fallback, deep-zoom `SvgCropRect`, `<text>` lift, pure-`host_draw` upload/release queues, headless mock sink) |
| `viewport.blood` | `Rect`, `Viewport`, `LayerTransform`, canonical `ViewTransform` |
| `camera.blood` | `Camera`, `CameraAnchor`, `CameraController` (`auto_rebase`, `rebase_to_frame`, `fit_bounds_d`, `world_view_transform`), `ViewState` JSON v2 atomic persistence (migrating v1) |
| `input.blood` | Native wheel/magnify math, `InputStateMachine`, `LeaderState`, Layer-1 `PointerGestureRecognizer` & `PointerAction` |
| `bindings.blood` | `Keymap` / `KeymapEntry` (`trigger`, `when`, `command`, `args`, optional `lane`), `KeymapState`, legacy `input.bindings` translation |
| `tools.blood` | `ToolLayer`, `EditorSession`, `CommandRegistry` (`CommandShape`, `PointerLane`, declarative `State` transforms + `reload()`), `SlotRegistry` (`Upsert`/`Patch`/`Hide` transforms + `reload()`), world-anchored `MenuState` |
| `scene.blood` / `world.blood` / `spatial.blood` / `space.blood` | `World`, `Vec2d`, `Rectd`, `SpaceTree`/`SpaceFrame`/`FrameImpostor`/`WorldPortal`/`WorldRecord` (telescoping `2^20` infinite zoom, LRU cache eviction, nested portal worlds), `RootScene` 7-kind node tree, `LifecycleState`, `Background`/`Grid` controllers, selection probes, pre-order `render_nodes`, unbounded dynamic `f64` power-of-4 `SpatialIndex` |
| `selection.blood` | Spatial-index-backed bounds-based `Element` click hit-testing and selection outline eligibility |
| `grid.blood` | Unbounded logarithmic `f64` world-aligned `GridGeometry` (`octave`, `minor_alpha` fade) and `GridCache` |
| `history.blood` | Generic `UndoTree<T>` engine, `HistoryOp` (`Ink`/`Scene`/`Shape`/`Plugin`), `HistoryBatch`, `HistorySession` (transactions, coalescing, `drop`/`cherryPick`/`rebase`, listeners) |
| `drawing.blood` | `DrawingDocument`, `f64` `points_f64`, `PenWidthMode`, adaptive Stage-1 streamline filter, Stage-2 midpoint Bézier, prefix-stable `simplify_centerline_streaming_d` + C1 `smooth_polyline_centerline`, `InkRelLod` & scale-octave helpers, `ActiveStrokeFilter`, reversible `InkOp`, `hit_test_d`, `to_svg` export |
| `overlays.blood` | Generation-tagged screen-space `OverlayRegistry` (`editor.overlays`, `Open`/`Patch` transforms + `reload()`) |
| `content.blood` / `extensions.blood` | Unified `ScriptUnit` runtime (`UnitOrigin`: `Tool`, `Extension`, `ConfigExtension`, `SceneNode`, `WorkspaceApp`) with reload generation transactions, thin `--extensions` (`ExtensionsPipeline`), `config.json` `extensions` (`ConfigExtensionsPipeline`, plain `Discard` queue/status/backoff), sibling linear `GithubFetchRuntime` (4-slot `std.sys.IoChild` async clones), and `scene.nodes` (`SceneNodesPipeline`) source reconcilers |
| `node_runtime.blood` / `script_bridge.blood` | Per-scripted-Element node VMs, virtual-clock pause/wake, `@app/*` and `@rune/ui` host bridge |
| `config.blood` / `paths.blood` / `workspace_store.blood` | `ConfigStore` (cached encoded JSON, 200 ms polling), CLI/env `Paths` (including opt-in `--opencode`), and atomic schema-v1 `state/workspace.json` persistence (ink, elements, `ScriptUnit` hot states, `workspaceApps`, `sharedResources`, `shapes`, `archivedSketches`) |
| `workspace_bus.blood` / `playground.blood` / `shapes.blood` | Godot-inspired `WorkspaceBus` (Event Bus pub/sub with `wake_on_event` hibernation wake + Shared Resources), isolated `state/playground/<draft>/` validate-before-publish staging (`state/apps/<id>/`), and Hex-plus premade shapes (`Rect`/`Ellipse`/`Line`/`Arrow`/`Text`), `SketchArchive`, and text-native semantic sketch bundles |
| `opencode.blood` | Opt-in loopback-only local OpenCode v2.7.0 client (managed custom `opencode serve` with isolated `hippocompass` agent system prompt, denied built-in coding tools, and `full_codemode: true`, plus `service.json` attach fallback; strict free Go-model allowlist: `opencode-go/beam-contributor`, `opencode-go/iceman-contributor-free`), bearer-authenticated localhost MCP server (28 tools: 7 pinned incl. BM25 `tool_search` + `tool_call`, 21 deferred control/camera/node/workspace/diagnostics tools), and linear `OpenCodeRuntime` owning all `std.os.Fd`/`std.sys.IoChild` handles in `main.blood` |
| `draw_diag.blood` | Zero-work-when-disabled `HIPPOCOMPASS_DRAW_LOG` monitor |

## Empty workspace invariant

With no `--tool`, no `--extensions`, no `config.json` `extensions`, no `scene.nodes`, and no `--opencode` configured:

- `RootScene` contains only native `Camera`, `Background`, and `Grid` nodes.
- The rendered view emits `editor.viewport` containing `editor.background` and `editor.grid`—no `Content`/`Element`, no script VM, no panels/toolbars/overlays, and no open `editor.menu`.
- Native wheel zoom/pan, middle-button drag pan, primary-button freehand ink (`editor.ink` mounted only while ink exists), click selection, and hold-left menu (`editor.menu` mounted only while open) all work in the empty workspace.

## Layered input and pointer pipeline

Raw pointer input is strictly isolated from world/tool execution:

1. **Layer 1 — `PointerGestureRecognizer` (`src/input.blood`):** operates strictly in logical viewport pixels with zero access to `ViewTransform`, camera, scene, or drawing.
   - **`Raw` lane (`RawDragging`):** entered immediately on `on_down` (0 px slop, 0 ms delay, no hold timer) when the resolved `<button>.drag` rule or command declares `PointerLane.Raw`, **or** when `<button>.drag` is bound with no competing `<button>.click`/`<button>.hold` (e.g. default `middle.drag = camera.pan`).
   - **`Managed` lane (`Pending` → `Click` | `Hold` | `Dragging`):** used when click or hold competes on the pressed button (e.g. default `primary`). Buffers up to `MAX_PENDING_SAMPLES = 32` sub-slop points and replays them on `DragBegin`/`DragSingle` once `hypot(dx, dy) > LONG_PRESS_CLICK_SLOP` (`6.0` logical px).
   - **Immediate unpressed raw movement (`RawMove`):** while `Idle`, if `"pointer.move"` resolves in the active keymap/context, `on_move` immediately emits `PointerAction.RawMove { prev_screen, current_screen, dx, dy }` on the next `PointerMove` without requiring a press; otherwise `on_move` only updates `last_hover` and returns `.None`.
2. **Layer 2 — `HostState` (`src/host.blood`):** feeds raw events to `state.pointer` and dispatches exclusively through `dispatch_pointer_action` (`Click`, `Hold`, `RawMove`, `DragBegin`, `DragMove`, `DragEnd`, `DragSingle`). `ActiveDrag` (`Draw`, `DrawShape`, `SelectRegion`, `MoveStroke`, `MoveShape`, `Erase`, `Pan`, `Script`) exists only between `DragBegin` and `DragEnd`; no speculative 1-point strokes or per-tool slop checks exist in Layer 2.
3. **Unified keymap & commands:** `InputStateMachine` evaluates `when` context guards (`canvas`, `overlay`, `selection`, `inkSelection`, `text`, `global`, plus script-owned dynamic contexts), multi-step leader sequences (with `escape`/`blur`/timeout cancellation), and `CommandRegistry` dispatch (`camera.*`, `world.*`, `ink.*`, `history.*`, `selection.select`, `menu.open`, and script-registered commands; default `ctrl+z`/`ctrl+shift+z` route to `history.undo`/`history.redo`, with `ink.undo`/`ink.redo` delegating).

## Viewport and camera service

### State, viewport, and canonical transform

- `Camera` stores `{ center: Vec2, center_f64: Option<Vec2d>, zoom: f32, log_zoom_f64: Option<f64> }` with `zoom` clamped to `[1e-6, 1e6]` (`log_zoom = ln(zoom)`). `ViewTransform` also carries `center_f64` and `zoom_f64` for full double-precision pan/zoom/projection far from world origin.
- `ViewTransform` (`src/viewport.blood`) is the single authoritative mapping (computed in `f64` camera-relative coordinates before casting to `f32`):
  - `world_to_viewport(w) = (w - center) * zoom + viewport_size * 0.5`
  - `viewport_to_world(s) = (s - viewport_size * 0.5) / zoom + center`
  - `layer_transform()` produces camera-relative `{ scale: zoom, offset, camera_center, viewport_half, camera_relative: true }`.

### Editor policy commands and input conventions

- **Wheel (`src/input.blood`):** touch/precise scroll, Shift/Alt, or horizontal-dominant deltas pan via `camera.pan_by_screen_delta`; discrete vertical wheel zooms at the cursor via exact `f64` additive log-zoom (`wheel_zoom_log_delta(dy) = dy / 200`, clamped per-event) with zero cumulative drift across thousands of wheel clicks.
- **Middle-button drag pan:** bound by default (`middle.drag -> camera.pan`), enters the Layer-1 `Raw` lane automatically (no competing middle click/hold), composes incrementally with concurrent wheel zoom/pan via `CameraController.drag_to`, defers persistence while dragging, and restores `start_center` on cancel.
- **Hold-left menu (`src/tools.blood`):** opens on a stationary primary hold (`LONG_PRESS_DELAY_MS = 350` ms within `6.0` px slop) when `hold-menu` is active. Geometry is world-anchored (`190×84` pt at open zoom, `+12` pt offset, `8` pt viewport margin clamp) and projected via `MenuState.screen_layout(vt)`. Outside primary press closes it passively.

### Persistence

- `state/workspace-view.json` (schema version `2`: `center`, `zoom`, optional `anchor_key`; transparently migrates v1), `state/workspace.json` (schema version `1`: ink strokes + pen defaults, host-owned placed `Element` nodes, `ScriptUnit` entries with bounds/lifecycle flags/`saveHotState` snapshots, `workspaceApps` with hot states, `sharedResources`, `shapes`, and `archivedSketches`), and `config.json` persist on disk via atomic replacement.
- Day-0 empty workspace invariant: when `state/workspace.json` is absent, startup creates zero VMs, zero strokes, and zero placed elements, and writes no `workspace.json` until the workspace is mutated or `workspace.save` is invoked.
- `HIPPOCOMPASS_SEED_STROKES` bypasses both `ViewStore` and `WorkspaceStore` for reproducible perf probes.
- Viewport size, selection, overlays, and render caches remain strictly session-only in memory.

## Rendering, ink pipeline, and caches

`host_draw` (`src/view.blood`) renders in deterministic order inside `editor.viewport`:

1. `RootScene.render_nodes()` in pre-order (`Background`, `Grid`, `Content` error cards, and `Element`s gated by `ElementScreenLod` projected screen size with hysteresis: `Culled < 2 px`, `Proxy < 16 px`, `Summary < 36 px`, `Full >= 36 px` using enclosing `subtree_bounds` / `subtree_end`).
2. `editor.ink` (omitted when empty): `editor.ink.completed` (intrinsic `ScaleOctave` hash-keyed `[0, 256]` tiles with lazy `Full`/`Mid`/`Low` tiers, O(1) sub-pixel culling `< 1.5 px`, culled in `f64` against `visible_world_bounds_f64(0.0)`, each wrapped in `View.begin_memo` with `world_ink_transform_scaled`), optional `editor.ink.superzoom` (viewport-clipped `f64` path for `rel_zoom > 16.0` coarse strokes with Euclidean thick-stroke cover/tangent guards), and `editor.ink.active` (native-octave `Full` LOD wrapped in `View.begin_memo` keyed by `active_prims_rev`), all transformed in O(1) across pan/zoom/resize via `Style.scale`.
3. `editor.selection` (non-interactive outline for selected `Element` or selected ink stroke).
4. `editor.overlays` (screen-space script overlays from `OverlayRegistry`, sorted by `z_order`).
5. `editor.menu` (topmost host placeholder menu when open).

Key performance invariants:

- **Ink smoothing & scale-octave C1 streaming pyramid (`src/drawing.blood`):** `f64` adaptive Stage-1 exponential streamline filter (`STREAMLINE_ALPHA = 0.45` ramping smoothly to `STREAMLINE_ALPHA_FAST = 0.95` across `2..10` capture px, exact endpoints, capture-pixel-normalized micro-move cap, sharp-corner preservation, quantization-step midpoint pre-averaging) → Stage-2 midpoint quadratic Bézier → intrinsic scale-octave bucketing `k = -floor(log2(capture_zoom))` (`tile_world_size = 256 * 2^k`) with lazy relative-LOD tiers (`InkRelLod`: `Full >= 0.5` at `tol = 0.0`, `Mid >= 0.125` at `tol = 0.35 * 2^k`, `Low < 0.125` at `tol = 2.0 * 2^k`) using `simplify_centerline_streaming_d` (`MAX_STREAM_SIMPLIFY_SPAN = 32`) + C1 `smooth_polyline_centerline`. Active strokes always render in O(1) at their native octave (`Full` LOD) and match completed primitives on release.
- **Active-ink fast path (`src/host.blood`, `src/view.blood`):** during `ActiveDrag.Draw`, `sync_active_ink_if_unmonitored` calls `InkPrimCache.sync_active_only` (skipping `render_plan_cache`, `grid_cache`, `grid_prim_cache`, `base_entries`, and completed LOD checks), and `draw_grid_node` memoizes grid canvas emission via `View.begin_memo("grid", grid_prim_cache.rev)`.
- **Diagnostics:** opt-in `HIPPOCOMPASS_DRAW_LOG` (`src/draw_diag.blood`) is zero-work when disabled; see [docs/development.md](../guides/development.md#drawing-performance-diagnostics-opt-in).

## Local config files

`ConfigStore` (`src/config.blood`) polls `config.json` (or `HIPPOCOMPASS_CONFIG`) on the 200 ms watch cadence using stat-first metadata gating on real POSIX filesystems and caches its encoded JSON string; source directory polling (`fingerprint_source_dir` in `src/content.blood`) uses compact FNV-1a `"v2:<count>:<hex>"` hashes and scans files only on change. All keys outside `input`, `scene`, `extensions`, and opt-in `opencode.enabled` are opaque to the host and delivered verbatim to script VMs via `@app/config`.

### Reserved `scene.nodes` configuration

The host interprets `scene.nodes` (`src/extensions.blood`) as an optional array of `{ id, script, enabled?, props? }` entries declaring PsychoScript `Content` nodes mounted directly under `RootScene` with stable keys `editor.scene.<id>`:

- Relative `script` paths resolve against the directory of `config.json` (rejecting `..` traversal and NUL bytes); omitted `enabled` defaults to `true`; optional `props` are passed to `exports.enter(props)` and trigger transactional reload on change.
- Empty or omitted `scene.nodes` mounts nothing (zero filesystem scans). Invalid `scene.nodes` sections are rejected wholesale, preserving the last accepted specs with one bounded diagnostic per distinct invalid snapshot.
- `CommandRegistry` (`fallback: true` / `priority`), `SlotRegistry` (`Upsert`/`Patch`/`Hide`), and `OverlayRegistry` (`Open`/`Patch`) resolve deterministically from pure-Blood `State` transforms on `reload()`, so command fallback/override precedence and cross-plugin patches are independent of startup or hot-reload order.

### Reserved `input.bindings` exception

The host interprets only the top-level `input` section (`src/bindings.blood`):

- **`input.keymap`** (preferred): array of `{ trigger, when?, command, args?, lane? }` rules plus optional `leaderTimeoutMs` (default `600`). Optional `lane` accepts `"raw"` or `"managed"`. Triggers support mouse (`primary|secondary|middle` + `.click|.drag|.hold`), `"pointer.move"`, `"wheel"` (with modifiers), and keyboard chords/leader sequences.
- **`input.bindings`** (legacy compatibility): translated into unified `Keymap` entries when `input.keymap` is absent (`primary|secondary|middle` with `click: "select"|"none"` and `drag: "draw"|"none"`).
- Invalid `input.keymap` or `input.bindings` sections are rejected wholesale, preserving the last accepted keymap with one bounded diagnostic per distinct invalid snapshot.
