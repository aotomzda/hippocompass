# Scripting and host boundary

Contract between the native Blood host (`src/*.blood`) and embedded pure-Blood PsychoScript VMs (`vendor/psychoscript/`, MIT, `caps: []`, zero FFI). Detailed architecture lives in [docs/architecture.md](architecture.md); rationale lives in `.agents/notes/implemented/architecture/`.

## Host/script boundary

- **Explicit mounting only:** by default (`Paths.tool == None`, `Paths.extensions == None`, and omitted/empty `scene.nodes`), no script VM exists and no script directory is scanned.
  - `--tool DIR` / `HIPPOCOMPASS_TOOL=DIR`: mounts one `Content` node (`UnitOrigin.Tool` in `src/content.blood`).
  - `--extensions DIR` / `HIPPOCOMPASS_EXTENSIONS=DIR`: reconciles immediate non-dot/non-underscore subdirectories in sorted order as independent `Content` nodes (`UnitOrigin.Extension`) with isolated VMs (`ExtensionsPipeline` in `src/extensions.blood`). Reference extensions live in `scripts/extensions/{agent-studio,composer,extensions-manager,hold-menu,ink-editor,leader-hud,undo-tree}` (template: `scripts/extensions/_template/`, skipped automatically during directory scans).
  - `extensions` in `config.json`: declaratively reconciles `{ id, source?: "local"|"github", path?, repo?, ref?, enabled?, props?, bounds?, keepAlive?, hidden?, suspended?, hibernateMs? }` entries as `UnitOrigin.ConfigExtension` (`editor.cfgext.<id>`) via plain `ConfigExtensionsPipeline` and sibling linear `GithubFetchRuntime` (4-slot non-blocking `std.sys.IoChild` runner in `src/main.blood`). Cached GitHub entries mount immediately; missing ones clone asynchronously with single-flight dedup, hardened non-interactive `git` flags (`core.symlinks=false`, `submodule.recurse=false`, `core.hooksPath=/dev/null`, `protocol.https`-only, minimal env), `--depth 1 --no-tags --single-branch` (or 4-stage commit SHA fetch/checkout), unique `.tmp-*` staging + orphan sweep, `.hippocompass-ready` verification before atomic rename, `10 s` -> `30 s` -> `60 s` -> `120 s` exponential backoff, cancellation on disable/remove/exit, and studio-only `extensions.retry` + `config.extensionStatus()`.
  - `scene.nodes` in `config.json`: declaratively reconciles `{ id, script, enabled?, props?, bounds?, keepAlive?, hidden?, suspended?, hibernateMs? }` entries as independent `Content` nodes (`UnitOrigin.SceneNode`, `editor.scene.<id>`) with isolated VMs (`SceneNodesPipeline` in `src/extensions.blood`), passing `props` into `exports.enter(props)` and hot-reloading on source, `props`, or lifecycle edits. Reference nodes: `scripts/nodes/menu-button/init.js` (top-left round hamburger button using `ui.morphPanel` + direct-fold `ui.morphIcon` to morph non-modally into the menu panel with workspace, view, history, ink, and `menu.main` slot actions; registers `menu.toggle` with `{ fallback: true }`) and `scripts/nodes/help-button/init.js` (bottom-right round `?` button toggling a concise Quick Help shortcut card; registers `help.toggle` with `{ fallback: true }`).
- **Snapshot loading:** each unit loads `init.js` (or `init.ts`) and recursive regular-file `.js`/`.ts`/`.jsx`/`.tsx`/`.json`/`.svg` sources from its directory (symlinks and special files are skipped; `caps: []`). Keep `config.json` outside script directories so config edits do not trigger source reloads.
- **Sandbox:** `vendor/psychoscript/` runs with `caps: []` and zero FFI. Scripts receive `@rune/ui` plus only the `@app/*` modules granted to their VM scope. No filesystem, network, or process capability is granted; studio-only `@app/agent`, `@app/shapes`, `@app/workspace.removeApp`, `@app/config.extensionStatus()`, and privileged commands (`extensions.{add,remove,toggle,retry}`, `shape.delete`, `shape.clearRegion`, `sketch.archive`, `sketch.restore`, `ink.delete`, `ink.clear`, `history.clear`) are granted only to `Tool`/`Extension`/`SceneNode`/local `ConfigExtension` VMs and denied fail-closed inside published `WorkspaceApp`, GitHub `ConfigExtension`, and `NodeVm` VMs.

## Native wheel default

Wheel policy is native Blood in `src/input.blood`:

- `WHEEL_ZOOM_POINTS_PER_UNIT = 200.0`, `WHEEL_ZOOM_FACTOR_MIN = 0.05`, `WHEEL_ZOOM_FACTOR_MAX = 20.0`.
- `wheel_zoom_factor(dy)`: `exp(dy / 200)` clamped to `[0.05, 20.0]`; zero or non-finite deltas yield `1.0`. Opposite equal deltas are exact reciprocals.
- `apply_wheel_default`: ignores `cancelled` or zero deltas; pans via `camera.pan_by_screen_delta` for touch/precise scroll, Shift/Alt, or horizontal-dominant deltas (`|dx| > |dy|`); otherwise zooms at the cursor via `camera.zoom_at_screen` (zoom clamped to `[1e-6, 1e6]`).

## Direct input hooks

Retired in microkernel Phase 4 (`src/input_hooks.blood` and `--hooks`/`HIPPOCOMPASS_HOOKS` were removed; see [extensible microkernel Phase 4](../../.agents/notes/implemented/architecture/2026-12-26-extensible-microkernel-phase-4.md)). Input customization now uses `input.keymap` + `@app/commands` + `@app/input` context guards and opt-in `--extensions`.

## Rendering UI from scripts (common pitfalls)

- **`Content` nodes do not render a top-level `exports.render(view)`:** the host renders only `.Element` nodes (`@app/nodes.attachElement`) and screen-space overlays (`@app/overlays.open`), plus an error card when a content unit fails to load. To display UI on screen, a content or extension unit **must** either:
  - **Screen-space HUD / panel / menu:** call `@app/overlays.open(id, { anchorX, anchorY, modal, blocksInput, zOrder, surface })` (and call `overlays.open` / `overlays.update` again whenever state changes; see `scripts/extensions/leader-hud/init.js`, `scripts/extensions/hold-menu/init.js`, `scripts/nodes/menu-button/init.js`, and `scripts/nodes/help-button/init.js`). Unpinned `ui.box` nodes inside flex containers (`row`/`col`/`stack`/`scroll`) participate in native flow layout (and `role: "button"` boxes center their label/glyph with `color` and `size`), allowing viewport-corner anchoring across window resizes. Set `mouseFilter: "stop"` on non-modal floating panels so dead background inside the panel absorbs pointer events without leaking ink strokes, and `mouseFilter: "ignore"` on decorative labels/hints.
  - **World-space canvas element:** attach an `Element` via `@app/nodes.attachElement(parentId, "renderExportName", props, { bounds: { x, y, width, height } })` and update it via `nodes.setElement` (see `scripts/proof/init.js`).
- **Semantic theme tokens, typography, styling, & widget focus:** `@rune/ui` color props (`fill`, `hoverBg`, `pressedBg`, `border`, `hoverBorder`, `pressedBorder`, `color`, `hoverColor`, `pressedColor`, and 2-stop `gradient: { from, to, vertical?, rimAlpha? }`) accept either hex literals or `"$..."` semantic tokens (`$bg`, `$surface`, `$surface.sunken`, `$surface.base`, `$surface.raised`, `$surface.overlay`, `$surface.selected`, `$surface.hover`, `$surface.pressed`, `$border`, `$text`, `$muted`, `$subtle`, `$accent`, `$link`, `$ok`, `$warn`, `$danger`) resolved at draw time from the active theme without VM re-entry. `ui.text` supports `size`, `face`/`weight` (`"regular" | "medium" | "semibold" | "bold" | "mono" | "light" | "tabular"`), `align`/`textAlign`, and `lineHeight`. Containers also support `shadow` (`{ blur?, dy?, alpha? }` or flat `shadowBlur`/`shadowDy`/`shadowAlpha`), per-corner `radii`, and opt-in motion (`animate`, `fadeEnter`, `fadeExit`). Unpinned `ui.input` and `ui.canvas` inside flex/grid containers respect flow layout (`in_flow && !has_pin`). Interactive nodes support `focusMode: "auto" | "all" | "click" | "none"` (`Tab`/`Shift+Tab` wrap-around traversal, `Enter`/`Space` activation on focused controls, `Escape`/outside-click blur, `$accent` `2.0` pt focus ring); the reserved `"text"` context stays `"true"` **only** when a `ui.input` is focused.
- **String export names vs. JS callbacks:** all `@app/*` calls cross a JSON bridge (`__hc`). `@app/commands.register(id, handlerExportName, opts)`, `@app/tools.register(name, handlerExportName)`, `@app/input.onLeaderChange(handlerExportName)`, and `@app/signals.connect(...)` require a **string export name** that is exported on `module.exports`—passing a JS function reference drops the field during JSON serialization and fails registration. By contrast, `onPress` inside `@rune/ui` `ui.box(...)` and `onChange`/`onSubmit` inside `ui.input(...)` *are* JS function callbacks (the `@rune/ui` shim registers action IDs for them).
- **`input.keymap` lives in `config.json`:** registering a command via `@app/commands.register` makes the command ID available, but triggers (`primary.drag`, `pointer.move`, key chords) only fire when bound in `config.json`'s `input.keymap` (with matching `when` context guards).
- **`pointer.move` vs. `lane: "raw" | "managed"`:** `"pointer.move"` is an unpressed `Idle` hover stream that always fires immediately whenever it resolves in `input.keymap` + context (no slop). `lane: "raw"` vs. `"managed"` governs **button `.drag` triggers** (e.g. `primary.drag` coexisting with `primary.click`/`primary.hold`: `"raw"` enters `RawDragging` at 0 px slop with no hold timer; `"managed"` waits for `6.0` px `LONG_PRESS_CLICK_SLOP` and replays up to 32 buffered sub-slop samples).

## Capability matrix

| Module | Content / Extension VM | Scripted-Element Node VM | Summary |
| --- | :---: | :---: | --- |
| `@rune/ui` | Yes | Yes | Retained UI primitives (`box` including `role: "button"`, `row`, `col`, `stack`, `scroll`, `grid`, `split`, `text` with `size`/`face`/`align`/`lineHeight`, flow-aware `input`, `svg` inline markup or bundled `.svg` `asset` with zoom-bucketed raster cache + deep-zoom crop + `<text>` lift, flow-aware/interactive `canvas` + `line`/`quad`/`cubic`/`arc`/`ring`/`tri`/`canvasPath` (`d` via `svg.parse_path_d`) with `dashPeriod`/`dashDuty`/`s0`/`s1`/`drift` and `onPointer`/`onDrag`, capped at `512` children / `2048` canvas prims; `minW`/`maxW`/`minH`/`maxH`, `mouseFilter`, `focusMode`, `gradient`, `shadow`, `radii`, `hoverBorder`/`pressedBorder`/`hoverColor`/`pressedColor`, `rotation`/`scale`/`anchorX`/`anchorY`/`springSize`/`animate`/`fadeEnter`/`fadeExit`, reusable `morphIcon`/`morphPanel` presets, and `"$..."` theme tokens) and native `ui.kit` controls (`kitButton`, `switch`, `checkbox`, `radioGroup`, `slider`, `segments`, `tabs`, `select`, `progress`, `meter`, `spinner`, `badge`, `callout`, `divider`, `card`, `accordion`, plus screen-space `dialog`, `drawer`, `popover`) |
| `@app/camera` | Yes | Yes | `get()` (includes additive `anchorNodeId`, `anchorKey`, `localCenterX/Y`, `localZoom`, `breadcrumbs`, `landmarks`), `panBy`, `zoomAt`, `focusBounds`, `focusPoint`, `reset`, `zoomToFit`, `zoomToSelection`, `jumpToParent`, `jumpToRoot`, `enterFrame(target, opts?)`, `viewportChanged` signal (fires on viewport resize and camera pose/anchor changes) |
| `@app/config` | Yes | Yes | `get()` (full raw valid `config.json`), studio-only `extensionStatus()` (session-only async fetch states), and `changed` signal |
| `@app/nodes` | Yes (owned + controllers) | Subtree only | Scene snapshots, `Background`/`Grid` controllers (content only), `Element` CRUD, `setFrame(id, frame\|null)`, pause/resume/wake, group queries, `node-event` |
| `@app/signals` | Yes (owned Elements) | Subtree only | Runtime-only generation-tagged plain-JSON signal declarations, connections, and FIFO queued deliveries |
| `@app/tools` | Yes | No | `register(name, handlerExportName?)`, `session()`, `selectNode(id\|null)`, `focusNode(id\|null)` |
| `@app/commands` | Yes | No | `register(id, handlerExportName, { lane?, fallback?, priority? })`, `unregister(id)`, `run(id, args?)`, `list()` (`extensions.{add,remove,toggle,retry}` and destructive shape/sketch/ink/history commands are studio-gated) |
| `@app/slots` | Yes | No | `contribute(entry)`, `patch(slot, id, patch, { priority? })`, `hide(slot, id, { priority? })`, `remove(slot, id)`, `list(slot, { filterWhen? })` |
| `@app/overlays` | Yes | No | `open(id, opts)`, `update(id, surfaceNode)`, `patch(id, patch, { priority? })`, `close(id)`, `list()` — screen-space `editor.overlays` |
| `@app/ink` | Yes | No | `getStyle`/`setStyle` (including `widthMode`: `"world" \| "screen"` and `screenRelative`), `count`, `list`, `exportSvg(padding?)`, `hitTest`, `selected`/`select`, `translateStroke`, `restyleStroke`, `removeStroke`, `undo`/`redo`/`canUndo`/`canRedo` (delegating to `@app/history`), `clear` (plus host command `ink.toggleWidthMode`) |
| `@app/history` | Yes | No | Unified undo tree: `undo`, `redo`, `goto`, `drop`, `cherryPick`, `rebase`, `switchBranch`, `canUndo`, `canRedo`, `begin`/`commit`/`abort`, `record`, `tree`, `onChange`, `clear` |
| `@app/selection` | Yes | No | `get()`, `select(id\|null)`, `focus(id\|null)`, `selectAt(wx, wy)`, `clear()` (owner/visibility-scoped) |
| `@app/clipboard` | Yes | No | Write-only `writeText(text)` (capped at `65_536` UTF-8 bytes; no clipboard read) |
| `@app/input` | Yes (narrow) | No | `setContext`/`clearContext`/`getContext` (reserved host keys protected), `leader()`, `onLeaderChange(handlerExportName)` — never raw global input events |
| `@app/workspace` | Yes (`removeApp` studio-only) | Read/publish only (`listApps`, `focusApp`, `getResource`, `setResource`, `listResources`, `publish`, `topics`) | Godot-inspired inter-app Event Bus (`publish`, `subscribe` with `wakeOnEvent`, `unsubscribe`, `topics`; subscriptions/watchers are Content-VM-only), durable Shared Resources (`getResource`, `setResource`, `watchResource`, `listResources`), and app registry (`listApps`, `focusApp`, studio-only `removeApp`). Available to `WorkspaceApp` VMs |
| `@app/shapes` | Yes (studio-only; denied in `WorkspaceApp`) | No | Premade canvas shapes (`add`, `update`, `remove`, `list`, `select`, `getSelected`), region selection (`setRegion`, `getRegion`, `archiveRegion`), drawing-board tool toggle (`setTool`/`getTool`: `select`/`pen`/`eraser`/`rect`/`panel`/`button`/`ellipse`/`line`/`arrow`/`text`/`region`), text-native semantic sketch bundle (`sketchBundle`), and sketch archive (`listArchives`, `restoreArchive`) |
| `@app/agent` | Yes (studio-only; denied in `WorkspaceApp`) | No | Opt-in local OpenCode bridge (`status`, `models`, `setModel` restricted to free Go allowlist, `prompt` with `includeSketch`/`targetAppId`, `interrupt`, `newSession`, `messages`, `onEvent`) |

## Node and tool capabilities (content only)

### `@app/nodes`

- Plain snapshots: `root()`, `get(id)`, `list()`. `.Content` and `.Element` snapshots include explicit `lifecycleState` (`"active" | "keep_alive" | "hidden" | "suspended"`).
- Host persistence command: `workspace.save` flags an immediate atomic write of `state/workspace.json` (ink, host-owned placed nodes, and `ScriptUnit` hot states).
- Controllers (content/extension VMs only): `attachController(parentId, label?)` under `Background`/`Grid`, `removeController(id)`, `command(id, command, payload)`.
- Elements: `attachElement(parentId, export, props?, options?)`, `setElement(id, payload)`, `setFrame(id, frame | null)` (`{ offsetX, offsetY, scale }` or `null` to clear a local coordinate frame), `removeElement(id)` where `options`/`payload` accept `bounds`, `pause` (`{ mode: "off"|"render"|"full" [default "full"], timeoutMs, manual: "none"|"render"|"full", keepAlive, hibernateMs [default 30000] }`), top-level `keepAlive`/`hibernateMs`/`hidden`/`suspended` shorthands, `groups`, and attach-only `script` (path-confined snapshot module).
- Camera navigation commands: `camera.zoomToFit`, `camera.zoomToSelection`, `camera.enterFrame`, `camera.jumpToParent`, and `camera.jumpToRoot` complement `camera.pan`/`camera.zoom`/`camera.reset`. Opt-in `scripts/extensions/zui-nav/init.js` renders frame breadcrumbs, scale readout, recovery buttons, and clickable off-screen landmarks without breaking the empty-workspace invariant.
- Pause/wake & groups: `pauseElement`, `resumeElement`, `wakeElement`, `pauseGroup`, `resumeGroup`, `wakeGroup`, `nodesInGroup`. Groups are owner-scoped tags only (never VM or inheritance boundaries).
- Scripted-Element node VMs (`src/node_runtime.blood`) run isolated per-node VMs with continuous per-node virtual clocks (`now - origin - accumulated_paused`), lazy boot for off-screen/sub-pixel nodes (unless `keepAlive: true`), default `full` pause off-screen or below `.Full` `ElementScreenLod` (`< 36 px`), optional `saveHotState`/`loadHotState` hibernation (`runtime.hibernated`) unloading idle/suspended VM heaps after `hibernateMs` (immediately on `suspended: true`), and uniform wake/rehydration on approach or pending work/signals.

### `@app/signals`

- Generation-tagged per-node signal ports and connections (`declareSignal`, `connect`, `disconnect`, `emit`, `ports`, `connections`), scoped to owned Elements (content VM) or own subtree (node VM).
- Payloads and returns are plain JSON (never handles); foreign, stale, hidden, or native/`Content`/`Controller` endpoints fail closed. Deliveries are bounded FIFO and automatically cleaned up on Element removal, reload, or unmount.

### `@app/tools`, `@app/commands`, `@app/slots`, and `@app/overlays`

- **`@app/tools`:** registers content-owned scripted tools (e.g. wheel consumers) and exposes `session()`, `selectNode`, and `focusNode`.
- **`@app/commands`:** registers declarative command transforms owned by the unit's generation (`MAX_COMMAND_RUN_DEPTH = 8` bounded re-entrancy). The second argument must be a **string export name** present on `module.exports` (not a function reference). Optional `{ lane: "raw" | "managed", fallback?: boolean, priority?: number }` configures the Layer-1 `PointerLane` (default `"managed"`), fallback precedence (`fallback: true` only populates `id` when no built-in or non-fallback provider exists), and deterministic priority override (default `0`; built-ins remain immutable; equal-priority foreign non-fallback collisions fail closed). Keymap entries in `config.json` may override `"lane"` per rule. When invoked by `"pointer.move"`, the handler receives plain JSON `{ x, y, dx, dy, worldX, worldY }`.
- **`@app/slots`:** contributes menu/UI entries to named slots (e.g. `menu.main`, `menu.hold`) via `Upsert` transforms (`contribute`), plus cross-plugin `patch(slot, id, { label?, when?, order? }, { priority? })` and `hide(slot, id, { priority? })` transforms that survive upstream plugin hot-reloads; `list(slot, { filterWhen: true })` returns currently active contributions.
- **`@app/overlays`:** mounts generation-tagged screen-space surfaces (`anchorX`, `anchorY`, `modal`, `blocksInput`, `zOrder`, optional passive `onOutsidePress` callback invoked on `.Primary` canvas press without consuming input, `surface`) rendered in `editor.overlays`, plus declarative `patch(id, { anchorX?, anchorY?, zOrder?, hidden? }, { priority? })` transforms; `modal` overlays dismiss on `escape` (dropping their `Open` transform so `reload()` does not resurrect them) and sync the built-in `overlay` context.

### `@app/ink`, `@app/selection`, and `@app/input`

- **`@app/ink`:** inspects and edits `DrawingDocument` strokes (hit-test, select, translate, restyle, remove, undo/redo, clear, pen style, SVG export) without exposing raw internal handles.
- **`@app/selection`:** reads/updates `EditorSession` node selection and focus within owner/visibility bounds.
- **`@app/input`:** manages script-owned dynamic context keys (cannot overwrite reserved host keys `canvas`, `overlay`, `selection`, `inkSelection`, `text`, `global` or foreign-owned keys) and exposes read-only leader state (`leader()`, `onLeaderChange`). Raw global input taps remain retired; raw pointer movement is user-keymap-gated via `"pointer.move"` + `@app/commands`.

## Reload generation transactions

All `--tool`, `--extensions`, and `scene.nodes` units share the unified `ScriptUnit` runtime (`src/content.blood`) and reload modified source (or `props`) snapshots transactionally on the 200 ms watch cadence:

- Every unit supports optional `saveHotState`/`loadHotState`, `enter(props?)`, `ready()`, `exit()` (on unmount/disable only), `setTimeout`/`setInterval` timers polled when due, `@app/config.changed`, `@app/camera.viewportChanged`, `@app/signals`, per-Element `node_vms`, and `@app/nodes.events`.
- Each reload allocates a candidate generation and boots a fresh VM against a staged view of host registries.
- On success, the candidate commits atomically, pruning prior-generation owned controllers, Elements, node VMs, signals, tools, and dynamic contexts/leader listeners, and dropping prior-generation transforms on `CommandRegistry`, `SlotRegistry`, and `OverlayRegistry` before calling deterministic `reload()`.
- On load/compile/runtime error, the transaction rolls back cleanly, discarding candidate transforms and preserving the last-good live VM and registries while surfacing a screen-space error card (`editor.content.error`, keyed uniquely for additional failed nodes) for failed initial mounts.
- Unmounting runs cleanup bottom-up, invokes optional `exit` once (never on reload), drops all transforms owned by the unit, and calls `reload()` on affected registries.

### Extension development (hot reload)

When iterating on an extension or `scene.nodes` script while it is mounted:

- Write sources atomically (temp + rename) so the 200 ms scan never sees partial files.
- Keep reloads coherent: the host transactionally swaps the candidate VM and rolls back to the last-good unit on any failure.
- Implement `saveHotState`/`loadHotState` so UI state survives reloads.
- For remote/GitHub extensions, clone into a temp dir and atomically rename into the cache; load only when `init.js` (or `init.ts`) and `.hippocompass-ready` are present.
- Disable an extension (`enabled: false`) or test via `--tool` during heavy refactors, then re-enable.

## Proof contract (`scripts/proof/`)

`scripts/proof/{init.js,card.js}` is a non-hardcoded proof content unit mounted only via `--tool scripts/proof`:

- Creates two scripted card root Elements and 14 plain child Elements (16 Elements, 2 isolated node VMs).
- Exercises **Press proof**, spinning accent tiles, live `config.json` (`proof.label`, `proof.accent`, `proof.spinSeconds`), 100 ms stopwatches (frozen under `full` pause), **Background logic** toggles (`full`/`render`), and cross-card **Sync**/**Stop** via `@app/signals`.
