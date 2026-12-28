---
status: implemented
category: architecture
topic: Closing the @rune/ui and ScriptUnit host-bridge gap
scope:
  - "src/node_runtime.blood"
  - "src/script_bridge.blood"
  - "src/view.blood"
  - "src/host.blood"
  - "src/content.blood"
  - "src/main.blood"
  - "src/psychoscript_tests.blood"
  - "docs/specs/scripting.md"
  - "docs/internals/script-runtime.md"
  - "docs/history/changelog.md"
decided: 2026-12-28
supersedes: []
---

# Closing the `@rune/ui` and `ScriptUnit` host-bridge gap

## Problem

After examining what would block recreating [architecture.html](../../../../docs/reports/architecture.html) inside Hippocompass as a PsychoScript unit (rather than native `src/*.blood`), we found that most roadblocks stem from our current host bridge rather than from Blood `v0.0.25` itself. The user asked to draft a proposal and then approved tackling both phases of the bridge gap-clearing mission before returning to the parked living-workspace proposal ([2026-12-28-living-workspace-persistence-and-hibernation.md](../../proposed/architecture/2026-12-28-living-workspace-persistence-and-hibernation.md)).

Previously, our bridge ([src/node_runtime.blood](../../../../src/node_runtime.blood), [src/script_bridge.blood](../../../../src/script_bridge.blood), [src/view.blood](../../../../src/view.blood), [src/content.blood](../../../../src/content.blood), [src/main.blood](../../../../src/main.blood)) left several defects and unexposed Blood `v0.0.25` capabilities:

1. **Broken/incomplete typography:** `UiSurfaceNode` parsed `size`, but `.Text` rendering dropped `font` completely and exposed no face/weight/alignment/line-height props, even though `pkg/ui` provides `ui.Font` and `ui.FACE_*`.
2. **Broken flow layout for `ui.input` and `ui.canvas`:** `draw_script_canvas` and `draw_script_input` always wrapped themselves in full-fill pinned stacks (`w: .Fill, h: .Fill`), ignoring `in_flow`, and `.Canvas` skipped `apply_surface_mouse_filter`.
3. **Overlay action-closure leak:** `overlays.open` / `overlays.update` reused `__actionsByNode[0]` without clearing prior action IDs for the same overlay, leaking closures on every interactive redraw.
4. **Tight surface caps:** `MAX_SURFACE_CHILDREN = 128` and `MAX_SCRIPT_CANVAS_PRIMS = 512` silently truncated modest multi-column tables and rich vector diagrams.
5. **Unexposed `pkg/ui` canvas/style capabilities:** `ui.canvas` hardcoded plain `CAP_ROUND` strokes with no pointer/drag callbacks (even though `StrokeStyle` supports `dash_period`, `dash_duty`, `s0`/`s1`, and `Drift`), and `make_surface_container_style` omitted `gradient`, drop shadows, `hover_border`/`pressed_border`/`hover_color`, per-corner `radii`, and opt-in motion.
6. **Missing `ScriptUnit` timers, resize events, and clipboard write:** `setTimeout`/`setInterval` were injected into every VM but only polled for scripted-`Element` `NodeVm`s; `src/main.blood` did not subscribe to `ui.app.Shell.on_change` for resize notifications; and there was no write-only clipboard capability despite `Window.clipboard_write` existing in `pkg/ui`.

Constraining prior decisions: [2026-12-27-rune-ui-native-blood-bridge.md](2026-12-27-rune-ui-native-blood-bridge.md) establishes that `HostMsg` remains `@derive(Copy)` with scalar `ActionPayload` and zero per-frame VM re-entry; [2026-12-28-godot-inspired-ui-primitives.md](2026-12-28-godot-inspired-ui-primitives.md) keeps `pkg/ui` pinned cleanly without upstream forks and notes that `pkg/ui`'s `Mark.input` skips `Kind.Scroll`.

## Decision

Extended the generic `@rune/ui` / `UiSurfaceNode` / `ScriptUnit` host bridge across both phases while preserving the empty-workspace fast paths and `caps: []` zero-FFI PsychoScript sandbox:

### Phase 1 — Bridge fixes, typography, flow parity, and raised caps

1. **Wired `ui.Font` on `.Text` ([src/node_runtime.blood](../../../../src/node_runtime.blood), [src/script_bridge.blood](../../../../src/script_bridge.blood), [src/view.blood](../../../../src/view.blood)):**
   - Added `has_text_size`, `text_face`/`has_text_face` (`"regular" | "medium" | "semibold" | "bold" | "mono" | "light" | "tabular"` mapping to `ui.FACE_*`), `text_align` (`"left" | "center" | "right"`), and `text_line_height` (`lineHeight`), constructing `ui.Font` and forwarding `text_align`, `hover_color`, and `pressed_color` in `draw_surface_widget_body`'s `.Text` branch.
2. **Fixed flow layout for `ui.input` and `ui.canvas` ([src/view.blood](../../../../src/view.blood)):**
   - Respected `in_flow && !surf.has_pin` in `draw_script_canvas` and `draw_script_input` so they emit flow-sized boxes inside `ui.row` / `ui.col` / `ui.grid` instead of unconditionally wrapping in `v.stack(..., ui.Box { w: .Fill, h: .Fill, pad })`, while keeping pinned/non-flow wrappers unchanged.
   - Kept empty styled/interactive `ui.canvas` nodes mounted as hit targets and applied `apply_surface_mouse_filter` when no `onPointer` handler is attached.
3. **Fixed overlay action-closure leak and return propagation ([src/script_bridge.blood](../../../../src/script_bridge.blood), [src/content.blood](../../../../src/content.blood)):**
   - Tracked registered action IDs per overlay `id` in `__overlaysMod` (`__overlayActionIds`) and purged stale entries from `__actionsByNode[0]` on `overlays.open`, `overlays.update`, and `overlays.close`.
   - Updated `dispatch_script_raw_args` so `"__hippo_invoke_action"` propagates JS boolean `false` (purged/missing action IDs) as `false` instead of discarding `out.value_json`.
4. **Raised bounded surface caps ([src/node_runtime.blood](../../../../src/node_runtime.blood)):**
   - Raised `MAX_SURFACE_CHILDREN` from `128` to `512` and `MAX_SCRIPT_CANVAS_PRIMS` from `512` to `2048` (`draw_script_canvas` already chunks primitives into `ui.canvas.CTX_TRIS` batches).

### Phase 2 — Existing Blood `v0.0.25` `pkg/ui` and `ScriptUnit` runtime parity (stateless/`Copy`-safe)

5. **`ui.canvas` stroke styling and local pointer/drag callbacks ([src/node_runtime.blood](../../../../src/node_runtime.blood), [src/script_bridge.blood](../../../../src/script_bridge.blood), [src/view.blood](../../../../src/view.blood)):**
   - Added `@derive(Copy, Eq) UiCanvasStroke` plumbing `width`, `color`, `dashPeriod`, `dashDuty`, `s0`, `s1`, and `drift` (`"still"` or `{ kind: "slide" | "fill" | "breathe" | "spin", periodMs?, low?, radPerSec? }` mapping to `ui.canvas.Drift`) into `ui.canvas.StrokeStyle`.
   - Added `onPointer` / `onDrag` callbacks on `ui.canvas` backed by `View.on_input` / `View.on_drag` with a `Copy` `ActionPayload.Pointer { phase: u8, x: f32, y: f32 }` variant (`0..3` for `down`/`move`/`up`/`cancel`, `4..7` for `start`/`move`/`end`/`cancel`). In `pkg/ui`, `InputEvent.x`/`y` are already node-local (`ev.x / inv_sc`), while `DragEvent.x`/`y` are window-space (`(ev.x - ev.rect.x) / inv_sc`).
6. **Container `ui.Style` visual parity ([src/node_runtime.blood](../../../../src/node_runtime.blood), [src/script_bridge.blood](../../../../src/script_bridge.blood), [src/view.blood](../../../../src/view.blood)):**
   - Added `UiGradientSpec` (`from`/`to` accepting semantic `"$..."` tokens, `vertical`, `rimAlpha`), `shadow` (`blur`, `dy`, `alpha` or flat `shadowBlur`/`shadowDy`/`shadowAlpha`), `hoverBorder` / `pressedBorder` / `hoverColor` / `pressedColor`, per-corner `radii` (`ui.CornerRadii`), and opt-in motion flags (`animate`, `fadeEnter`, `fadeExit`) in `make_surface_container_style`.
7. **`ScriptUnit` timer polling and viewport resize signal ([src/content.blood](../../../../src/content.blood), [src/node_runtime.blood](../../../../src/node_runtime.blood), [src/host.blood](../../../../src/host.blood), [src/main.blood](../../../../src/main.blood), [src/script_bridge.blood](../../../../src/script_bridge.blood)):**
   - Added `origin_ms`, `next_deadline_ms`, and `has_viewport_listeners` on `ScriptUnit`, extended `next_timer_wake_ms`, synced `__hippo_set_now` across unit calls, and added `poll_unit_timers` invoked alongside `poll_node_vms` in `HostState.poll_frame` (zero work when idle or empty workspace).
   - Added `HostMsg.ViewportChanged`, subscribed to `ui.app.Shell.on_change` in [src/main.blood](../../../../src/main.blood), exposed `@app/camera.viewportChanged`, and fired `units_fire_viewport_changed` only for live units with active listeners when viewport dimensions change.
8. **Narrow write-only `@app/clipboard` ([src/script_bridge.blood](../../../../src/script_bridge.blood), [src/host.blood](../../../../src/host.blood), [src/main.blood](../../../../src/main.blood)):**
   - Exposed Content/Extension-scoped `clipboard.writeText(text)` (bounded to `MAX_CLIPBOARD_WRITE_BYTES = 65_536`, rejecting empty/oversized input and throwing in `NodeVm` scope), drained through `HostState.pending_clipboard_text` into `runner.with_window(ui.app.MAIN) { mut win => win.clipboard_write(...) }`.

### Tests and doc alignment

- Added unit test in [src/node_runtime.blood](../../../../src/node_runtime.blood), headless `ui.Scene` test in [src/view.blood](../../../../src/view.blood), and end-to-end PsychoScript test in [src/psychoscript_tests.blood](../../../../src/psychoscript_tests.blood) (plus refreshed `sp_aid` after `p.btn` re-render in the existing `"godot-inspired ui primitives end-to-end"` test since stale overlay action IDs are now properly purged).
- Synced [docs/specs/scripting.md](../../../../docs/specs/scripting.md), [docs/internals/script-runtime.md](../../../../docs/internals/script-runtime.md), and [docs/history/changelog.md](../../../../docs/history/changelog.md).

## Alternatives considered

- **Migrate `ui.input` to stateful `View.field` / `View.text_field` in this proposal** — strongest case: delivers native text selection, copy/paste, arrow-key navigation, and IME in one pass. Rejected because (as recorded in [2026-12-27-rune-ui-native-blood-bridge.md](2026-12-27-rune-ui-native-blood-bridge.md)) it requires a new generation-scoped `WidgetStateBook` lifecycle and non-`Copy` string payload plumbing; better tracked in a dedicated follow-up note.
- **Add virtualized `ui.list` (`View.list` / `VList` / `ListAt.sticky`) and subtree `overlays.patchSurface` now** — strongest case: solves `scrollTo`, sticky headers, and partial overlay updates for very large documents. Rejected for this pass to keep the proposal atomic and avoid introducing host-retained `VList` scroll-controller state before a concrete large-list extension requires it.
- **Expose clipboard read (`clipboard.readText`) alongside write** — strongest case: lets scripts implement custom paste workflows. Rejected because clipboard read creates an ambient data-exfiltration vector for sandboxed `caps: []` scripts; write-only covers copy buttons safely.
- **Register OS-specific custom serif fonts via `Runner.set_fonts` or fork upstream `pkg/ui` for `flex-wrap` / inline rich text** — strongest case: closer visual/layout parity with CSS/HTML. Rejected because system font availability varies across Linux/macOS environments and `pkg/ui` stays pinned cleanly via `package.lock` (`.Blood` source) with zero upstream fork maintenance.
- **Split Phase 1 and Phase 2 into two separate notes immediately** — strongest case: smallest possible diff per note. Rejected because both phases evolve the same `UiSurfaceNode` -> `script_bridge.blood` -> `view.blood` contract; structuring `Decision` into two phases allowed approving both together cleanly.

## Consequences

- **Benefit:** Unlocks real typography hierarchy and monospace styling, fixes inline `input`/`canvas` flow and the overlay action-closure leak, raises truncation caps, and exposes interactive dashed/animated canvases, linear gradients/shadows/transitions, extension timers, viewport resize notifications, and safe write-only clipboard copy—all generically for every PsychoScript tool/extension while preserving the microkernel, empty-workspace, and `caps: []` invariants.
- **Cost / trade-off:** Expands `UiSurfaceNode`, `UiCanvasStroke`, and `ActionPayload` (while keeping `HostMsg` `Copy`); adds `ScriptUnit` timer deadline bookkeeping and a narrow write-only clipboard queue. Document-layout gaps inherited from `pkg/ui` itself (`flex-wrap`, inline rich text spans, selectable read-only `View.text`, per-side/dashed borders, general `View.scroll` `scrollTo`/sticky, Linux backdrop blur) remain outside host scope.
- **Verification:** `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; only the 4 pre-existing upstream advice items in `vendor/psychoscript/`), and `blood test 'hippocompass.' --engine native` (`87/87` passed, `0` failed) all pass.
