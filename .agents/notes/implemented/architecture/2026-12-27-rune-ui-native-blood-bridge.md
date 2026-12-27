---
status: implemented
category: architecture
topic: Bridge @rune/ui descriptors to native Blood ui.View layouts and ui.kit controls
scope:
  - "src/script_bridge.blood"
  - "src/node_runtime.blood"
  - "src/view.blood"
  - "src/main.blood"
  - "src/extensions.blood"
  - "src/perf_tests.blood"
  - "src/psychoscript_tests.blood"
  - "docs/specs/scripting.md"
  - "docs/internals/script-runtime.md"
  - "docs/history/changelog.md"
decided: 2026-12-27
supersedes: []
---

# Bridge `@rune/ui` descriptors to native Blood `ui.View` layouts and `ui.kit` controls

## Problem

The user asked how to bridge the PsychoScript VM with Blood's native UI elements and approved a proposal to extend the declarative `@rune/ui` surface bridge.

Previously, `@rune/ui` ([src/script_bridge.blood](../../../../src/script_bridge.blood)) only exposed five descriptor primitives (`box`, `text`, `button`, `input`, `canvas`), and `draw_surface_node_impl` ([src/view.blood](../../../../src/view.blood)) lowered them using absolute `pin` offsets into `v.stack`, `v.col`, `v.rect`, `v.label`, `v.button_box`, and `v.canvas_static`. Meanwhile, Blood's locked `ui` package (`v0.0.24`) shipped native GPU-rendered flex/scroll layout containers, paint-only hover/press styles, `ui.tokens.Theme`, and accessible `ui.kit` controls that scripts could not access. `HostMsg.ElementAction` and `HostMsg.OverlayAction` also carried only `action_id: u64`, and `HostMsg` needed to remain `@derive(Copy)` (per [2026-12-27-text-input-primitive-and-composer.md](../feature/2026-12-27-text-input-primitive-and-composer.md)).

## Decision

Extended the declarative `@rune/ui` → `UiSurfaceNode` → `ui.View` / `ui.kit` bridge while preserving backward compatibility with existing `pin`-positioned surfaces and `ui.input`:

1. **Generic `Copy` scalar `ActionPayload` (`src/node_runtime.blood`, `src/view.blood`, `src/main.blood`, `src/extensions.blood`):**
   - Added `@derive(Copy, Eq, Show) pub enum ActionPayload { None, Bool { value: bool }, Index { value: u64 }, Number { value: f32 } }` with `ActionPayload.to_json_arg`, carried on `HostMsg.ElementAction` and `HostMsg.OverlayAction` (keeping `HostMsg` `@derive(Copy)`).
   - Routed scalar payloads through `invoke_element_action_with_payload` / `invoke_overlay_action_with_payload` / `invoke_extension_element_action_raw` into `__hippo_invoke_action(nodeId, actionId, payload)`, replacing the redundant `invoke_element_action` wrapper.
2. **Native `ui.View` flex & scroll layout (`src/script_bridge.blood`, `src/node_runtime.blood`, `src/view.blood`):**
   - Added `UiSurfaceKind` container variants `Row`, `Col`, `Stack`, `Scroll` and layout/style fields (`w_mode`/`h_mode`, `gap`, `pad`/`pad_x`/`pad_y`, `align`, `justify`, `hover_bg`, `pressed_bg`, `opacity`, `clip_children`, `theme`) lowered directly to `v.row`, `v.col`, `v.stack`, `v.scroll` with `ui.Box` and paint-only `ui.Style`.
   - Added flow-aware child rendering (`draw_surface_node_flow`) so `Text` and widgets inside flex/scroll containers participate in native flex layout while top-level `pin` / overlay `anchorX`/`anchorY` offsets remain supported.
3. **19 stateless/controlled `ui.kit` widgets (`src/script_bridge.blood`, `src/node_runtime.blood`, `src/view.blood`):**
   - Added `@rune/ui` constructors and `draw_surface_widget_body` arms backed by `ui.tokens.Theme` (inherited from `s.system_dark` or overridden per subtree via `theme: "dark" | "light"`): `kitButton`, `switch`, `checkbox`, `radioGroup`, `slider`, `segments`, `tabs`, `select`, `progress`, `meter`, `spinner`, `badge`, `callout`, `divider`, `card`, `accordion`, plus screen-space-only (`is_overlay == true`) `dialog`, `drawer`, and `popover`.
4. **Tests & docs (`src/view.blood`, `src/psychoscript_tests.blood`, `docs/specs/scripting.md`, `docs/internals/script-runtime.md`, `docs/history/changelog.md`):**
   - Added headless `ui.Scene` rendering test (`"headless ui native layout and ui.kit bridge rendering"`) and end-to-end PsychoScript `ActionPayload` (`None`, `Bool`, `Index`, `Number`) round-trip test (`"rune ui native layout, kit widgets, and ActionPayload round-trip"`).

## Alternatives considered

- **Expose imperative Blood `View` calls directly to PsychoScript via `__hc` on every frame:**
  - *Strongest case:* Gives scripts 1:1 access to every `ui.View` method without maintaining a `UiSurfaceNode` intermediate representation.
  - *Why rejected:* Violates the zero-per-frame VM re-entry invariant, would leak frame-scoped `ui.StyleId` / linear `ui.Group` handles across the JSON boundary, and breaks `Element` surface caching and probe pruning.
- **Include host-retained stateful widgets (`v.text_field` replacement, `v.editor`/`SharedDocument`, `ToastQueue`, `TooltipState`, `MenuState`) in the same change:**
  - *Strongest case:* Unlocks native IME, rich selection, and hover-delay tooltips in one pass.
  - *Why rejected:* Requires a new generation-scoped `WidgetStateBook` lifecycle and non-`Copy` string payload routing; deferred to a focused follow-up.
- **Expose `ui.app` multi-window (`FloatingPanel` / `OverlayHud`) in `@app/overlays` now:**
  - *Strongest case:* Lets extensions detach toolbars into separate OS windows.
  - *Why rejected:* Requires multi-window `Runner` state routing and per-window focus/close lifecycle handling in `src/main.blood`, outside the core VM-to-native-UI element bridge.

## Consequences

- **Benefits:**
  - PsychoScript extensions and content units gain native Blood flex/scroll layout, `ui.tokens` Dark/Light theming, and 19 accessible `ui.kit` controls with native GPU hover/press states, drag scrubbing, and spring animations while keeping zero per-frame VM calls.
  - Generic `Copy` `ActionPayload` removes per-widget `HostMsg` boilerplate for scalar controls.
  - Existing `ui.box`/`ui.text`/`ui.button`/`ui.input`/`ui.canvas` surfaces and the default empty workspace remain untouched.
- **Costs / trade-offs:**
  - `UiSurfaceNode` carries additional optional fields, and `ui.kit` controls inherit upstream `pkg/ui/kit` limitations (fixed theme colors, no `disabled` flag on `checkbox`/`radio`/`switch`, viewport-edge-aligned `popover`, and no AT-SPI/Wayland IME on Linux).
  - Stateful native widgets (`v.editor`, `ToastQueue`, `TooltipState`, `MenuState`) remain deferred to a follow-up proposal.
- **Verification:** `blood check .`, `blood lint .` (0 findings in `src/*.blood`), and `blood test 'hippocompass.' --engine native` (`67/67` passed, `0` failed) all pass.
