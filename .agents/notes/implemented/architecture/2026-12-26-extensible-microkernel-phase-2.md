---
status: implemented
category: architecture
topic: Extensible microkernel Phase 2 — multi-extension loader, @app/commands, @app/slots, and @app/input context
scope:
  - "src/paths.blood"
  - "src/content.blood"
  - "src/script_bridge.blood"
  - "src/tools.blood"
  - "src/host.blood"
  - "src/input.blood"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "AGENTS.md"
decided: 2026-12-26
supersedes: []
superseded_by: []
---

# Extensible microkernel Phase 2 — multi-extension loader, `@app/commands`, `@app/slots`, and `@app/input` context

## Problem

Phase 1 ([extensible microkernel Phase 1](../../implemented/architecture/2026-12-26-extensible-microkernel-architecture.md)) established the native `CommandRegistry`, unified `input.keymap` + `InputStateMachine` (multi-step leaders, `LeaderState` completions, dynamic contexts, gesture capture), and migrated built-in host actions onto commands. However, scripts still cannot participate in that microkernel foundation:

- The host mounts at most one PsychoScript content unit (`--tool DIR` / `HIPPOCOMPASS_TOOL`), preventing independent user extensions (e.g. menus, tools, palettes, modes) from coexisting with isolated reloads.
- Scripts cannot register or invoke commands in `CommandRegistry`.
- Scripts cannot contribute declarative items to shared UI/menu slots.
- Scripts cannot set dynamic `when`-guard contexts or observe live `input.leader` prefix/completions state.

This note scopes **Phase 2 only**. Out of scope here (deferred to later scopes): screen overlay layer, 2D canvas primitives, reference menus, and retiring hardcoded `draw_host_menu` (Phase 3); `@app/ink` and `@app/selection` capabilities plus retiring `src/input_hooks.blood` and remaining `ToolLayer` / `input.bindings` glue (Phase 4).

## Decision

Add a multi-extension loader and three narrow, plain-JSON host capabilities (`@app/commands`, `@app/slots`, and context-only `@app/input`) on top of the Phase 1 native foundation:

- **Opt-in multi-extension loader (`src/paths.blood`, `src/content.blood`, `src/host.blood`):**
  - Add `--extensions DIR` / `--extensions=DIR` and `HIPPOCOMPASS_EXTENSIONS=DIR` (CLI wins over env; empty ignored; defaults to `None` so the empty workspace still mounts zero VMs and performs zero directory scans).
  - Discover immediate subdirectories of the extensions root in deterministic sorted order (mirroring the existing hooks root discovery). Each extension runs in its own isolated PsychoScript VM with its own `Content` node under `RootScene`, independent source fingerprint, and independent per-VM reload generation transaction.
  - Reload failure or rollback of one extension preserves its last-good live state and never disturbs other loaded extensions or built-in host commands. Existing single-content `--tool DIR` / `HIPPOCOMPASS_TOOL` continues to work unchanged.
- **`@app/commands` capability (`src/tools.blood`, `src/script_bridge.blood`, `src/host.blood`):**
  - Expose `register(id, handlerExport)`, `unregister(id)`, `run(id, argsJson?)`, and `list()` to content and extension VMs (never to hooks).
  - Script-registered commands are **instant-only** (`CommandShape.Instant`), generation-tagged, and owned by the registering `Content` node; continuous gesture commands (`ink.draw`, `camera.pan`, `camera.zoom`) stay native-only so zero PsychoScript runs per mousemove/frame.
  - Registration rejects empty/duplicate/built-in IDs without mutating state; `unregister` fails closed on foreign or built-in commands.
  - `run(id, argsJson?)` dispatches either a built-in host command or a script-registered command (passing plain-JSON args and returning plain-JSON status/result) with a bounded re-entrancy depth limit to prevent infinite command cycles.
  - Reload commit, failure rollback, and unmount automatically purge stale script commands via `CommandRegistry.remove_owned_except`.
- **`@app/slots` capability (`src/tools.blood`, `src/script_bridge.blood`, `src/host.blood`):**
  - Add a host-owned, generation-tagged `SlotRegistry` storing pure-data slot contributions `{ slot, id, label, command, args?, when?, order? }` owned by the contributing `Content` node.
  - Expose `contribute(entry)`, `remove(slot, id)`, and `list(slot)` (returning matching contributions sorted by `(order, id)` and filtered by active `when` guards when requested).
  - Contributions are plain JSON only (no handles or closures), owner-scoped for removal, and cleaned up on reload/rollback/unmount. Rendering slot contributions in PsychoScript screen overlays is deferred to Phase 3.
- **Context & leader `@app/input` capability (`src/input.blood`, `src/script_bridge.blood`, `src/host.blood`):**
  - Expose `setContext(key, value)`, `clearContext(key)`, `getContext(key)`, `leader()`, and `onLeaderChange(handlerExport)` to content and extension VMs.
  - `setContext`/`clearContext` reject reserved host-owned built-in context keys (`canvas`, `overlay`, `selection`, `text`, `global`) so host state remains authoritative; script-set contexts are tagged with owner/generation and cleaned up on unmount/reload.
  - `leader()` returns a read-only plain-JSON snapshot of `HostState.active_leader` (`{ prefix, completions: [{ key, command, isPrefix }] }`).
  - `onLeaderChange` queues delivery at host boundaries whenever `HostState.leader_revision` advances (never inside a VM call frame).
  - Never exposes raw pointer, wheel, or keyboard event streams (keeps the retired raw-input `@app/input` boundary intact).

No `fs`, `net`, `process`, or OpenCode capabilities are added (`psychoscript` remains `caps: []`). Existing host verification gates (`blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native`) apply.

## Alternatives considered

- **Single shared PsychoScript VM for all extensions:** strongest case: lower memory overhead and simpler cross-extension calls. Rejected because one extension's syntax error, runtime throw, or hot-reload failure would break all other extensions and violate per-VM generation rollback safety.
- **Expose raw input events in `@app/input`:** strongest case: lets extensions implement arbitrary custom input loops. Rejected because raw per-mousemove script callbacks reintroduce frame latency and bypass `input.keymap`; triggers remain declarative in `input.keymap` while scripts influence matching via `when` contexts and `@app/commands`.
- **Render `@app/slots` inside native `draw_host_menu` during Phase 2:** strongest case: immediate visible menu customization. Rejected to keep Phase 2 bounded to the loader and capability/registry foundation; Phase 3 replaces `draw_host_menu` with PsychoScript overlays reading `@app/slots` and `@app/input.leader()`.

## Consequences

- **Benefit:** users can load multiple independent PsychoScript extensions that register commands, contribute slot items, set dynamic `when` contexts, and react to leader-key state without recompiling the Blood host.
- **Cost / trade-off:** `HostState` manages a collection of `ContentUnit`s instead of a single `Option<ContentUnit>` (requiring owner-scoped dispatch and per-extension polling/reload loops), plus new `SlotRegistry` and script-command dispatch plumbing in `src/script_bridge.blood`.
- **Follow-ups:** Phase 3 builds screen overlays, 2D canvas primitives, and reference menus on top of `@app/slots`, `@app/commands`, and `@app/input.leader()`; Phase 4 adds `@app/ink`/`@app/selection` and retires `src/input_hooks.blood` and remaining `ToolLayer` glue.
- **Verification:** standard host gates (`blood check .`, `blood lint .`, `blood test 'hippocompass.' --engine native`) plus mechanical doc alignment in `AGENTS.md`, `docs/architecture.md`, `docs/scripting.md`, and `docs/changelog.md` at implementation time.
