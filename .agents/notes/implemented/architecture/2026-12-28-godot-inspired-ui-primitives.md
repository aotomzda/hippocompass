---
status: implemented
category: architecture
topic: Godot-inspired UI primitives (mouseFilter, theme tokens, grid/split constraints, widget focus)
scope:
  - "src/node_runtime.blood"
  - "src/script_bridge.blood"
  - "src/view.blood"
  - "src/host.blood"
  - "src/main.blood"
  - "src/psychoscript_tests.blood"
  - "scripts/nodes/help-button/init.js"
  - "scripts/extensions/composer/init.js"
  - "docs/specs/scripting.md"
  - "docs/internals/script-runtime.md"
  - "docs/history/changelog.md"
decided: 2026-12-28
supersedes: []
---

# Godot-inspired UI primitives (`mouseFilter`, theme tokens, grid/split constraints, widget focus)

## Problem

Comparing Hippocompass's `@rune/ui` surface bridge ([src/node_runtime.blood](../../../../src/node_runtime.blood), [src/script_bridge.blood](../../../../src/script_bridge.blood), [src/view.blood](../../../../src/view.blood)) against Godot's `Control`/`Container`/`Theme`/focus model highlighted four concrete UI gaps:

1. **Overlay-only pointer blocking:** `blocksInput` lives on the whole `OverlayEntry` ([src/overlays.blood](../../../../src/overlays.blood)), not on individual surface nodes. Non-modal floating panels such as `composer` and `help-button` set `blocksInput: false` so clicks reach the canvas, which lets dead background area *inside* a panel leak clicks through and start an ink stroke.
2. **Hardcoded colors on custom surfaces:** `ui.kit` widgets respect `ui.tokens.Theme` (`Dark`/`Light`), whereas custom `ui.box`/`ui.text`/container surfaces require raw hex colors (e.g. `#22252c` and `#ebeef4` in [scripts/nodes/help-button/init.js](../../../../scripts/nodes/help-button/init.js)) instead of resolving semantic theme tokens.
3. **Missing native box constraints, grid tracks, and split panes:** `pkg/ui` already exposes `ui.Box.{min_w, max_w, min_h, max_h}` and `View.grid` with `GridTrack.{Fixed, Fr, Auto}`, but `@rune/ui` and `UiSurfaceNode` do not expose min/max constraints, proportional multi-column grids, or draggable split panes.
4. **Text-only keyboard focus:** Host keyboard focus currently covers only `FocusedTextInput` (`ui.input` in [src/host.blood](../../../../src/host.blood)), with no general widget focus ring, `focusMode`, or `Tab`/`Shift+Tab` + `Enter`/`Space` keyboard navigation across buttons and controls inside overlays.

Allowed scope boundary: the user explicitly requested drafting and implementing all 4 of these enhancements together. Scope covers extending `UiSurfaceNode`, `@rune/ui` shims, `src/view.blood` rendering/input handling, and `HostState` focus traversal; updating [scripts/nodes/help-button/init.js](../../../../scripts/nodes/help-button/init.js) (semantic theme tokens) and [scripts/extensions/composer/init.js](../../../../scripts/extensions/composer/init.js) (`mouseFilter: "stop"` on its panel and `"ignore"` on its hint); adding unit, headless `ui.Scene`, and end-to-end PsychoScript tests; and mechanically syncing living docs and changelog. Upstream `pkg/ui` remains untouched, the 7-kind `RootScene` taxonomy is unchanged, and full Godot-style `StyleBox` editors, custom script `_draw()` callbacks, and 4-way geometric focus-neighbor graphs remain out of scope.

## Decision

1. **Per-node `mouseFilter` (`"auto" | "stop" | "pass" | "ignore"`):**
   - Add `UiMouseFilter` (`Auto`, `Stop`, `Pass`, `Ignore`) on `UiSurfaceNode` ([src/node_runtime.blood](../../../../src/node_runtime.blood)) and parse `mouseFilter` on `@rune/ui` containers, boxes, text, canvas, and input nodes ([src/script_bridge.blood](../../../../src/script_bridge.blood)).
   - In [src/view.blood](../../../../src/view.blood), apply `apply_surface_mouse_filter` immediately after each closed container/widget (because `pkg/ui`'s `View.on_input` attaches to `v.last_closed`), and for pinned `.Box` containers emit `"box"` as a sibling before `surf.children` so children stay direct children of `key`:
     - `Auto`: preserves existing behavior (100% backward compatible).
     - `Stop`: attaches a pointer-absorbing `v.on_input` handler (`.Down`/`.Move`/`.Up`/`.Wheel` → `.Take`) so dead background absorbs pointer events while child interactive controls still receive them first.
     - `Pass`: leaves non-consumed events bubbling up to ancestors.
     - `Ignore`: emits `v.decorative()` so events pass straight through to underlying controls or canvas.
   - Update [scripts/extensions/composer/init.js](../../../../scripts/extensions/composer/init.js) so `composer.panel` declares `mouseFilter: "stop"` and `composer.hint` declares `mouseFilter: "ignore"` while `composer.root` remains pass-through.

2. **Semantic theme tokens (`UiColorSpec`):**
   - Replace raw `Option<ui.Color>` visual fields (`fill`, `hover_bg`, `pressed_bg`, `border`, `text_color`) on `UiSurfaceNode` with `Option<UiColorSpec>` (`Literal { color: ui.Color }` | `Token { token: UiColorToken }`).
   - Accept either hex strings (`"#rrggbb"` / `"#rrggbbaa"`, backward compatible) or semantic `"$..."` token strings: `"$bg"`, `"$surface"`, `"$surface.sunken"`, `"$surface.base"`, `"$surface.raised"`, `"$surface.overlay"`, `"$surface.selected"`, `"$surface.hover"`, `"$surface.pressed"`, `"$border"`, `"$text"`, `"$muted"`, `"$subtle"`, `"$accent"`, `"$link"`, `"$ok"`, `"$warn"`, `"$danger"`.
   - Resolve tokens at draw time in [src/view.blood](../../../../src/view.blood) against `cur_theme: ui.tokens.Theme` using Blood's native `ui.Theme.dark()`/`light()` and `ui.tokens.Theme.{tone, ink}` (resolving `.Accent` from `theme.ink(.Accent)` so dark and light accents stay distinct) — zero JS VM re-entry on dark/light theme flips or subtree `theme` overrides.
   - Update [scripts/nodes/help-button/init.js](../../../../scripts/nodes/help-button/init.js) to use semantic tokens (`fill: "$surface.overlay"`, `hoverBg: "$surface.selected"`, `pressedBg: "$surface.raised"`, `border: "$border"`, `color: "$text"`).

3. **Box constraints (`minW`/`maxW`/`minH`/`maxH`), `ui.grid`, and `ui.split`:**
   - Add `min_w`, `max_w`, `min_h`, `max_h` to `UiSurfaceNode` (sanitizing negative/non-finite values to `0.0`) and wire them into `ui.Box.{min_w, max_w, min_h, max_h}` (scaled by `lt.scale`) across `Row`, `Col`, `Stack`, `Scroll`, `Grid`, `Split`, and `Box`.
   - Add `UiSurfaceKind.Grid` + `UiGridTrack` (`Fixed { pt }`, `Fr { n }`, `Auto`) and `@rune/ui` `ui.grid({ cols: [120, "1fr", "2fr", "auto"], gap?, pad?, ... }, children)` backed directly by `pkg/ui`'s native `v.grid(key, b, tracks)`.
   - Add `UiSurfaceKind.Split` and `@rune/ui` `ui.split({ orientation?: "horizontal" | "vertical", ratio?, minRatio?, maxRatio?, grabberSize?, onChange? }, [first, second])` rendering two proportional panes separated by a draggable grabber that reports ratios clamped to `[minRatio, maxRatio]` within `[0.05, 0.95]` via `ActionPayload.Number { value: ratio }`.

4. **General widget focus & `Tab` / `Shift+Tab` keyboard navigation (`src/host.blood`, `src/view.blood`, `src/main.blood`, `src/node_runtime.blood`):**
   - Add `UiFocusMode` (`Auto`, `All`, `Click`, `None`) on `UiSurfaceNode`. Under `Auto`, `Input`, `role_button` `Box`, `KitButton`, `Switch`, `Checkbox`, `Tabs`, `Segments`, `Slider`, `Select`, and `Accordion` default to `All` when `!disabled`; non-interactive nodes default to `None`.
   - Generalize `HostState.focused_text_input: Option<FocusedTextInput>` into `HostState.focused_widget: Option<FocusedWidget>` (`TextInput { input }` | `Control { control: FocusedControl }`) with `focused_text_input_copy()`, `focus_control()`, and `handle_focused_key(key, mods: KeyMods, now_ms)` so existing text-editing behavior and the reserved `"text"` context stay strictly scoped to `TextInput`.
   - Implement deterministic pre-order focus traversal across overlays and live surfaces: `Tab` / `Shift+Tab` cycles forward/backward with wrap-around; `Enter` / `Space` activates focused controls via `action_id` (and `toggle_bool` when applicable); `Escape` clears widget focus before falling through to modal overlay dismissal; outside primary click clears widget focus.
   - Render a `$accent` focus ring (`2.0` pt border) around the currently focused widget in [src/view.blood](../../../../src/view.blood).

5. **Tests & mechanical doc alignment:**
   - Unit and headless `ui.Scene` tests in [src/node_runtime.blood](../../../../src/node_runtime.blood) and [src/view.blood](../../../../src/view.blood) covering `parse_ui_surface_json`, `mouseFilter` (`"stop"` vs `"ignore"`), semantic token resolution under Dark/Light and subtree `theme: "light"` override, `minW`/`maxW`/`minH`/`maxH` + `ui.grid` `Fr` track layout + `ui.split` grabber drag ratio clamping, and `Tab`/`Shift+Tab`/`Escape` focus traversal + focus ring.
   - End-to-end PsychoScript test in [src/psychoscript_tests.blood](../../../../src/psychoscript_tests.blood) covering shipped `composer` `mouseFilter`, shipped `help-button` semantic tokens, `ui.grid`/`ui.split` round-trip, `Tab`/`Enter` JS activation, and split `ActionPayload.Number`.
   - Mechanically synced [docs/specs/scripting.md](../../../../docs/specs/scripting.md), [docs/internals/script-runtime.md](../../../../docs/internals/script-runtime.md), and [docs/history/changelog.md](../../../../docs/history/changelog.md).

## Alternatives considered

- **Patch upstream `pkg/ui` to add CSS-style `flex-grow` on `Row`/`Col` and a native `Split` widget** — strongest case: arbitrary weighted flex inside `Row`/`Col` without using `Grid`. Rejected because `pkg/ui` is pinned cleanly to Blood `v0.0.25` via `package.lock` (`.Blood` source) and already ships native `View.grid` with `GridTrack.Fr` and `Box.{min_w, max_w, min_h, max_h}`, covering weighted splits and constraints with zero upstream fork maintenance.
- **Build a full Godot-style mutable `Theme` resource tree and `StyleBox` override engine in JS** — strongest case: complete runtime skinning parity with Godot. Rejected because Hippocompass's `UiSurfaceNode` trees are pure data rendered into Blood's `ui.tokens.Theme` + `ui.Theme`; lightweight `"$token"` strings resolved at draw time provide instant dark/light theme cascades with zero heap or bridge overhead.
- **Implement full 4-way geometric arrow-key focus-neighbor graphs (Godot `focus_neighbor_*`)** — strongest case: full gamepad/D-pad spatial navigation. Rejected for this pass because Hippocompass is a desktop 2D canvas workspace where `Tab`/`Shift+Tab` + `Enter`/`Space` + `Escape` cover overlay keyboard ergonomics cleanly while leaving spatial arrow routing for a follow-up pass if needed.
- **Split the 4 features into 4 separate proposals** — strongest case: smaller individual diffs. Rejected because the user explicitly requested a single proposal covering all 4 capabilities, and they all share the `UiSurfaceNode` → `script_bridge.blood` → `view.blood` surface pipeline.

## Consequences

- **Benefit:** Eliminates floating-panel click leak onto the canvas (`mouseFilter: "stop"`), makes custom scripted UI automatically dark/light theme-aware without VM re-entry (`"$token"` colors), unlocks native constrained/grid/split layouts via `pkg/ui`'s existing layout engine, and adds keyboard `Tab`/`Enter`/`Space` accessibility across overlay widgets.
- **Cost / trade-off:** Slightly larger `UiSurfaceNode` descriptor struct (`min_w`/`max_w`/`min_h`/`max_h`, `mouse_filter`, `focus_mode`, `UiColorSpec`, `grid_cols`, split ratio fields) and moderate complexity in `HostState` focus traversal and `ui.split` grabber drag handling; `Row`/`Col` remain `Fixed`/`Fill`/`Hug` (weighted tracks require `ui.grid` or `ui.split`), and `pkg/ui` `Mark.input` skips `Kind.Scroll` containers so `mouseFilter: "stop"` applies to non-`Scroll` containers/widgets.
- **Verification:** `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; only the 4 pre-existing upstream advice items in `vendor/psychoscript/`), `blood test 'hippocompass.' --engine native` (`80/80` passed), and `python3 .agents/skills/agent-notes/scripts/agent_notes.py validate --root .`.
