---
status: implemented
category: feature
topic: Generic @rune/ui text input primitive (single-line and multi-line) and reference composer extension
scope:
  - "src/node_runtime.blood"
  - "src/script_bridge.blood"
  - "src/extensions.blood"
  - "src/view.blood"
  - "src/host.blood"
  - "src/main.blood"
  - "src/psychoscript_tests.blood"
  - "scripts/extensions/composer/**"
  - "docs/specs/scripting.md"
  - "docs/history/changelog.md"
decided: 2026-12-27
supersedes: []
---

# Generic `@rune/ui` text input primitive and reference composer extension

## Problem

Hippocompass needed a text input / composer capability consistent with its microkernel architecture: a generic `@rune/ui` text input primitive (`ui.input(...)`) supporting both single-line and multi-line editing across world-space `Element`s and screen-space `@app/overlays`, plus an opt-in reference composer extension demonstrating both a floating screen-space composer bar and spawnable editable world-space canvas text notes.

Previously:

1. `UiSurfaceKind` (`src/node_runtime.blood`) supported only `Box`, `Text`, and `Canvas`; `@rune/ui` (`src/script_bridge.blood`) had no text input primitive.
2. `src/input.blood` reserved the built-in `"text"` context key (suppressing `canvas` shortcuts while editing text), but `HostState.sync_input_contexts` never set `"text"` to `"true"` because no focused text input state existed.
3. `ExtensionUnit` (`src/extensions.blood`) did not cache per-Element `@rune/ui` surfaces or route Element actions, and `invoke_overlay_action` double-wrapped its JSON argument array.

## Decision

1. **`@rune/ui` `ui.input(props)` primitive (`src/script_bridge.blood`, `src/node_runtime.blood`):**
   - Added `UiSurfaceKind.Input` and `value`, `placeholder`, `multiline`, `change_action_id`, and `submit_action_id` fields on `UiSurfaceNode` (`parse_ui_surface_rec`).
   - Added `ui.input({ key?, value?, placeholder?, multiline?, w?, h?, radius?, fill?, border?, borderWidth?, color?, size?, pin?, onChange?, onSubmit? })` in `@rune/ui`, forwarding optional string payloads through `__hippo_invoke_action(nodeId, actionId, payload)` and injecting `nodeId` into `view` in `__hippo_render_export`.
2. **Unified host-managed editing and `"text"` context syncing (`src/host.blood`, `src/view.blood`, `src/main.blood`):**
   - Added `FocusedTextInput` and `HostState.focused_text_input`, syncing built-in `"text"` context (`"true"` while focused, `"false"` otherwise) in `sync_input_contexts()` so canvas shortcuts (`ctrl+z`, `backspace`, `delete`, leader keys) are suppressed while typing.
   - Kept `HostMsg` `@derive(Copy)` (`HostMsg.SurfaceInputFocus`) and handled both single-line (`multiline: false`, `Enter` submits) and multi-line (`multiline: true`, `Enter` inserts `\n`, `Ctrl+Enter` submits) uniformly via UTF-8-aware `apply_text_edit_key` (`Char`, `Space`, `Enter`, `Backspace`, `Delete`, `Left`, `Right`, `Home`, `End`, `Escape` blur) and outside-click/window blur, refreshing live action IDs and values by input key (`lookup_surface_input_by_key`) across overlay/element re-renders.
   - Rendered `UiSurfaceKind.Input` (`draw_script_input`, including multi-line splitting) and nested children of visual `Box` containers in both world-space `Element`s (`draw_element_node`) and screen-space overlays (`draw_overlays`).
3. **Extension-owned world-space `Element` surfaces & reference composer (`src/extensions.blood`, `scripts/extensions/composer/init.js`):**
   - Added `surfaces`, `surface_versions`, `surfaces_revision`, `refresh_extension_element_surfaces`, `invoke_extension_element_action`, `invoke_overlay_action_with_str`, and `dispatch_script_raw_args` (fixing overlay action argument wrapping) on `ExtensionUnit`.
   - Added opt-in `scripts/extensions/composer/init.js` contributing `"Open Composer"` (`composer.open`) and `"New Canvas Note"` (`composer.newNote`) to `menu.hold`, opening a floating screen-space multi-line composer overlay (`@app/overlays`) that submits into editable world-space canvas note `Element`s (`renderNote` with single-line title + multi-line body `ui.input`s).
4. **Tests (`src/host.blood`, `src/view.blood`, `src/psychoscript_tests.blood`):**
   - Added unit tests for `apply_text_edit_key`, headless `ui.Scene` tests for `ui.input` focus/`"text"` context/shortcut suppression/blur, and an end-to-end PsychoScript test for `scripts/extensions/composer/init.js`.

## Alternatives considered

- **Add a new native `RootScene` `TextNode` / `Composer` node kind in `src/scene.blood`** — rejected to preserve the generic 7-kind microkernel scene tree and unlock `ui.input` for any Element or overlay.
- **Split single-line `v.field` and multi-line `v.editor` / `SharedDocument`** — rejected because `HostMsg` must stay `@derive(Copy)` for `v.button_box` and `v.editor` requires `ui.authority.Owner` lifetimes; unified host-managed `FocusedTextInput` handles both single-line and multi-line consistently across world-space Elements, screen-space overlays, headless `ui.Scene`, and desktop `ui.app.Runner`.

## Consequences

- **Benefit:** Any PsychoScript content unit or extension can render single-line or multi-line text inputs in world-space `Element`s and screen-space overlays with automatic `"text"` context protection; `scripts/extensions/composer/init.js` provides both a floating composer and editable canvas notes while keeping the default empty workspace untouched.
- **Cost / trade-off:** Host-managed editing covers core keyboard editing (printable UTF-8 chars, newline, Backspace/Delete, Left/Right/Home/End, Enter/Ctrl+Enter submit, Escape/outside-click blur) rather than full native IME composition or rich selection ranges.
