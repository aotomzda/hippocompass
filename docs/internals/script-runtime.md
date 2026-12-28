# Script runtime internals

Implementation details of the embedded pure-Blood PsychoScript bridge, per-Element node VMs, virtual-clock pause/wake, and reload generation transactions (`src/script_bridge.blood`, `src/node_runtime.blood`, `src/content.blood`, `src/extensions.blood`). For capability contracts see [Scripting](../specs/scripting.md).

## Pure-Blood PsychoScript embedding (`vendor/psychoscript/`)

- Vendored as a sibling Blood workspace member (`workspace.blood`) with `caps: []` and zero FFI. Minimal local patches are tracked in [Upstream updates](../guides/upstream-updates.md).
- `HippoPsHost` (`src/script_bridge.blood`) implements the PsychoScript host call interface (`__hc(op, payload)`) and injects the `@rune/ui` + `@app/*` module shims at VM boot.
- **Zero-clone take/return:** before entering a VM, `bridge_take_from_state` moves host state fields (`camera`, `scene`, `tools`, `commands`, `slots`, `overlays`, `drawing`, `history`, `input_state`) plus the owning `ScriptUnit`'s `signals` and `sources` (looked up by `scope.content_id()`) into the active `ScriptBridge` without cloning, and `bridge_return_to_state` moves them back immediately on exit (dangling `HistorySession` transactions are aborted on exit; candidate reload bridges keep `recording_enabled = false` so mount/reload mutations never pollute user history, merging only newly registered `onChange` listeners on commit).
- **Undo-tree `PluginOp` replay & `onChange`:** `HistorySession` queues `PluginOp` forward/backward callbacks during `undo`/`redo`/`goto`/`drop`/`cherryPick`/`rebase`, draining them at host boundaries via `drain_history_effects` (skipping stale/reloaded/unmounted generations safely as no-ops) and notifying generation-tagged `onChange` listeners whenever `tree.revision` changes.
- **Scope enforcement:** `BridgeState` checks `is_content_vm` (`ScriptScope.Content` vs `ScriptScope.Node`) and `owner_content` / `scope_root` / `generation` on every `@app/*` call, failing closed on unauthorized or cross-owner operations.

## `@rune/ui` surface translation (`src/node_runtime.blood`, `src/view.blood`)

- Script `render(view, props)` and `@app/overlays` calls construct a plain-data `UiSurfaceNode` tree (`Box`, `Row`, `Col`, `Stack`, `Scroll`, `Grid`, `Split`, `Text`, `Input`, `Canvas`, and stateless/controlled `ui.kit` widget kinds) cached per Element via `ElementState.render_version` so unchanged Elements skip VM re-entry.
- `UiSurfaceNode` carries `UiMouseFilter` (`Auto`/`Stop`/`Pass`/`Ignore`, applied after each closed container/widget so `v.on_input` attaches to `v.last_closed` while pinned `.Box` children stay direct children of `key`), `UiFocusMode` (`Auto`/`All`/`Click`/`None`), `min_w`/`max_w`/`min_h`/`max_h` wired into `ui.Box`, `UiGridTrack` (`Fixed`/`Fr`/`Auto`) backed by `View.grid`, and `UiColorSpec` (`Literal` | `Token` resolved at draw time from `ui.Theme.dark()`/`light()` and `ui.tokens.Theme.{tone, ink}`).
- `HostState.focused_widget: Option<FocusedWidget>` unifies `FocusedTextInput` and `FocusedControl` for `Tab`/`Shift+Tab` wrap-around traversal, `Enter`/`Space` activation, `Escape`/outside-click blur, and `$accent` `2.0` pt focus rings while keeping the reserved `"text"` context scoped strictly to `TextInput`.
- `ui.canvas` translates `line`/`quad`/`cubic`/`arc`/`ring`/`tri` into `UiCanvasPrim` (capped at `MAX_SCRIPT_CANVAS_PRIMS = 512`), rendered in world space for Elements and screen space for `OverlayRegistry` entries (`editor.overlays`).
- Interactive controls (including `ui.split` draggable grabbers clamping ratios to `[minRatio, maxRatio]` within `[0.05, 0.95]`) dispatch `HostMsg.ElementAction` / `HostMsg.OverlayAction` with a `Copy` scalar `ActionPayload` (`None`, `Bool`, `Index`, `Number`) back to the owning VM at host boundaries, draining queued `@app/commands.run` calls up to `MAX_COMMAND_RUN_DEPTH = 8`.

## Per-Element node VMs & virtual clock (`src/node_runtime.blood`)

- An `Element` attached with a validated path-confined `script` snapshot path gets its own isolated PsychoScript VM (`NodeVmEntry`), heap, timers, and module state; plain child Elements under it resolve exports on the nearest scripted ancestor VM.
- **Single-pass visibility & pause resolution (`resolve_element_runtimes`):** collects compact `ElementMeta` (avoiding full snapshot clones), tests `bounds` against `ViewTransform.visible_world_rect(0.0)`, inherits subtree pause (`full > render > none`), and applies manual overrides and off-screen `timeoutMs`.
- **Virtual clock:** each node VM tracks `virtual_now = host_now - origin - accumulated_paused`. Under `full` pause, the VM is not polled/entered and `accumulated_paused` advances so pending timers freeze without catch-up on resume. Uniform wake (`wakeElement` / `wakeGroup` / queued `@app/signals` delivery) resumes logic in the background and re-quiesces automatically when no timers or signal deliveries remain.

## Unified `ScriptUnit` runtime & declarative `State` transforms (`src/content.blood`, `src/extensions.blood`, `src/tools.blood`, `src/overlays.blood`)

- `--tool`, `--extensions` (`ExtensionsPipeline`), and `scene.nodes` (`SceneNodesPipeline`) are thin declarative source reconcilers feeding a single `state.units: Vec<ScriptUnit>` runtime via `reconcile_origin_units`, `mount_or_reload_unit`, and `unmount_unit`. Every unit supports `saveHotState`/`loadHotState`, `exit()`, `@app/config.changed` (`"__hippo_fire_config"`), `@app/signals`, `@app/nodes.events`, and per-Element `node_vms`; empty-workspace short-circuits return immediately when `state.units.is_empty()`.
- `CommandRegistry`, `SlotRegistry`, and `OverlayRegistry` separate pure host `initial()`, owner- and generation-tagged `transforms`, and deterministic pure-Blood `reload()` (sorted by `(priority, owner_content, seq)`, zero cross-VM re-entry):
  - `CommandRegistry`: replays non-fallback `Register` transforms (built-ins immutable, higher `priority` wins, equal-priority foreign collision fails closed), then `fallback: true` transforms in descending `priority` only where absent.
  - `SlotRegistry`: replays `Upsert`, then `Patch` and `Hide` transforms.
  - `OverlayRegistry`: replays `Open`, then `Patch` (with `hidden` filtering); `close_modal_on_escape` removes the topmost modal's `Open` transform so `reload()` does not resurrect it.
- Each reload allocates a monotonic `generation` and boots a candidate VM against a staged view of host state:
  - **Commit:** disposes old-gen `node_vms`, prunes prior-generation items via `remove_owned_except` across `RootScene`, `SignalGraph`, `ToolLayer`, `InputStateMachine`, and the three transform-backed registries (calling `reload()`), drains `pending_command_runs`, and updates the committed `ScriptUnit` in `state.units`.
  - **Rollback:** discards candidate bridge/transforms and keeps the last-good VM and registries intact, surfacing an error card (`editor.content.error`, keyed uniquely for additional failed nodes) if no live generation exists.
- Unmounting disposes owned `node_vms` bottom-up, runs optional `exit` once (never on reload), drops all owned state and registry transforms, calls `reload()`, and detaches the `Content` node.
