---
status: implemented
category: architecture
topic: opencode infinite-canvas mini-app studio
scope:
  - "package.blood"
  - "src/main.blood"
  - "src/paths.blood"
  - "src/content.blood"
  - "src/host.blood"
  - "src/history.blood"
  - "src/view.blood"
  - "src/tools.blood"
  - "src/workspace_store.blood"
  - "src/workspace_bus.blood"
  - "src/playground.blood"
  - "src/shapes.blood"
  - "src/opencode.blood"
  - "src/script_bridge.blood"
  - "scripts/extensions/agent-studio/**"
decided: 2026-12-29
supersedes: []
---

# OpenCode infinite-canvas mini-app studio with playground staging, Hex-plus shapes, and workspace bus

## Problem

On the `exp/opencode-canvas-studio` experimental branch, the user wants to connect Hippocompass to the local OpenCode v2.6.7 server—restricted strictly to the free Go-subscription models (`opencode-go/beam-contributor` and `opencode-go/iceman-contributor-free`)—so an agent can write PsychoScript mini-apps that live together directly on the infinite canvas as an ongoing workspace, leveraging off-screen pause/hibernation. Key constraints:

1. Agents must write and validate drafts in an isolated playground before publishing so the live canvas never loads half-finished code.
2. Users can draw Hex-inspired premade shapes (`Rect`, `Ellipse`, `Line`, `Arrow`, `Text`) and region selections alongside freehand ink to describe UIs and connections to the text-only models.
3. Converting a sketch region into a live mini-app removes the wireframe from the active canvas while archiving it so the user can restore it later.
4. Mini-apps coexist on the infinite canvas and communicate using Godot-inspired decoupled patterns rather than tight coupling.
5. Keep the empty workspace invariant when `--opencode` is off, keep `vendor/psychoscript/` at `caps: []` with zero FFI/network access, and keep all `std.os.Fd` handles out of `Discard` `HostState`.

Research backing these choices is recorded in [docs/references/agent-canvas-research.md](../../../../docs/references/agent-canvas-research.md).

## Decision

Implement the experiment in modular host files plus one PsychoScript UI extension:

1. **Workspace bus and living `WorkspaceApp` mini-apps (`src/workspace_bus.blood`, `src/content.blood`, `src/paths.blood`, `src/workspace_store.blood`):**
   - Add `UnitOrigin.WorkspaceApp` (`editor.app.<id>`) backed by `state/apps/<id>/` and persisted additively in schema-v1 `state/workspace.json` (`workspaceApps`, `sharedResources`, `shapes`, `archivedSketches`).
   - Add `WorkspaceBus` combining Godot-style Event Bus pub/sub (`topic_subs`, bounded FIFO `pending_deliveries`, optional `wake_on_event` for hibernated units) and Shared Resources (`resources: Map<str, str>`, persisted JSON values with size/key caps), complementing existing subtree `@app/signals` and `Element.groups`.
2. **Isolated playground staging (`src/playground.blood`):**
   - Confine drafts to `state/playground/<draft-id>/` with strict ID and relative path validation.
   - `playground_validate` boots an ephemeral in-memory `HostState` to run `enter(props)`/`ready()`, Element boot, and `@rune/ui` surface parsing with zero live side effects.
   - `playground_publish` validates first (failing closed on error), atomically promotes validated files into `state/apps/<app-id>/`, mounts/reloads the live `WorkspaceApp` on the infinite canvas, and optionally archives & removes the source sketch region.
3. **Hex-plus premade shapes, region selection, sketch archive, and semantic bundle (`src/shapes.blood`, `src/history.blood`, `src/view.blood`):**
   - Add `ShapeDocument` (`Rect`, `Ellipse`, `Line`, `Arrow`, `Text` with optional `label` and `role_hint`), `SpatialIndex` queries, `ShapeOp` undo/redo entries, and `SketchArchive` (bounded FIFO with transactional archive & restore).
   - Emit text-native semantic sketch bundles (bounds, containment tree, arrow-to-shape/app links, simplified freehand SVG paths, nearby apps) tailored to text-only `beam-contributor` and `iceman-contributor-free`.
4. **Loopback OpenCode client and bearer-auth MCP server (`src/opencode.blood`, `src/main.blood`, `package.blood`):**
   - Grant `.Net` and `.Random` to the host package only (`vendor/psychoscript/` stays `caps: []`).
   - Enforce a fail-closed immutable allowlist permitting only `opencode-go/beam-contributor` and `opencode-go/iceman-contributor-free`, and restrict HTTP/SSE/MCP traffic strictly to loopback (`127.0.0.1`/`localhost`).
   - Authenticate to OpenCode via `service.json` HTTP Basic (`opencode:<password>`), register Hippocompass's localhost MCP server via `PUT /api/experimental/mcp/hippocompass` with `codemode: true`, inject a PsychoScript/playground guide via session instructions, and isolate all linear `std.os.Fd` handles in `linear struct OpenCodeRuntime` owned in `src/main.blood`.
5. **Script bridges and PsychoScript studio UI (`src/script_bridge.blood`, `scripts/extensions/agent-studio/init.js`):**
   - Expose `@app/workspace` (available to `WorkspaceApp`s), `@app/shapes` (Content/Extension/SceneNode), and `@app/agent` (Content/Extension/SceneNode only — never granted to generated `WorkspaceApp` VMs).
   - Build a collapsible dark/light-aware `agent-studio` extension with a shape/sketch toolbar, Chat & Build panel, Canvas Apps manager, and Archived Sketches restorer.

## Alternatives considered

- **Let OpenCode edit live `state/apps/` directly:** simpler to wire, rejected because half-written files would trigger broken hot-reloads on the active canvas and mix agent mistakes into the live workspace.
- **Send PNG screenshots of sketches to the agent:** closer to Hex's media crops, rejected because both verified free Go-subscription models (`beam-contributor`, `iceman-contributor-free`) accept `["text"]` only; structured spatial JSON/SVG also delivers exact coordinates and containment.
- **Permanent sketch deletion or hidden layer only:** permanent deletion risks losing the user's design intent; keeping sketches permanently on a hidden layer clutters the active scene graph. Archiving with one-click restore removes active clutter while preserving history.
- **Single global JS state object or direct cross-app VM references:** rejected because off-screen VM hibernation unloads idle app heaps and direct coupling violates Godot's decoupled scene-communication principles.
- **Keep `std.os.Fd` inside `HostState`:** rejected because `std.os.Fd` is `linear` in Blood, which would break `Discard` across `HostState` and tests.

## Consequences

- **Benefits:** turns Hippocompass into a self-building infinite-canvas mini-app workspace with strict free-model and loopback sandboxing, safe validate-before-publish staging, text-native geometric sketch understanding, reversible sketch archiving, and Godot-inspired inter-app decoupling.
- **Costs/trade-offs:** adds `.Net` and `.Random` capabilities to the root host package (opt-in at runtime), adds four new host modules plus a PsychoScript extension, and relies on experimental OpenCode v2.6.7 HTTP routes (`/api/experimental/mcp/*`, `/api/experimental/session/*/instructions/*`).
- **Verification:** verified via `blood check .`, `blood lint .` (0 findings in `src/*.blood`; 4 unchanged upstream findings in `vendor/psychoscript/`), standalone `blood test 'hippocompass.' --engine native --timeout 10`, `blood build --dev`, `blood build --release`, `python3 .agents/skills/repo-checks/scripts/check_repo.py --root . --notes`, and live opt-in `HIPPOCOMPASS_OPENCODE_LIVE_TEST=1` smoke test (`opencode_live_smoke`) against local OpenCode v2.6.7 using `opencode-go/beam-contributor` (connected via `service.json` Basic auth, registered loopback MCP, injected guide, created draft `live-smoke`, wrote & validated `init.js`, and published live `live-counter` mini-app).
- **Fixes uncovered during verification:**
  - `src/shapes.blood`: `find_arrow_endpoint_target` now breaks distance ties by smallest area so arrows starting on a button inside a panel link to the button instead of the enclosing panel.
  - `src/content.blood` + `src/workspace_bus.blood`: `mount_or_reload_unit` now prunes `final_b.workspace_bus` and `final_b.opencode` instead of `state.*` (preserving subscriptions/listeners registered during `enter()`), and `hibernate_script_unit` calls `remove_owned_for_hibernate` so `wake_on_event: true` subscriptions survive off-screen hibernation (`unmount_unit` still removes all entries).
  - `scripts/extensions/agent-studio/init.js`: wired `ui.checkbox` to `onChange` (matching `changeActionId` in `src/script_bridge.blood`).
  - `src/opencode.blood`: added a Code Mode hint to `HIPPOCOMPASS_AGENT_GUIDE` instructing agents to call `tools.hippocompass.<name>(args)` directly inside `execute`, avoiding a wasted turn-1 `search` call.
  - Visual polish & drawing-board refinement pass (verified across 5 `960×640` Lavapipe Vulkan renders under `Xvfb`): fixed bounded world-space Element clipping for non-pinned `w: "fill", h: "fill"` mini-apps (`src/view.blood`), fixed `agent-studio` viewport sizing to read `viewportWidth`/`viewportHeight`, added `ActiveSketchTool.{Select, Eraser}`, `ActiveDrag.MoveShape`, `select_at` shape selection, `CMD_INK_DELETE` shape deletion, `shapes.getSelected()`/`shapes.archiveRegion()`, 4 corner selection handles, dashed region marquee + `w: .Hug` `W×H` badge, `w: .Hug` arrow label pills, Code Mode SSE tool-name extraction, and a redesigned calm studio-blue `agent-studio` UI (2-row toolbar with swatches/`S`/`M`/`L`/`Px`/`Wu`/`Undo`/`Redo`, starter prompt chips, live context bar, Shared Resources view, and explicit `w`/`h` button sizing with visible disabled labels).
