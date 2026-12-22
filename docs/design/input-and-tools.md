# Input and tools

**Implemented M2 subset** — current host behavior is described below; items under [Remaining target / deferred](#remaining-target--deferred) are not implemented. See [Architecture](../architecture.md) and [Scripting](../scripting.md) for the implemented input/hook/tool contracts.

## Tool/input layer

- The host owns `ToolLayer` (`crates/host/src/tools.rs`) as a controller above the scene/viewport. It is **not** a scene node and is separate from node lifecycle.
- Built-in native tools, all active by default, are `navigation` (wheel and magnify), `middle-pan` (mouse middle-button hold-drag panning), and `hold-menu` (stationary primary-mouse hold menu). There is no tool catalog and no scripted tool by default.
- Content can register scripted tools through the content-only `@app/tools` capability; they are active by default, owned by the mounted content node, receive monotonically allocated tool ids, and dispatch in registration order after UI/menus and before native tools/hooks (precedence: UI/menus → active scripted tools → native tools/hooks → passed-through content/local handlers).
- Tools do not own node state; nodes do not own global input policy. Tools read `RootScene` snapshots/bounds and issue host/camera/session commands.

## Input precedence

1. **UI/menus first.** The open host menu renders topmost above all scene-node children and consumes its own item/padding presses. Outside primary mouse presses close it passively without consuming the press; short content clicks still reach content controls.
2. **Editor tool layer / active tools.** Active scripted tools run first in registration order for wheel, magnify, drag, and long-press points; the first handler that consumes stops the chain. If no scripted tool consumes, tool/native behavior runs for the point; optional direct input hooks run before the native default where listed below.
3. **Content/local node handlers if the event is passed through.** Quick clicks and ordinary primary presses/drags reach content controls; mounted content never receives raw global input.

Point-specific implemented rules:

- **Wheel:** active scripted tools → optional direct input hooks → native default wheel policy once, but the native default runs only when the `navigation` tool is active. If `navigation` is inactive, hooks still run (hooks-only) with no native fallback. Hook consumption skips the native default.
- **Magnify:** active scripted tools → native magnify zoom only when `navigation` is active.
- **Drag:** an existing capture routes Move/Up to the captured tool first; otherwise active scripted tools see `down` first and the first consuming tool sets `ToolDrag` capture. If no scripted tool consumes, the native `middle-pan` tool starts only for mouse middle-button non-touch drags. Primary/right/secondary/other buttons and touch/stylus/pen drags do not pan natively; primary drags remain available to content/scripted tools.
- **Long press:** dispatch is gated by the native `hold-menu` tool being active and a mouse pointer. Active scripted tools receive `long_press` first; a consuming handler suppresses the host menu; otherwise the host menu opens. Inactive `hold-menu` disables the viewport long-press gesture entirely, so scripted long-press handlers are not called and content presses are not suppressed.

## Ownership and session state

- `EditorSession` holds `active_tool` (defaults to `Some(navigation)`), `selected_node`, `focused_node`, and `capture`.
- Host APIs include tool listing/lookup, selecting a tool by name, setting the active tool, activating/deactivating, `select_node`/`focus_node`, and capture set/release. Active-tool and activation APIs validate tool ids/names; selection/focus validate node ids against `RootScene` when set (null clears).
- Capture kinds are `Pan` (native middle-pan; stores the start camera center) and `ToolDrag` (scripted drag capture). Captured Move/Up route to the captured tool even if that tool is deactivated; pan cancellation restores the start center; Up releases capture and flushes pending camera persistence. Captures and active-tool selections that reference removed scripted tools are cleared/fall back when content generation cleanup removes tools.
- Selection/focus are validated on set but are **not** auto-pruned on general host node detach; content generation cleanup (successful reload/unmount) prunes missing node refs, and candidate reads filter stale references during reload evaluation.

## Hold-left host menu

- A stationary primary-mouse hold opens the host menu after 350 ms with 6 pt movement slop through Rune's ancestor long-press resolution. The handler is attached to the viewport only while `hold-menu` is active; an inactive tool does not suppress ordinary content presses.
- The menu is host editor UI rendered above the scene in screen space from its world-space rect; it is not a scene node. Its keys/roles/labels are fixed: `editor.menu` (role `menu`, label `Tool menu`), `editor.menu.item1`, and `editor.menu.item2` (role `menuitem`, labels `Placeholder item 1` / `Placeholder item 2`). Clicking item 1/2 logs the generic host action `tool:menu:item1`/`tool:menu:item2` and closes the menu.
- Placement uses the earlier placeholder rules: a 190x84 pt rect at the open zoom (world size divided by zoom), offset +12 pt from the pointer, clamped inside the visible world with an 8 pt margin, and centered along an axis when larger than the available range. The world rect stays fixed across later pan/zoom, so the menu is world-anchored and its screen layout maps through the current camera transform and scales with zoom relative to the open zoom.
- Releasing the pointer keeps the menu open. A primary mouse press outside closes it via a passive observer without consuming the press; clicking container padding keeps it open and consumes the press without logging an item action; clicking an item consumes the press and closes it. A slow press/hold on the menu (padding or item) stays local to the menu instead of re-triggering the viewport hold-menu trigger and activates the item on release.
- A long hold over the proof button opens the menu and suppresses that held proof press; a quick proof press still activates normally. The temporary proof `proof.surface`/`proof.menu` workaround is removed.

## Scripted tools (implemented summary)

- Content-only `@app/tools`: `register(name, handlerExportName?)` registers a tool (trimmed unique name <= 64 chars, handler export default `handleToolInput` <= 128 chars) and returns its numeric id or null; `session()` returns `{activeTool, activeTools, selectedNode, focusedNode, capture}` with visible active tool descriptors; `selectNode(id|null)`/`focusNode(id|null)` return boolean and validate through `RootScene`.
- Handlers receive JSON events with `kind`, `toolId`, `toolName`, and point fields for wheel, magnify, drag (`down`/`move`/`up`), and long-press. `true` or `{handled:true}` consumes; `false`, `{handled:false}`, `null`, and `undefined` pass. Invalid results, throws, and missing exports log one deduplicated diagnostic per tool+message (cleared after a successful handler call, not time-windowed) and are treated as a pass without panicking.
- Active tools override hooks/native behavior. Dragging capture, camera continuous-input semantics, node/tool mutations, and reload generation cleanup are detailed in [Scripting](../scripting.md#node-and-tool-capabilities-content-only) and [Reload generation transactions](../scripting.md#reload-generation-transactions).

## Current M2 state

- **Implemented M2 subset:** host-owned `ToolLayer` and `EditorSession`; built-in `navigation`, `middle-pan`, and `hold-menu` tools active by default; active-tool/selection/focus/capture APIs; input precedence with active scripted tools; mouse-only middle-button pan capture; wheel/magnify routing with inactive-navigation hooks-only behavior; host hold-left menu and placement; scripted tool registration/dispatch, drag capture, and long-press gate; proof workaround removed and replaced by host UI.
- **Removed proof workaround:** the temporary root-view hold-left proof surface and proof-owned menu workaround are retired and replaced by the host menu.

## Remaining target / deferred

- Separate runtime/gameplay input layer distinct from editor tools (2D only; no 3D navigation/tools).
- Tool selection UI, shortcut system, custom/scripted menu items, or scripted menu customization; native tool names, menu labels, and menu items are fixed.
- Scripted long-press dispatch while the native `hold-menu` tool is inactive.
- Node/tool catalog or additional native/scripted tool kinds.
- Multiple mounted content nodes/worlds and `Script::watch` watchers.
- Time-windowed scripted tool diagnostics (current dedup is per tool+message for the tool's lifetime).
- Auto-pruning selection/focus on general host node detach beyond content generation cleanup.

## Scope

2D only; no 3D navigation or tool design.
