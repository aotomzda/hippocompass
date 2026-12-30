---
status: implemented
category: feature
topic: narrow-window auto-close toggle for menu panel and passive overlay outside-press hook
scope:
  - "src/overlays.blood"
  - "src/script_bridge.blood"
  - "src/host.blood"
  - "scripts/nodes/menu-button/init.js"
  - "src/psychoscript_tests.blood"
decided: 2026-12-30
supersedes: []
---

# Narrow-window auto-close toggle for menu panel

## Problem

The user requested: "I want to have a toggle to change the menu panel behaviour: if the window is smaller than certain width, auto close the menu panel when clikc on the canvas."

Aligned behavior:
- Default viewport width threshold: `900 px` (configurable via `props.autoCloseWidth`).
- Default toggle state: enabled (`props.autoCloseNarrow: true`, toggleable inside the menu panel, preserved across reloads via `saveHotState`/`loadHotState`).
- Dismissal semantics: passive on primary pointer press on the canvas (closes immediately on click or stroke start without consuming the canvas press).

Allowed scope: add a generic, reusable passive outside-press hook to `@app/overlays` (keeping `src/*.blood` free of `menu-button`-specific logic) and wire the toggle/behavior in `scripts/nodes/menu-button/init.js` with tests.

## Decision

Split the change into a thin host capability and a script-side menu feature:

1. **Generic `@app/overlays` `onOutsidePress` hook (`src/overlays.blood`, `src/script_bridge.blood`, `src/host.blood`):**
   - Add `outside_press_action_id: Option<u64> = .None` to `OverlayEntry` (default `.None`, preserving all existing overlays and empty-workspace invariants).
   - In `script_bridge.blood`, register optional `o.onOutsidePress` in the overlay's JS action bucket (`__overlayActionIds[id]`), pass `outsidePressActionId` on `overlays.open`, and roll it back on open failure or clear it on close.
   - In `HostState.handle_pointer_down_at`, on `.Primary` presses on the canvas (alongside existing passive `state.tools.menu` outside-press dismissal), collect and invoke any open overlay's `outside_press_action_id` without consuming the pointer press. Fast-path to zero allocation and zero VM calls when no open overlay sets `outside_press_action_id`.

2. **Menu panel toggle & narrow-width auto-close (`scripts/nodes/menu-button/init.js`):**
   - Add default props `autoCloseNarrow: true` and `autoCloseWidth: 900` (normalized safely with finite/positive validation).
   - Add a compact `ui.switch` (`key: "menu.view.autoClose"`, label `"Auto-close (<" + Math.round(cfg.autoCloseWidth) + "px)"`) in the **View** section of the menu body.
   - Attach `onOutsidePress: () => setOpen(false)` on `overlays.open(...)` only when `isOpen && autoCloseNarrow && vw < activeCfg.autoCloseWidth`.
   - Update `camera.viewportChanged` handler to re-render when `isOpen` and the viewport crosses the `autoCloseWidth` threshold so `onOutsidePress` arms/disarms dynamically on window resize.
   - Persist `autoCloseNarrow` alongside `open` in `saveHotState`/`loadHotState`.

## Alternatives considered

- **Hardcode `menu-button` dismissal in `src/host.blood`** — strongest case: fewer lines across fewer files. Rejected because it violates the microkernel invariant (keeping app-/node-specific logic out of `src/*.blood`).
- **Auto-remove the overlay directly on `dismissOnOutside` without calling JS** — strongest case: avoids a VM call on press. Rejected because `menu-button` keeps its overlay mounted in the collapsed hamburger state (`ui.morphPanel` with `open: false`), so removing the overlay would hide the menu button itself instead of collapsing the panel.
- **Hijack `primary.click` via keymap or overlay scrim** — strongest case: pure script-side with zero host changes. Rejected because a scrim or keymap hijack consumes or interferes with canvas drawing/selection on the same press instead of dismissing passively.

## Consequences

- **Benefit:** Narrow viewports keep more canvas space unobstructed while drawing/clicking; the user can toggle the behavior live in the menu; other non-modal overlays can reuse `onOutsidePress` generically.
- **Cost / trade-off:** Adds one optional field on `OverlayEntry` and one passive check on `.Primary` canvas press (zero VM work when no overlay opts in). Host Blood changes require `blood check .`, `blood lint .`, and `blood test 'hippocompass.' --engine native`.
- **Verification:** `node --check scripts/nodes/menu-button/init.js` passed; `blood check .` (`ok: check`); `blood lint .` (0 findings in `src/*.blood`; 4 pre-existing upstream `advice` items in `vendor/psychoscript/`); `blood test 'hippocompass.' --engine native` (`160/160` passed, including `overlay registry preserves outside_press_action_id across patch, update_surface, and reload` and `menu-button auto-closes passively on canvas press when narrow, respects toggle, resize, and hot state`); `blood build --dev` (`ok: built hippocompass.main -> hippocompass`).
