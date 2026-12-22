# Input and tools

**Target design** — agreed direction, not implemented. The current host has no generic input/tool layer or editor session state; see [Current M1 state and workaround](#current-m1-state-and-workaround).

## Tool/input layer

- Host-owned layer/controller above the scene/viewport. It is **not** a node and is separate from node lifecycle.
- Tools/controllers (native or scripted) are behaviors that read node IDs, state, and bounds and issue host commands.
- Global editor gestures (pan/zoom, tool selection, hold-left menu trigger, and similar) belong here; nodes keep local UI interactions.

## Input precedence

1. UI/menus first.
2. Editor tool layer/active tools.
3. Content/local node handlers if the event is passed through.

## Ownership and session state

- Tools do not own node state; nodes do not own global input policy.
- Selection, focus, and active tool are editor session state referencing node IDs.
- Hooks/extensions belong under this tool/input boundary rather than as content workarounds.

## Runtime vs editor input

- Keep editing/extended tool input separate from runtime/gameplay-style input if that separation is useful.
- Content/local node handlers only see events passed through to them, never raw global editor input. Gameplay runtime is not over-designed here.

## Current M1 state and workaround

- **Implemented M1:** the host handles viewport pan/zoom/magnify and optional direct wheel input hooks directly; there is no generic input/tool layer or session state yet, and content never receives raw input.
- The existing proof hold-left placeholder menu in `scripts/proof/init.js` uses a transparent world-space `proof.surface` with an `onDrag` workaround (finite extent) because content has no global input hook. This is a temporary script workaround, to be replaced when the host tool/input layer owns global gestures (hold-left menu trigger). It is explicitly **not** implemented target behavior.
- See [Architecture](../architecture.md) and [Scripting](../scripting.md) for the implemented input/hook contracts.

## Scope

2D only; no 3D navigation or tool design.
