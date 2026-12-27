---
status: implemented
category: architecture
topic: host tool layer and input precedence
scope:
  - "crates/host/src/tools.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/view.rs"
  - "crates/host/tests/tools.rs"
  - "docs/architecture.md"
  - "docs/scripting.md"
decided: 2026-12-23
supersedes: []
superseded_by: []
---

# Host tool layer and input precedence

## Problem

Global input, tool state, capture routing, and menu behavior need one host-owned layer separate from scene nodes and content so precedence and gesture semantics stay consistent and mounted content never receives raw global input.

## Decision

`ToolLayer` (`crates/host/src/tools.rs`) is a host-owned controller above the scene/viewport, not a scene node, and is independent of node lifecycle. Built-in native tools `navigation` (wheel/magnify), `middle-pan`, and `hold-menu` are active by default; `EditorSession` defaults `active_tool` to `navigation` and holds selected/focused node ids and `capture`. There is no tool catalog. Scripted tools register through content-only `@app/tools`, are active by default, owned by the content node, receive monotonic ids, and dispatch in registration order for wheel, magnify, drag, and long-press before hooks/native behavior (and before the host menu on long press).

Input precedence is UI/menus → active scripted tools → hooks/native tool behavior → passed-through content/local handlers. Wheel runs active scripted tools, then hooks and the native default once only when `navigation` is active; inactive `navigation` runs hooks-only with no native fallback. Magnify runs active scripted tools, then native magnify only when navigation is active. Scripted handlers receive JSON events; `true`/`{handled:true}` consumes, `false`/`{handled:false}`/`null`/`undefined` passes, and invalid results/throws/missing exports log a lifetime-deduplicated diagnostic per tool+message (cleared after a successful handler call) and pass without panicking.

Captures route Move/Up to the captured tool even if deactivated. `CaptureKind::Pan` stores the start camera center and restores it on cancel/Escape; `CaptureKind::ToolDrag` captures a scripted drag through Up and flushes pending camera state on release. Native pan is mouse middle-button-only. Long-press dispatch requires a mouse pointer and active `hold-menu`: scripted `long_press` handlers run first, consumption suppresses the host menu, and inactive `hold-menu` disables scripted long-press dispatch and viewport gesture arming. Tools do not own node state; nodes do not own global input policy; tools read `RootScene` snapshots/bounds and issue host/camera/session commands. Captures/active tool referencing removed scripted tools clear or fall back to navigation during cleanup. See [architecture](../../../../docs/specs/architecture.md), [scripting](../../../../docs/specs/scripting.md), [middle-button-only pan](2026-12-22-middle-button-only-pan.md), and [host hold-left menu](../feature/2026-12-23-host-hold-left-menu.md).

## Alternatives considered

- **Make tools scene nodes in `RootScene`** — strongest case: one node model and lifecycle for tools and scene items. Rejected because `ToolLayer` is a host controller above the scene/viewport, independent of node lifecycle, and tools do not own node state.
- **Keep global gestures and the menu in proof content or route raw input to content** — strongest case: proof-owned UI and no host menu machinery. Rejected because content never receives raw global input and the host owns global gestures and the hold-left menu; the proof menu workaround is removed.
- **Add a tool catalog, tool-selection UI, shortcuts, or scripted/custom menus** — strongest case: discoverable tools and scripted UI extensibility. Not implemented in current scope: no tool catalog, fixed native tool names/menu labels/items, and these remain deferred in the [roadmap](../../../../docs/planning/roadmap.md).

## Consequences

- **Benefit:** one consistent precedence, capture, error, and menu path for input; content stays isolated from raw global events; scripted tools can override hooks/native behavior when they consume.
- **Cost / trade-off:** host owns substantial input/session/capture API surface and edge cases; scripted tools cannot select UI or customize menus, diagnostics are not time-windowed, and one content node is supported.
- **Evidence:** commits `2311af3` and `66ab2ea`; `crates/host/tests/tools.rs`, `crates/host/tests/input_gestures.rs`, `crates/host/tests/input_default.rs`, and `crates/host/tests/extensions_tools.rs`.
