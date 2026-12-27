---
status: implemented
category: architecture
topic: Blood host and PsychoScript bridge performance
scope:
  - "src/config.blood"
  - "src/scene.blood"
  - "src/script_bridge.blood"
  - "src/node_runtime.blood"
  - "src/content.blood"
  - "src/input_hooks.blood"
  - "src/drawing.blood"
  - "src/view.blood"
  - "src/host.blood"
  - "src/main.blood"
  - "src/perf_tests.blood"
  - "docs/changelog.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Blood host and PsychoScript bridge performance

## Problem

After embedding pure-Blood PsychoScript, every live VM entry deep-cloned `RootScene`, `ToolLayer`, `SignalGraph`, `sources`, and re-encoded `config.value`; `resolve_element_runtimes` used recursive visibility walks and per-pass `Map`s; `refresh_element_surfaces` re-rendered all Elements on any scene revision bump (including 100 ms stopwatch ticks); `drain_content_signals` shifted the queue with `Vec.remove(0)` (O(n²)); `host_draw` re-walked `RootScene`, re-projected grid lines, re-smoothed the active stroke from sample 0, and cloned `UiSurfaceNode` trees every frame; and `main.blood` polled `FrameTick` at a fixed 50 ms even when idle.

## Decision

Implement targeted, semantics-preserving hot-path optimizations across `src/*.blood`:

1. **Cached config + zero-clone live bridges (`src/config.blood`, `src/script_bridge.blood`, `src/content.blood`, `src/input_hooks.blood`):**
   - `ConfigStore.encoded` caches the serialized JSON once on load/valid scan.
   - Live content/node-VM calls move `camera`, `root_scene`, `tools`, `signals`, and `sources` into `ScriptBridge` via `bridge_take_from_state` / `bridge_return_to_state` (O(1) moves; `bridge_from_state` cloning is kept strictly for rollback-safe candidate reloads).
   - Direct input hooks move only `camera` and `sources` via `hook_bridge_take` / `hook_bridge_return` with a zero-node `RootScene.empty_placeholder`.
2. **Compact `ElementMeta`, per-Element `render_version`, and `RenderPlanCache` (`src/scene.blood`, `src/node_runtime.blood`):**
   - `ElementState.render_version` bumps only when `export_name` or `props_json` changes.
   - `resolve_element_runtimes` early-returns in O(1) when `(revision, visible_world_rect)` is unchanged and no offscreen/wake timers are active; otherwise runs one reverse pass + one forward pass over flat `ElementMeta` vectors (no recursion, no per-pass `Map`s, no string clones).
   - `refresh_element_surfaces` early-returns in O(1) when `root_scene.revision == surfaces_revision`, skips culled Elements, and re-renders only Elements whose `render_version` changed (e.g., 2 of 16 Elements on a proof stopwatch tick).
   - `sync_vm_clock_dedup` skips redundant `__hippo_set_now` calls when `virtual_now_ms` is unchanged.
3. **O(N) signal drain & cached listener check (`src/content.blood`):**
   - `drain_content_signals` drains via a head index instead of `Vec.remove(0)`.
   - `ContentUnit.has_node_event_listeners` caches listener presence so `drain_node_events` never enters listener-less content VMs.
4. **Incremental active stroke smoother + ink/grid/plan view caches (`src/drawing.blood`, `src/view.blood`, `src/host.blood`):**
   - `ActiveStrokeFilter` folds newly finalized interior samples in O(1) amortized per `extend()` with bit-exact parity to `smoothed_centerline`.
   - `InkWorldCache` early-returns in O(1) when `completed_revision` is unchanged and all strokes are smoothed or `visible` matches.
   - `InkPrimCache` caches projected `completed_prims` and `active_prims` keyed by `(revision, TransformKey)` (bit-exact transform bits); active moves never rebuild completed primitives, and camera pans reuse cached world centerlines.
   - `GridPrimCache` caches projected grid `CanvasPrim` lines keyed by `(TransformKey, minor, major)`.
   - `RenderPlanCache` caches pre-order `RenderNode`s by `RootScene.revision`; `draw_element_node` borrows `view UiSurfaceNode` directly without cloning surface trees.
5. **Adaptive `FrameTick` (`src/node_runtime.blood`, `src/main.blood`):**
   - `next_timer_wake_ms(state, now_ms)` schedules `FrameTick` at `clamp(due_delta, 16, 200)` ms when awake node VMs have pending timers or queued signals, and disarms `FrameTick` completely when idle.

## Alternatives considered

## Consequences

- **Benefit:** Eliminated all `clone_in_loop`, `needless_clone`, and `remove_front_in_loop` lint findings across `src/*.blood`. Static frames hit every host/view cache; active ink drawing performs O(1) incremental filtering without rebuilding completed strokes; proof stopwatch ticks re-render only the 2 dirty stopwatch Elements instead of all 16; idle frames perform zero runtime resolution or VM entries.
- **Validation:** `src/perf_tests.blood` verifies bit-exact `ActiveStrokeFilter` parity across 200-point curved/jitter/duplicate strokes, cache hit/miss counts across 200×64 completed strokes + 50 active extends + camera pan, and `+2` dirty renders + idle no-op on real `scripts/proof/{init,card}.js`. `blood check .`, `blood test 'hippocompass.' --engine native` (26/26), `blood lint .` (0 findings in `src/*.blood`), and `blood build --dev` pass.
