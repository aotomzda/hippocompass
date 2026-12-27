---
status: implemented
category: architecture
topic: pure-Blood PsychoScript embedding
scope:
  - "vendor/psychoscript/**"
  - "workspace.blood"
  - "package.blood"
  - "src/script_bridge.blood"
  - "src/node_runtime.blood"
  - "src/content.blood"
  - "src/input_hooks.blood"
  - "src/scene.blood"
  - "src/tools.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/main.blood"
  - "src/psychoscript_tests.blood"
  - "docs/architecture.md"
  - "docs/changelog.md"
  - "docs/promotion.md"
  - "docs/roadmap.md"
  - "README.md"
  - "AGENTS.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Pure-Blood PsychoScript embedding

## Problem

On the `blood` branch, the native host core (`src/*.blood`) ran without an embedded scripting engine. Per [PsychoScript default live tier](../process/2026-12-22-psychoscript-default-live-tier.md) and [docs/promotion.md](../../../../docs/specs/promotion.md), PsychoScript is the default live production tier for script-owned Hippocompass behavior and content (`scripts/proof/init.js`, `scripts/proof/card.js`, and optional direct input hooks), not a prototype to rewrite into native code.

## Decision

Embed pure-Blood `psychoscript` (vendored from `anomalyco/psychoscript` `blood/psychoscript` at `336a8a58be83523a3045b5095ba48cc81cdfa249`, MIT, `caps: []`, zero FFI) as a workspace member in `workspace.blood`:

1. **Sandboxed host bridge (`src/script_bridge.blood`):** `HippoPsHost` implements `ps.Host` routed through `HOST_FLAG_SYNC | HOST_FLAG_BLOOD` (`__hippo_call`) with `BootstrapMode.{Content, NodeVm, Hook}` exposing exact `docs/scripting.md` contracts:
   - `@app/camera`: `get()` (`{centerX, centerY, zoom, viewportWidth, viewportHeight, visibleWorld: {x, y, w, h}}`), `panBy`, `zoomAt`, `focusBounds`, `focusPoint`, `reset`.
   - `@app/config`: `get()` + `changed.Connect`/`Once`.
   - `@app/nodes`: `root`, `get`, `list` (`{world, root, revision, nodes}`), camelCase controller commands (`setColor`/`clearColor`/`setVisible`/`setColors`/`clearColors`), `attachElement` (including `bounds`/`pause`/`groups`/attach-only `script`), `setElement` (rejecting `script`), `removeElement`, `pauseElement`/`resumeElement`/`wakeElement`, `pauseGroup`/`resumeGroup`/`wakeGroup`, `nodesInGroup`, and `events` (`node-event`).
   - `@app/signals`: runtime-only generation-tagged `declareSignal`, `connect` (monotonic numeric `connectionId`), `disconnect(connectionId)`, `emit` (FIFO queued delivery drained at host boundaries outside VM frames), `ports`, `connections`.
   - `@app/tools` (content only): `register`, `session`, `selectNode`, `focusNode`, plus scripted tool dispatch ahead of hooks/native.
   - `@rune/ui` / `@hippo/ui` descriptor serializer with per-node `onPress` action registry rendered through `pkg/ui` in `src/view.blood`.
   - Deterministic VM-local virtual-clock timers (`setTimeout`/`setInterval`/`clearTimeout`/`clearInterval`) and `console.log`/`warn`/`error` forwarding (`...args` rest params).
2. **Content reload generation transactions (`src/content.blood`):** mounted content is a real `Content` node with isolated candidate `ps.Runtime` + bridge + `node_vms`, `saveHotState`/`loadHotState`, error-card rendering on initial failure, rollback preserving last-good VM/Elements/node VMs/signals, and unmount cleanup preserving session-only `DrawingDocument`.
3. **Host-managed node runtime (`src/node_runtime.blood`):** isolated per-scripted-Element `NodeVmUnit` VMs (`script` option), subtree visibility and pause inheritance (`off`/`render`/`full`, `timeoutMs`, `manual`), render culling, frozen virtual clocks across full logic pause with zero catch-up burst, uniform foreground/background wake with auto re-quiesce, and lockstep reload with content.
4. **Opt-in direct input hooks (`src/input_hooks.blood`):** empty default (`Paths.hooks == None`), isolated VMs receiving only `@app/camera`/`@app/config`, ascending `(priority, id)` order, exact `docs/scripting.md` `handleInput` envelope, truthy/falsy/invalid result rules, 1000 ms per-hook error rate limiting, and last-good reload retention.

## Alternatives considered

## Consequences

- **Benefit:** Real `scripts/proof/init.js` and `scripts/proof/card.js` run unmodified on the pure-Blood host with dual isolated card node VMs, stopwatch timers, full off-screen pause/freeze, render-mode background logic, cross-card `@app/signals` `time-sync`/`time-stop`, live `config.changed.Connect`, interactive button actions, and hot reload.
- **Cost / trade-off:** Vendoring `vendor/psychoscript` adds upstream source files in-repo (`blood pkg lock` requires `workspace.blood` at the fetched root when a sub-package declares a workspace dependency like `regex`); four upstream `advice` lint diagnostics remain inside `vendor/psychoscript/`.
- **Validation:** `blood check .`, `blood test 'hippocompass.' --engine native` (26/26 passed, including real `scripts/proof/{init,card}.js` interactive tests), `blood lint .` (0 findings in `src/*.blood`), and `blood build --dev` pass.
