# Roadmap

Current status and explicitly deferred/next ideas on the `blood` branch (native Blood host core + `pkg/ui` workspace implemented; see [Blood host rewrite](../.agents/notes/implemented/architecture/2026-12-25-blood-host-rewrite.md)). Completed Rust/Rune M1–M2 checklists live in [History](history.md); landed changes are in [Changelog](changelog.md); rationale, alternatives, and costs live in `.agents/notes/implemented/`. Unchecked items below are not commitments or current behavior. Known current problems with evidence and mitigations live in [Open problems](problems.md), distinct from deferred/next ideas and open rationale questions.

## Current status (Blood branch)

- **Native Blood host + embedded PsychoScript:** root `package.blood`, `workspace.blood`, `vendor/psychoscript/`, and `src/*.blood` on `pkg/ui`, `pkg/ui/app`, and `ui.tokens` (`blood check .`, `blood test 'hippocompass.' --engine native` 26/26, `blood lint .` 0 findings in `src/*.blood`, `blood build --dev`). Implements `Viewport`/`CameraController`/`ViewTransform`, atomic `state/workspace-view.json` persistence, native default wheel policy + magnify, tolerant `config.json` (cached `encoded`) + `input.bindings`, always-present `RootScene` (`Camera`, `Background`, `Grid`, generic `Element`, `Background`/`Grid` controller commands, `ElementMeta`, `RenderPlanCache`), bounds-based click selection + `editor.selection` outline, adaptive `grid` + `GridCache`/`GridPrimCache`, session-only `DrawingDocument` + incremental `ActiveStrokeFilter` + `InkWorldCache`/`InkPrimCache` + `<= 256`-stroke chunked `editor.ink` canvas rendering, `ToolLayer` + scripted tools + world-anchored hold-left `editor.menu`, pure-Blood PsychoScript content/node VMs (`@app/camera`, `@app/config.changed`, `@app/nodes`, `@app/signals`, `@app/tools`, `@rune/ui`), reload generation transactions, zero-clone live/hook bridges, memoized dirty-only Element surface rendering, adaptive `FrameTick`, and opt-in direct input hooks.
- **Deferred for Blood follow-up:** optional drawing performance monitor (`HIPPOCOMPASS_DRAW_LOG`) and O(1) world-space pan/zoom ink layer transforms.

## Prior status (`exp/thin-host` Rust/Rune reference)

- **Host and scene:** thin generic native Rune host (`crates/host`, `#![forbid(unsafe_code)]`); always-present `RootScene` with default native `Camera`, `Background`, `Grid`; host-driven node tree/envelope/lifecycle with seven `NodeKind`s including one generic content-owned `Element`; tree-order rendering with no hardcoded layer order (`Element` nodes render through host-owned world-space wrappers via their owning content's or scripted ancestor node VM's memoized export); id-only `World` referenced by `RootScene`; narrow `Background`/`Grid` controller commands; content-owned `Element` attach/update/remove ops with `bounds`, `pause`, `groups`, and `script` fields; per-scripted-Element node VMs; host-managed node runtime (visibility/timeout/manual/group pause, render culling, frozen node-VM timers, uniform wake/re-quiesce, host-managed `@app/signals` declaration/connection graph, bounded host-mediated FIFO cross-VM delivery, read-only `ports`/`connections`, signal-driven wake/re-quiesce, and signal generation cleanup); groups remain control/query tags; bounds-based host click selection updating `EditorSession.selected_node` with a non-interactive host-drawn `editor.selection` outline for the currently displayable selected Element; session-only host-owned world-space freehand drawing (`DrawingDocument` in memory, independent of content reload/unmount, plain serializable raw-sample/style records, no file persistence) rendered as constant-width smoothed world-space curves (render-time Hex-style streamline filter with exact endpoints and width-relative micro-move dropping plus midpoint quadratic Bézier smoothing, adaptively flattened in viewport space) in a non-interactive host-drawn `editor.ink` overlay above scene nodes and below the selection outline/menu (omitted without strokes); no node/tool catalog (add kinds/tools only on concrete need). See [Architecture](architecture.md), [generic Element scene node](../.agents/notes/implemented/architecture/2026-12-24-generic-element-node.md), and [AGENTS.md](../AGENTS.md).
- **Empty workspace:** no tool/hooks selected means default `RootScene` only, no `Content`/`Controller`/`Element`, no scripted tools, no script VM, and view emits only `editor.viewport` containing `editor.background`/`editor.grid` until ink exists, an Element is selected, or the menu opens; default primary mouse drag can draw session-only ink there. See [Architecture: Empty workspace invariant](architecture.md#empty-workspace-invariant).
- **Input and tools:** host-owned `ToolLayer`/`EditorSession` (not a node); built-in `navigation`/`middle-pan`/`hold-menu`; UI/menus and Rune-resolved content controls first → unclaimed viewport clicks run bound click selection → active scripted tools → bound mouse drag drawing before native pan fallback → hooks/native behavior → passed-through content handling; reserved `input.bindings` mouse-button `click` (`select`/`none`) and `drag` (`draw`/`none`) bindings (default primary click selects and primary drag draws, secondary/middle clicks and drags none; present map replaces defaults in full; invalid sections rejected wholesale with last accepted retained and raw config still reaching scripts); host freehand drawing (`State::draw_begin`/`draw_extend`/`draw_finish`/`draw_cancel`, active stroke not a session capture; atomic stroke commit, cancel discard, mouse-only); native mouse middle-button pan by default (`middle.drag = draw` claims the drag for drawing and preempts pan while bound; setting none/removing bindings restores pan; bound middle click selects only a resolved click without drag); host hold-left menu; optional direct input hooks (wheel-only, opt-in). See [Scripting](scripting.md) and [Architecture](architecture.md).
- **Content and reload safety:** content mounts as a real `Content` node; node lifecycle drives script `enter`/`ready`/`exit`; hot reload/hot state; error cards; per-VM generation transactions for commit/rollback cleanup of generation-tagged controllers/elements/node VMs/tools/signal declarations/connections/queued deliveries; node VMs reload lockstep with the content source snapshot; content-only `@app/nodes`/`@app/tools`; `@app/camera`/`@app/config`; host-managed `@app/signals` for mounted content and scripted-Element node VMs (node-subtree scope; never hooks); node-scoped `@app/nodes` for scripted-Element node VMs; `@app/input` retired. See [Scripting](scripting.md).
- **Testing and verification:** in-process host tests; 15-scenario isolated prebuilt-host fast harness ([harness decision note](../.agents/notes/implemented/testing/2026-12-22-isolated-prebuilt-headless-harness.md)); Rune headless `--tree`/`--snap`/`--script` workflow. See [README](../README.md).
- **Implementation tiers:** PsychoScript is the default live tier; native promotion is deliberate/evidence-driven; native wheel policy is authoritative and the retired workspace controller is archived non-live. See [Promotion](promotion.md).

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

- [ ] Node catalog or additional node kinds beyond the generic `Element` (current kinds: `RootScene`, `Camera`, `Background`, `Grid`, `Content`, `Controller`, `Element`; no catalog).
- [ ] 3D editor, 3D nodes/transforms, or 3D navigation/tools (2D only).
- [ ] Arbitrary script node mutation, general node serialization, or undo/history (scripts only attach/update/remove their content-owned `Controller` nodes under `Background`/`Grid` and `Element` nodes anywhere except under a `Controller`, through narrow `@app/nodes` ops).
- [ ] Live coding-agent wiring or no-reload live execution of agent-authored PsychoScript UI (`Element` state is pure data reconstructed through content ops; agent tooling/execution model/IPC/security, `Script::watch`, and VM snapshot remain deferred).
- [ ] Input hook points beyond `wheel` (hook pipeline is generic, but manifests currently accept only `"wheel"` and only wheel dispatch is wired).
- [ ] Separate runtime/gameplay input layer and scripted long-press dispatch while native `hold-menu` is inactive.
- [ ] Persistent drawing files/save-load and document schema versioning (current `DrawingDocument` is session-only in memory; strokes survive content reload/unmount in-process only).
- [ ] Excalidraw-inspired stroke editing: selecting/moving/restyling/deleting existing strokes, undo/redo history, clear/erase commands (eraser as whole-stroke deletion), variable-width/pressure/perfect-freehand rendering and constant-width smoothing tuning, drawing tool modes/toolbar/style controls, laser/collaboration/PDF-image export (current drawing is constant-width smoothed ink with fixed theme-derived style and fixed Hex-style smoothing, no editing/history UI, no Excalidraw format compatibility).
- [ ] Selection/focus auto-pruning on general host node detach beyond content generation cleanup.
- [ ] Time-windowed scripted tool diagnostics (current dedup is per tool+message for the tool lifetime, cleared after a successful handler call).
- [ ] Broader controller parent command set beyond the narrow `Background`/`Grid` commands (idempotent commands currently return `false` as the changed flag).
- [ ] Multiple mounted content nodes/children worlds (one content node currently; node-tree lifecycle readiness is implemented).
- [ ] Fixed time steps and group VMs/connections (per-scripted-Element node VMs, pause/resume, render culling, groups as tags, explicit wake, and host-managed `@app/signals` with declaration/connection graph, bounded host-mediated FIFO cross-VM delivery, read-only introspection, and signal-driven wake are implemented; there are no group VMs, group connections, or group signal broadcast; group control broadcast/query remains implemented).
- [ ] `Script::watch` watchers and/or richer file-reload strategies.
- [ ] Preview `World`/isolation.
- [ ] Process/preview isolation.

### Capabilities and scale

- [ ] OpenCode capability.
- [ ] File capabilities.
- [ ] Spatial culling/virtualization beyond per-Element bounds visibility and render culling (Stage 1 covers per-Element bounds visibility and render culling).

### Polish

- [ ] Documentation and test polish.

## Open rationale questions

These are current facts or boundaries whose original rationale is not recorded in this repository. They are open questions, not invented reasons; record evidence in `.agents/notes/` when a decision is made.

- Why Rune was chosen as the host/framework and how the Rune/PsychoScript split was evaluated; no framework comparison or decision record exists here.
- The source and intended feel of the hold-left menu constants (350 ms delay, 6 pt slop, 190x84 pt size at open zoom, +12 pt offset, 8 pt margin) and fixed labels/items.
- The tuning rationale for current limits: wheel zoom `200` points-per-unit and factor clamp `0.05..20`, grid spacing/line caps, hook error diagnostics rate-limit `1000` ms, hot-state nesting `64`/visited-values `65,536` caps, lifetime scripted-tool diagnostic dedup, and selection/focus not auto-pruning on general node detach.
- Historical rationale for retiring/rejecting the old `hc-server`/`hc-protocol`/client stack and server/restaurant architecture docs; the current boundary is recorded, but the history behind it is not.
- Why the current Milestone 2 node/input model was chosen over Godot-specific lifecycle/widget alternatives; the implemented contract and recorded alternatives are in notes, but broader comparison rationale is not recorded.
- Relative priority/ordering among deferred ideas and whether any deferred item is permanently rejected rather than simply not implemented yet.
