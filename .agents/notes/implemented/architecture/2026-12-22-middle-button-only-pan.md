---
status: implemented
category: architecture
topic: mouse middle-button-only native pan
scope:
  - "crates/host/src/view.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/tools.rs"
  - "crates/host/tests/input_gestures.rs"
  - "crates/host/tests/tools.rs"
  - "docs/architecture.md"
  - "docs/scripting.md"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# Mouse middle-button-only native pan

## Problem

Native drag panning must coexist with content interaction and scripted tools. Panning on primary drag would steal the pointer gesture reserved for content and tool handlers; non-mouse pointers need explicit handling.

## Decision

Native middle-button pan is the only native drag pan. The viewport opts into `PointerButton::Middle` via `.pointer_buttons([PointerButton::Middle])`; the drag handler requires `button == PointerButton::Middle`, `!touch()`, and `pointer_kind() == PointerKind::Mouse`. On Down, the native `middle-pan` tool captures the start camera center in `EditorSession` (`CaptureKind::Pan`); Move pans by the cumulative viewport delta at current zoom; Up releases capture and flushes persisted state. A middle click without movement is a no-op, and a cancelled drag (including Escape) restores the start center on Up and flushes. Captured Move/Up route to the captured tool even if it is deactivated. Primary, secondary, other mouse buttons, and touch/stylus/pen drags do not pan natively. See [Architecture: Editor policy commands and input conventions](../../../../docs/specs/architecture.md#editor-policy-commands-and-input-conventions).

## Alternatives considered

- **Pan natively on primary drag when no content consumes it** — strongest case: familiar map-style panning from the primary button. Rejected because primary drag is reserved for content/interaction and scripted tools.
- **Pan on any button or pointer kind while navigation is active** — strongest case: consistent panning across devices. Rejected by the native input contract: only mouse middle-button drag pans; other buttons and touch/stylus/pen drags do not pan natively. Exact device-specific rationale is not recorded in the repository (listed as an open question in the [roadmap](../../../../docs/planning/roadmap.md)).

## Consequences

- **Benefit:** primary clicks/drags remain available to content and scripted tools; middle-button pan has explicit capture, cancellation, and persistence behavior.
- **Cost / trade-off:** touch/stylus/pen users get no native drag pan (wheel/trackpad scroll and other input still work); native pan is mouse-only by design and tested across button/pointer variants.
- **Evidence:** commits `8176fbf` and `4503784`; `crates/host/tests/input_gestures.rs`, `crates/host/tests/tools.rs`.
