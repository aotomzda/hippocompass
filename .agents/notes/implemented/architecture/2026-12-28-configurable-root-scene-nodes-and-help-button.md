---
status: implemented
category: architecture
topic: Configurable RootScene nodes in config.json and anchored help button
scope:
  - "src/tools.blood"
  - "src/extensions.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/psychoscript_tests.blood"
  - "config.json"
  - "scripts/nodes/help-button/init.js"
  - "AGENTS.md"
  - "docs/specs/architecture.md"
  - "docs/specs/scripting.md"
  - "docs/history/changelog.md"
decided: 2026-12-28
supersedes: []
---

# Configurable `RootScene` nodes in `config.json` and anchored help button

## Problem

The user requested a round `?` help button anchored to the bottom-right corner (button-only for now, triggering a `help.toggle` command without building a full help panel yet), implemented as a general mechanism for configuring nodes under `RootScene`.

Two gaps prevented this:

1. Nodes under `RootScene` could only be mounted via CLI/env `--tool` or `--extensions`; `config.json` had no `scene.nodes` section for declaratively configuring workspace nodes under `RootScene`.
2. In [src/view.blood](../../../../src/view.blood), `UiSurfaceKind.Box` always wrapped itself in a top-left `Fill` stack (ignoring flex `in_flow`) and did not apply centered font/color styling to `v.button_box`, preventing fixed-size circular `ui.box` buttons from anchoring cleanly to viewport corners inside flex containers.

Allowed scope boundary: add general `scene.nodes` configuration in `config.json`, fix flow-aware `ui.box` button rendering in `src/view.blood`, add `scripts/nodes/help-button/init.js`, wire it into `config.json`, add host tests, and mechanically sync living docs and changelog. Do not build a help popover/dialog content panel yet.

## Decision

1. **General `scene.nodes` in `config.json` (`src/tools.blood`, `src/extensions.blood`, `src/host.blood`):**
   - Reserved a top-level `scene.nodes` array in `config.json` alongside `input`. Each entry accepts `{ id: str, script: str, enabled?: bool (default true), props?: any (default {}) }`.
   - Tolerant validation (`parse_scene_nodes` + `SceneNodesPipeline.apply_config`) matching `input.keymap`: omitted or empty `scene.nodes` mounts nothing (preserving the [empty workspace invariant](../../implemented/feature/2026-12-22-empty-workspace-invariant.md) for empty/default configs); malformed `scene.nodes` (non-array, invalid/duplicate `id`, missing `script`, relative `..` path traversal, NUL bytes, unknown fields, or wrong field types) is rejected wholesale with one bounded log per distinct invalid snapshot (`MAX_LOGGED_INVALID_SCENE_NODES = 64`) while keeping the last accepted configured nodes live.
   - Reconciled enabled entries as real `Content` nodes directly under `RootScene` with stable keys `editor.scene.<id>` (relative `script` paths resolved against the directory of `paths.config`), reusing the existing isolated PsychoScript VM (`caps: []`, zero FFI) and transactional reload/rollback machinery from [src/extensions.blood](../../../../src/extensions.blood) in a dedicated `SceneNodesPipeline` (kept separate from CLI `--extensions` so both coexist cleanly).
   - Generalized `boot_or_reload_extension` to accept `node_key`, `enter_args_json`, and `props_json` (using `find_entry_source` for `init.js`/`init.ts`), passing `props` into `exports.enter(props)` and reloading transactionally when `props` or source files change. Removing an entry or setting `enabled: false` detaches the `Content` node and purges its owned artifacts.
   - Updated `CommandRegistry.register_script` (`src/tools.blood`) so the same owner may replace its own command across reload generations while still rejecting built-in IDs, foreign owners, and same-generation duplicates.
   - Loaded `--extensions` before `scene_nodes_reconcile` in both `HostState.load` and `HostState.poll_watch_at` so configured scene nodes can defer default command stubs when an extension already owns the command.
   - Factored shared helpers (`dispatch_in_units`, `refresh_units_element_surfaces`, `units_fire_config_changed`) and updated view element/input lookups (`src/view.blood`) so command dispatch, overlay/element action dispatch, `config.changed`, and element surface refresh cover both `--extensions` and `scene.nodes`.
2. **Generic flow-aware `ui.box` button rendering (`src/view.blood`):**
   - When `UiSurfaceKind.Box` is rendered with `in_flow && !surf.has_pin`, emits `v.button_box` (when `role_button`), `v.rect` (when childless), or `v.stack` (when containing children) directly inside the parent flex container instead of wrapping in a top-left `Fill` stack, while preserving pinned/non-flow `ui.box` rendering unchanged.
   - For `role_button` boxes, applies centered `ui.Font.aligned(text_sz * lt.scale, ui.FACE_MEDIUM, .Center)` and text `color` (from `surf.text_color` or first non-empty `.Text` child) to `ui.Style` so circular `radius: size / 2` buttons center their glyph cleanly.
3. **Configurable bottom-right `?` help button (`scripts/nodes/help-button/init.js` + `config.json`):**
   - Implemented `scripts/nodes/help-button/init.js` reading `props` (`anchor`, `margin`, `size`, `label`, `command`), mounting a non-modal, non-blocking screen-space `@app/overlays` surface (`scene.help-button`, `anchorX: 0, anchorY: 0, zOrder: 40`) using a `ui.col({ w: "fill", h: "fill", align, justify, pad: margin })` containing a round `size × size` (`radius: size / 2`) `?` `ui.box` button with hover/press feedback.
   - Registers a default `help.toggle` stub if no other node/extension owns `cfg.command` and invokes `cmds.run(cfg.command)` on press (no help panel yet).
   - Configured `help-button` under `scene.nodes` in root [config.json](../../../../config.json).
4. **Tests & mechanical doc alignment (`src/tools.blood`, `src/extensions.blood`, `src/view.blood`, `src/psychoscript_tests.blood`, `AGENTS.md`, `docs/specs/{architecture,scripting}.md`, `docs/history/changelog.md`):**
   - Added cross-generation command replacement checks (`src/tools.blood`), `scene.nodes` parser/validation tests (`src/extensions.blood`), headless `ui.Scene` bottom-right geometry/resize/click/pass-through tests (`src/view.blood`), and end-to-end PsychoScript tests covering empty config invariant, `help-button` mount/click, live `props` reload, `--extensions` coexistence, and disable/detach cleanup (`src/psychoscript_tests.blood`).

## Alternatives considered

- **Pure opt-in `--extensions scripts/extensions` without `config.json` `scene.nodes`** — strongest case: zero new config schema. Rejected because the user specifically requested a general mechanism for configuring nodes under `RootScene` rather than CLI-only extension loading.
- **Pure declarative JSON UI widgets in `config.json` (no PsychoScript)** — strongest case: no script VM for static buttons. Rejected because it pushes app-specific UI schema into the native host, violates the microkernel goal of customizing behavior in PsychoScript without recompiling, and blocks extending the button with stateful help UI later.
- **Hardcoded native Blood help button in `src/view.blood`** — strongest case: smallest one-off diff. Rejected because it is not general, not user-configurable as a `RootScene` node, and bakes app-specific UI into the thin host.
- **Build a full help popover/shortcut panel now** — strongest case: immediate help content on click. Rejected because the user confirmed button-only (`help.toggle` trigger) for now.

## Consequences

- **Benefit:** Any user-authored or built-in PsychoScript UI/tool can be declaratively mounted, parameterized with `props`, toggled (`enabled`), and hot-reloaded as a `RootScene` node from `config.json`; flow-aware `ui.box` unlocks true viewport-corner anchoring across window resizes; empty/default configs still preserve the bare empty workspace invariant.
- **Cost / trade-off:** Adds a second reserved top-level `config.json` namespace (`scene.nodes`, alongside `input`) and a `SceneNodesPipeline` on `HostState`; configured nodes spawn isolated VMs on startup when present in `config.json`.
- **Verification:** `blood check .`, `blood lint .` (0 findings in `src/*.blood`; same 4 upstream `advice` items in `vendor/psychoscript/`), and `blood test 'hippocompass.' --engine native` (`70/70` passed, `0` failed) all pass.
