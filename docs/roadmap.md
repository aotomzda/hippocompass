# Roadmap (Milestones 1–2)

Status of the thin Rune host experiment on `exp/thin-host`. Checked items are implemented and covered by tests/docs; unchecked items are explicitly deferred or next-idea candidates, not commitments. Milestone 1 established the thin host/input/camera foundation; Milestone 2 implemented a scoped subset of the RootScene/node-tree and input/tool target design.

## Milestone 1 — done

- [x] Native shell/window spec (`Hippocompass`, default `960x640`) with clipped full-window viewport.
- [x] Host camera service: state, transforms, zoom-at-cursor, magnify zoom, mouse middle-button hold-drag pan (primary drag reserved for content/interaction; right/secondary, other buttons, and touch/stylus/pen drags do not pan), fit/focus/reset, clamping, immediate transform, plain-file view persistence; continuous-input scope so hook/native camera commands coalesce during input.
- [x] Adaptive world-aligned grid drawn in screen space; camera-independent screen-space background.
- [x] Host-owned `World` runtime record and `WorldSpace` coordinate convention. (M1 introduced the logical `EditorScene` holder; M2 replaced it with the always-present `RootScene`, which references `World` by id and owns the node tree.)
- [x] Native default wheel policy promoted to native Rust as the single authoritative implementation (`input::apply_wheel_default` / `wheel_zoom_factor` in `crates/host/src/input.rs`, dispatched through the input/tool path / `InputPipeline::dispatch_wheel` inside `CameraHandle::with_continuous_input`): plain vertical wheel zooms at cursor with a symmetric exponential factor so equal opposite deltas cancel; touch/precise scroll, Shift/Alt, horizontal-dominant scroll pan; clamps, non-finite sanitization, canonical transform anchoring, persistence.
- [x] Workspace wheel-policy promotion applied per [promotion.md](promotion.md): retired disk-loaded workspace-controller script archived non-live at `scripts/archive/workspace-controller/init.js` with provenance/README (never loaded, mounted, embedded, polled, watched, or used as a fallback); removed `WorkspaceController`/`workspace.rs`, `State.workspace`, `Paths.workspace`, `--workspace`/`HIPPOCOMPASS_WORKSPACE`, controller-only `@app/input`, and the duplicate native fallback.
- [x] Optional direct input hooks (`crates/host/src/input_hooks.rs`): opt-in explicit hooks root via `--hooks DIR`/`--hooks=DIR` or `HIPPOCOMPASS_HOOKS` (default `Paths.hooks = None` means zero hook VMs and no hook directory scanning); hook-unit subdirectories with strict `hook.json` manifest (`schema_version: 1`, id, priority, points `["wheel"]`) and recursive source snapshot; one invisible `with_ui(false)` VM per unit separate from the scene/rendered layers, no render/lifecycle/hot-state contract or error card, capabilities only `@app/camera` and `@app/config` (`@app/input` retired); `handleInput(event)` envelope (`schema`, `point`, monotonic `sequence`, non-decreasing `time_ms`, raw `event`, immutable `context`); ascending priority then id ordering; first truthy/handled stops chain and skips native default, falsy/undefined/`{handled:false}` passes through to native default once when navigation is active, `{handled}` must be boolean; direct `@app/camera` mutation inside continuous input; throw/timeout/invalid result consumes event, skips default and later hooks, keeps mutations, rate-limited per-hook diagnostics (1000 ms event time with suppressed count); source polling/live reload with last-good VM/manifest/state retention, duplicate-id handling, root/unit removal/unreadable handling, idle polls without VM entry; only the `wheel` point is implemented.
- [x] Empty-workspace invariant: no tool means no content VM (M2: default `RootScene` still exists with `Camera`/`Background`/`Grid` nodes and no `Content`/`Controller` nodes/scripted tools); no hooks root means no hook VM and no hook directory scanning; by default no script VM at all; the view emits exactly `editor.viewport`, `editor.background`, and `editor.grid`, with no content wrapper/panels/overlays/placeholders/open menu. Opt-in hook units are invisible and separate; native default wheel and mouse middle-button pan keep input usable.
- [x] Explicit proof content unit in `scripts/proof` (`--tool scripts/proof` or `HIPPOCOMPASS_TOOL`), with world content keys, native spin loop, press counter, config label/accent/spin, and hot state.
- [x] Host source polling hot reload for mounted content with `saveHotState`/`loadHotState`, rerun of `enter`/`ready`, syntax-error retention and recovery, error-card Reload reconciliation, screen-space error cards, and the `editor.content` wrapper; optional hook units reload live from source without host lifecycle/error-card handling.
- [x] Generic live config file reload (`config.json`, `HIPPOCOMPASS_CONFIG`) with last-good fallback; `@app/config` read-only `get()` + `changed` signal for mounted content and hook listeners.
- [x] Narrow capabilities: `@app/camera` (`get`, `panBy`, `zoomAt`, `focusBounds`, `focusPoint`, `reset`) for content and hooks; `@app/config` read-only; `@app/input` retired and never registered. M2 adds content-only `@app/nodes` and `@app/tools`.
- [x] M1 lifecycle subset for content: construct/top-level, optional `saveHotState`/`loadHotState`, host-invoked optional `enter`/`ready` via `Script::query`, per-frame `Script::poll`, `exit` on unmount/shutdown; missing hooks are quiet no-ops. (M2 drives content `enter`/`ready`/`exit` from the `Content` node's node lifecycle and extends reload cleanup.) Hook units share construct/top-level + polled tasks/timers and source reload, with no host lifecycle calls or error card.
- [x] In-process test coverage and Rune headless verification workflow (`--tree`, `--snap`, `--script`); isolated prebuilt-host fast checks were introduced in M1 and extended in M2 to 15 scenarios (see below). The current in-process suite has 113 tests (integration tests plus the camera unit test).
- [x] M1 documentation updated for the native wheel default, native middle-button pan drag, archive, optional input hooks, and the empty-workspace invariant.

## Milestone 2 — done (implemented subset)

- [x] Always-present `RootScene`/`SceneHandle` (`crates/host/src/scene.rs`) with default native `Camera`, `Background`, and `Grid` nodes in root order (`Camera`, `Background`, `Grid`; visual paint `Background`/`Grid`); `World` is an id-only runtime record referenced by `RootScene`; `EditorScene` removed.
- [x] Generic node envelope/tree: monotonic never-reused `NodeId`, `NodeKind` only `RootScene`/`Camera`/`Background`/`Grid`/`Content`/`Controller`, stable keys (`editor.root`/`editor.camera`/`editor.background`/`editor.grid`/`editor.content`, generated `editor.node.{id}`), parent/ordered children, optional finite non-negative world bounds, entered/ready lifecycle, `NodeSnapshot`/`SceneSnapshot` JSON, revision. Host-driven `SceneHandle::attach`/`attach_with_id`/`detach`/`reparent`/`reorder`/`set_bounds`; root detach/reparent, cycles, missing/duplicate ids, duplicate/invalid keys, and invalid bounds rejected without mutation.
- [x] Host-owned node lifecycle: pre-order enter, bottom-up ready once per mount, pre-order poll, bottom-up exit; attach under a ready parent enters/readies only the new subtree; reorder is lifecycle-free; same-parent reparent is a no-op; different-parent reparent exits the moved subtree bottom-up, preserves ids/state/key/bounds, then enters/readies; lifecycle trace clearable; `Controller` enter/ready/poll/exit events queued in lifecycle order.
- [x] Tree-order rendering: view renders `RootScene` render nodes in pre-order tree order with no hardcoded layer order; `RootScene`/`Camera`/`Controller` render nothing; `Background` color override; `Grid` visibility/color overrides (hidden grid omitted); `Content` wrapper key `editor.content` with unchanged camera transform/error-card behavior; default keys `editor.background`/`editor.grid`/`editor.content`; generated `editor.node.{id}`. Empty workspace view still emits only `editor.viewport` containing `editor.background`/`editor.grid`.
- [x] Native `Background`/`Grid` extendable by `Controller` children (owner content id, optional label) with narrow validated commands only: Background `SetColor`/`ClearColor`; Grid `SetVisible`/`SetColors`/`ClearColors`; wrong parent/controller, missing nodes, and non-finite payloads rejected without mutation. Script-facing access is limited to `@app/nodes` `attachController`/`removeController`/`command` for the content's own controllers under `Background`/`Grid`.
- [x] Content node migration: content is a real `Content` node under `RootScene` after defaults; node id reserved before VM construction; node lifecycle drives script `enter`/`ready`/`exit` (`ContentUnit::load` no longer auto-runs); `RootScene`/default/content ids persist across hot reload; successful reload removes old-generation controllers/tools/events then reruns `enter`/`ready`; failed reload preserves last-good VM/controllers/tools/listeners/scene/camera/session; failed initial runtime start rolls back candidate mutations and shows the error card with no live VM (`script_live = false`); error-card reload generation cleanup; unmount/detach removes owned controllers/tools and exits script once; one content node currently.
- [x] Host-owned input/tool layer (`crates/host/src/tools.rs`), not a node and separate from node lifecycle: built-in native tools `navigation` (wheel/magnify), `middle-pan`, and `hold-menu` active by default; `EditorSession` active tool defaults to `navigation`, with selected/focused node ids and capture; host list/tool/select/set-active/activate/deactivate/select-node/focus-node/capture/release APIs (selection/focus validated on set; general host detach does not auto-prune, only generation cleanup prunes stale refs).
- [x] Capture and drag routing: `CaptureKind::Pan` stores start camera center; middle-pan mouse-only capture routes Move/Up even if deactivated, cancel/Escape restores start center, Up flushes; middle click no-op; primary/right/other/touch/pen do not pan. Scripted `ToolDrag` captures Move/Up through Up even if deactivated and flushes pending camera state on release. Active scripted tools precede hooks/native behavior.
- [x] Wheel/magnify/gesture routing: active scripted tools first in registration order; wheel hooks run before native default once when `navigation` is active; inactive navigation runs hooks-only with no native fallback; magnify native only when navigation active; wheel/magnify `Ended` flushes; direct input hooks remain wheel-only, invisible, camera/config-only VMs with no duplicate policy.
- [x] Hold-left host menu: 350 ms stationary mouse hold (6 pt slop) through Rune ancestor long-press, armed only while `hold-menu` is active; host UI overlay (not a node) with keys `editor.menu`/`editor.menu.item1`/`editor.menu.item2`, roles `menu`/`menuitem`, labels `Tool menu`/`Placeholder item 1`/`Placeholder item 2`; logs `tool:menu:item1`/`tool:menu:item2`; 190x84 pt at open zoom, +12 pt offset, 8 pt visible-world margin clamp/center; world-anchored across pan/zoom; release keeps open; outside primary mouse press closes passively; padding click keeps open; item click closes/consumes; slow press/hold stays local and activates item; long hold over proof button opens menu and suppresses held press; quick proof press works; `proof.surface`/`proof.menu` workaround removed.
- [x] Content-only `@app/nodes` and `@app/tools` capabilities (`crates/host/src/editor_api.rs`): `@app/nodes` `root()`/`get(id)`/`list()` snapshots with bounds/state, owned `attachController(parentId,label?)` under Background/Grid only (label sanitized/truncated), owner-validated `removeController(id)`, `command(id, command, payload)` for narrow background/grid commands returning changed bool, and `events` host signal `node-event` with `{phase, controller, ownerContent, snapshot}` in lifecycle order (no listener means no VM entry; controller poll events only while controllers exist). `@app/tools` `register(name, handlerExportName?)` (trimmed unique name <=64, handler <=128, default `handleToolInput`, active by default), `session()` JSON (`activeTool`, active `activeTools` descriptors including scripted/owner/handler, `selectedNode`, `focusedNode`, `capture`), validated `selectNode(id|null)`/`focusNode(id|null)`. Hook VMs never receive `@app/nodes`/`@app/tools`; `@app/input` remains retired.
- [x] Scripted tool dispatch: wheel/magnify/drag/long-press events with `kind`, `toolId`, `toolName`, point fields; `true`/`{handled:true}` consumes, `false`/`{handled:false}`/null/undefined passes; invalid/throw/missing handler logs a lifetime-deduplicated diagnostic per tool+message (cleared after a successful call; not time-windowed) and passes; active tools override hooks/native; capture semantics; node/tool mutations invalidate/redraw; scripted long-press dispatch only while native `hold-menu` active.
- [x] Reload safety generation transactions (`crates/host/src/content_runtime.rs`): per-VM boot generation/candidate transactions; old-generation controllers/tools hidden from candidate reads (`@app/nodes`/`@app/tools.session`) and candidate mutations staged; successful commit removes old-generation controllers/tools/events (including creations from `render`/`saveHotState`) and preserves candidate registrations; failed reload and failed error-card candidates roll back candidate controllers/tools/events, Background/Grid state, editor session, and candidate camera pose without persisting and preserve any last-good generation; failed initial runtime starts roll back candidate mutations and show the error card with no live VM; error-card reload cleanup; top-level same-name tool registration works in candidate view; captures/active-tool fallback cleared on cleanup.
- [x] In-process test coverage: 113 tests total, with integration tests across `camera`, `content`, `extensions`, `extensions_tools`, `extensions_generation`, `input_default`, `input_gestures`, `input_hooks`, `nodes`, `tools`, and `workspace`, plus the camera unit test.
- [x] Fast harness extended to 15 scenarios: `baseline`, `press`, `config-reload`, `source-reload`, `native-wheel-zoom`, `native-wheel-cancel`, `native-middle-drag-pan`, `node-controller`, `scripted-tool`, `hold-left-menu`, `hook-pass-through`, `hook-handles`, `hook-stateful`, `hook-error-consumes`, and `hook-reload` (isolated temp workspaces, prebuilt host, no Cargo; node-controller/scripted-tool replace temp `init.js`; hold-left-menu drives timed pointer checkpoints; hook-reload edits temp hook source live).
- [x] M2 documentation updated (`README.md`, `AGENTS.md`, `docs/index.md`, architecture, scripting, roadmap, and design docs status).

## Target design — implemented M2 subset and remaining/deferred

The earlier "generic node/unit tree in `World`" candidate is superseded by the design in [docs/design/index.md](design/index.md). Increments 1–4 are implemented as a scoped subset; remaining/deferred parts are listed in the design docs and below.

- [Scene and nodes](design/scene-and-nodes.md): implemented M2 subset (always-present `RootScene`, native `Camera`/`Background`/`Grid` nodes, generic node envelope/tree/lifecycle, content node migration, narrow controller commands, tree-order rendering) with remaining target/deferrals.
- [Input and tools](design/input-and-tools.md): implemented M2 subset (host-owned tool layer, session state, precedence, built-in/scripted tools, hold-left host menu, retired proof workaround) with remaining target/deferrals.

Target implementation increments (in order):

1. **Implemented M2 subset:** minimal generic node envelope/tree + host-owned lifecycle (`enter`/`ready`/`poll`/`exit`; host-driven mutations; no node catalog).
2. **Implemented M2 subset:** native `Camera`/`Background`/`Grid` as default `RootScene` nodes in the same lifecycle/tree; default root order; tree-order rendering; remove fixed hardcoded layer-order assumptions.
3. **Implemented M2 subset:** content node migration (`RootScene` persists across content reloads; content mounted under `RootScene`; active runtime `World` referenced by id; preserve no-VM default when nothing scripted is mounted; one content node currently).
4. **Implemented M2 subset:** host-owned input/tool layer + session state and precedence; built-in native tools, scripted tools, capture, and hold-left host menu moved into the tool layer; proof hold-left workaround retired. **Remaining:** no tool selection UI/shortcut system/custom menu items or scripted menu customization; fixed native tools/menu labels; scripted long-press only while native hold-menu active; no separate gameplay/runtime input layer; direct hooks only wheel.
5. **Ongoing policy (no node/tool catalog):** add new node kinds/tools only on concrete need; no node or tool catalog exists.

## Design/process model (applied to the workspace wheel policy)

- [Promotion model](promotion.md): PsychoScript is the default live implementation tier; promotion to native Rust is deliberate and evidence-driven, keeps one active implementation at a time, and retires/archives the replaced script rather than keeping a duplicate fallback. **Applied to the workspace wheel policy on 2026-12-22:** the native default (`input::apply_wheel_default`/`wheel_zoom_factor`) is authoritative, the retired controller is archived non-live at `scripts/archive/workspace-controller/`, and the duplicate fallback is removed. Optional direct input hooks are explicit opt-in extensions, not a duplicate default policy.

## Deferred / next ideas

Unchecked items are explicitly deferred or next-idea candidates, not commitments.

### Architecture and promotion

- [ ] Future promotions of other script-owned mechanisms beyond the applied workspace wheel policy (candidate following [promotion.md](promotion.md), not committed).

### UI and workspace

- [ ] Opt-in screen overlays/panels beyond the host hold-left menu (no default panels, toolbars, HUD, or overlays).
- [ ] Further grid/background options beyond current color/visibility overrides.
- [ ] Tool selection UI, shortcut system, custom/scripted menu items, or scripted menu customization (current native tools/menu labels/items are fixed).
- [ ] Multi-document/workspace state.

### Nodes, input, and tools

- [ ] Node catalog or additional node kinds (current kinds: `RootScene`, `Camera`, `Background`, `Grid`, `Content`, `Controller`; no catalog).
- [ ] 3D editor, 3D nodes, or 3D navigation/tools (2D only).
- [ ] Arbitrary script node mutation, general node serialization, or undo/history (scripts only attach/remove/command their own `Controller` nodes under `Background`/`Grid`).
- [ ] Input hook points beyond `wheel` (hook pipeline is generic, but manifests currently accept only `"wheel"` and only wheel dispatch is wired).
- [ ] Separate runtime/gameplay input layer and scripted long-press dispatch while native `hold-menu` is inactive.
- [ ] Selection/focus auto-pruning on general host node detach beyond content generation cleanup.
- [ ] Time-windowed scripted tool diagnostics (current dedup is per tool+message for the tool lifetime, cleared after a successful handler call).
- [ ] Broader controller parent command set beyond the narrow `Background`/`Grid` commands (idempotent commands currently return `false` as the changed flag).
- [ ] Multiple mounted content nodes/children worlds (one content node currently; node-tree lifecycle readiness is implemented).
- [ ] Pause/resume and fixed time steps.
- [ ] `Script::watch` watchers and/or richer file-reload strategies.
- [ ] Preview `World`/isolation.
- [ ] Process/preview isolation.

### Capabilities and scale

- [ ] OpenCode capability.
- [ ] File capabilities.
- [ ] Spatial culling/virtualization.

### Polish

- [ ] Documentation and test polish.
