# Script runtime internals

Implementation details of the embedded pure-Blood PsychoScript bridge, per-Element node VMs, virtual-clock pause/wake, and reload generation transactions (`src/script_bridge.blood`, `src/node_runtime.blood`, `src/content.blood`, `src/extensions.blood`). For capability contracts see [Scripting](../specs/scripting.md).

## Pure-Blood PsychoScript embedding (`vendor/psychoscript/`)

- Vendored as a sibling Blood workspace member (`workspace.blood`) with `caps: []` and zero FFI. Minimal local patches are tracked in [Upstream updates](../guides/upstream-updates.md).
- `HippoPsHost` (`src/script_bridge.blood`) implements the PsychoScript host call interface (`__hc(op, payload)`) and injects the `@rune/ui` + `@app/*` module shims at VM boot.
- **Zero-clone take/return:** before entering a VM, `bridge_take_from_state` moves host state fields (`camera`, `scene`, `tools`, `commands`, `slots`, `overlays`, `drawing`, `input_state`, `signals`, etc.) into the active `BridgeState` without cloning, and `bridge_return_to_state` moves them back immediately on exit.
- **Scope enforcement:** `BridgeState` checks `is_content_vm` (`ScriptScope.Content` vs `ScriptScope.Node`) and `owner_content` / `scope_root` / `generation` on every `@app/*` call, failing closed on unauthorized or cross-owner operations.

## `@rune/ui` surface translation (`src/node_runtime.blood`, `src/view.blood`)

- Script `render(view, props)` and `@app/overlays` calls construct a plain-data `UiSurfaceNode` tree (`Box`, `Row`, `Col`, `Stack`, `Scroll`, `Text`, `Input`, `Canvas`, and stateless/controlled `ui.kit` widget kinds) cached per Element via `ElementState.render_version` so unchanged Elements skip VM re-entry.
- `ui.canvas` translates `line`/`quad`/`cubic`/`arc`/`ring`/`tri` into `UiCanvasPrim` (capped at `MAX_SCRIPT_CANVAS_PRIMS = 512`), rendered in world space for Elements and screen space for `OverlayRegistry` entries (`editor.overlays`).
- Interactive controls dispatch `HostMsg.ElementAction` / `HostMsg.OverlayAction` with a `Copy` scalar `ActionPayload` (`None`, `Bool`, `Index`, `Number`) back to the owning VM at host boundaries, draining queued `@app/commands.run` calls up to `MAX_COMMAND_RUN_DEPTH = 8`.

## Per-Element node VMs & virtual clock (`src/node_runtime.blood`)

- An `Element` attached with a validated path-confined `script` snapshot path gets its own isolated PsychoScript VM (`NodeVmEntry`), heap, timers, and module state; plain child Elements under it resolve exports on the nearest scripted ancestor VM.
- **Single-pass visibility & pause resolution (`resolve_element_runtimes`):** collects compact `ElementMeta` (avoiding full snapshot clones), tests `bounds` against `ViewTransform.visible_world_rect(0.0)`, inherits subtree pause (`full > render > none`), and applies manual overrides and off-screen `timeoutMs`.
- **Virtual clock:** each node VM tracks `virtual_now = host_now - origin - accumulated_paused`. Under `full` pause, the VM is not polled/entered and `accumulated_paused` advances so pending timers freeze without catch-up on resume. Uniform wake (`wakeElement` / `wakeGroup` / queued `@app/signals` delivery) resumes logic in the background and re-quiesces automatically when no timers or signal deliveries remain.

## Reload generation transactions (`src/content.blood`, `src/extensions.blood`)

- Both `--tool` (`ContentUnit`) and `--extensions` (`ExtensionsPipeline`, sorted immediate subdirectories) poll source snapshots on the 200 ms `PollTick` cadence.
- Each reload allocates a monotonic `generation` and boots a candidate VM against the live host registries:
  - **Commit:** prunes all prior-generation items owned by that `content_id` via `remove_owned_except` across `RootScene` (controllers/Elements), `NodeRuntime` (node VMs), `SignalGraph`, `ToolLayer`, `CommandRegistry`, `SlotRegistry`, `OverlayRegistry`, and `InputStateMachine` (dynamic contexts + leader listeners).
  - **Rollback:** drops all candidate-generation registrations and keeps the last-good VM and registries intact, surfacing an error card (`editor.content.error`) if no live generation exists.
- Unmounting tears down owned controllers/Elements bottom-up and runs optional `exit` once (never on reload).
