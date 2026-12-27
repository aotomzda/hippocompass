---
status: implemented
category: feature
topic: host hold-left menu overlay
scope:
  - "crates/host/src/tools.rs"
  - "crates/host/src/view.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/tests/tools.rs"
  - "docs/architecture.md"
  - "docs/scripting.md"
decided: 2026-12-23
supersedes: []
superseded_by: []
---

# Host hold-left menu overlay

## Problem

The left-button hold placeholder menu was a proof-owned surface/menu workaround. A host-owned menu needs consistent global hold gestures, host UI overlay behavior over any content, and no default UI when closed.

## Decision

The hold-left menu is host editor UI rendered topmost in the view, not a scene node. It opens on a stationary primary mouse hold (350 ms delay, 6 pt click slop, mouse pointer kinds) through Rune's ancestor long-press resolution; the viewport attaches the long-press gesture only while the native `hold-menu` tool is active, so an inactive tool does not suppress or cancel ordinary content presses or scripted long-press dispatch. While active, active scripted tools receive `long_press` first and a consuming handler suppresses the menu.

The menu has fixed keys, roles, and labels: `editor.menu` (role `menu`, label `Tool menu`), `editor.menu.item1`, and `editor.menu.item2` (role `menuitem`, labels `Placeholder item 1`/`Placeholder item 2`). Its world-anchored geometry is 190x84 pt at the open zoom (divided by zoom), offset +12 pt from the pointer world point, clamped inside the visible world with an 8 pt margin and centered along an axis when larger than the visible range. The world rect stays fixed across later pan/zoom; `MenuState::screen_layout` maps it through the current transform and scales padding/gap/item/radius/border/text proportionally to current/open zoom. Releasing keeps the menu open. An outside primary mouse press closes it passively via `on_any_press` without consuming the press; outside content presses stay usable. Padding presses are consumed locally and keep the menu open; item clicks consume the press, log `tool:menu:item1`/`tool:menu:item2`, and close the menu. A slow press/hold on the menu stays local through an inert long-press handler and still activates the item on release. A long hold over the proof button opens the menu and suppresses that held proof press; a quick proof press still increments. The proof renders no `proof.surface` or `proof.menu`; menu state is host UI, scripts cannot customize it, and no config keys are interpreted. See [architecture](../../../../docs/specs/architecture.md) and [scripting](../../../../docs/specs/scripting.md).

## Alternatives considered

- **Keep the proof-owned `proof.surface`/`proof.menu` workaround** — strongest case: no host UI code and the proof already rendered placeholder UI. Rejected because the host owns global gestures and the hold-left menu; the proof workaround is removed.
- **Arm the viewport long-press gesture even while `hold-menu` is inactive** — strongest case: simpler always-armed gesture handling and scripted long-press dispatch. Rejected because an inactive tool must not swallow or cancel ordinary content presses/drags (commit `66ab2ea`).
- **Make the menu a scene node or configurable/scriptable** — strongest case: tree consistency or user/script customization. Rejected for current scope: the menu is host UI, not a node, with fixed labels/items; custom/scripted menus remain deferred in the [roadmap](../../../../docs/planning/roadmap.md).

## Consequences

- **Benefit:** one host-owned menu works over any content, has explicit passive/consuming press rules, and keeps held presses local; proof content does not implement global menu/gesture behavior.
- **Cost / trade-off:** labels/items/geometry are fixed placeholders and not customizable; exact constant/feedback design rationale is unrecorded (open question in the [roadmap](../../../../docs/planning/roadmap.md)); host owns additional UI/gesture tests.
- **Evidence:** commits `2311af3`, `66ab2ea`, `d8e5001`, and `76f2ea4`; `crates/host/tests/tools.rs`.
