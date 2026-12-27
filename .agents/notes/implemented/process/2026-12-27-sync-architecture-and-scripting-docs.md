---
status: implemented
category: process
topic: Sync docs/architecture.md and docs/scripting.md to the native Blood host
scope:
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
decided: 2026-12-27
supersedes: []
superseded_by: []
---

# Sync docs/architecture.md and docs/scripting.md to the native Blood host

## Problem

`docs/architecture.md` (94.9 KB) and `docs/scripting.md` (111.4 KB) still described the retired Rust/Rune `crates/host/src/*.rs` implementation from `exp/thin-host`—referencing `crates/host`, `Cargo`, `RefCell`, `Rc<Shape>`, `InkRenderCache`, and retired `--hooks`/`hook.json`—while omitting the native Blood host architecture, microkernel Phase 1–4 capabilities, Layer-1 `PointerGestureRecognizer` (`Raw`/`Managed` lanes + `pointer.move`), and prefix-stable streaming LOD + `1024×1024` world-tiled ink.

## Decision

1. **Rewrote `docs/architecture.md` for the native Blood host (`src/*.blood`):**
   - Documented ownership boundaries, `src/*.blood` module map, empty-workspace invariant, Layer-1 `PointerGestureRecognizer` (`Raw` vs. `Managed` lanes, `LONG_PRESS_CLICK_SLOP`, immediate `pointer.move`) vs. Layer-2 `HostState`, `CommandRegistry`/`InputStateMachine`/`input.keymap` (plus legacy `input.bindings`), `Viewport`/`CameraController`/persistence, rendering order, prefix-stable streaming LOD + `1024×1024` `InkPrimCache` tiling + `sync_active_only` fast path + `GridPrimCache` memoization, and `HIPPOCOMPASS_DRAW_LOG`.
   - Preserved all referenced anchors (`#empty-workspace-invariant`, `#editor-policy-commands-and-input-conventions`, `#reserved-inputbindings-exception`).
2. **Rewrote `docs/scripting.md` for pure-Blood PsychoScript + microkernel capabilities:**
   - Documented explicit mounting (`--tool`, `--extensions`), sandbox (`vendor/psychoscript/`, `caps: []`), native wheel default, retired direct input hooks (`#direct-input-hooks` pointer), capability matrix (`@rune/ui`, `@app/camera`, `@app/config`, `@app/nodes`, `@app/signals`, `@app/tools`, `@app/commands` with `{ lane }` and `pointer.move` payload, `@app/slots`, `@app/overlays`, `@app/ink`, `@app/selection`, narrow `@app/input`), per-Element node VMs with virtual-clock pause/wake, reload generation transactions, and the `scripts/proof/` contract.
   - Preserved all referenced anchors (`#native-wheel-default`, `#direct-input-hooks`, `#node-and-tool-capabilities-content-only`, `#appnodes`, `#appsignals`, `#reload-generation-transactions`).

## Alternatives considered

- **Patch Rust/Rune mentions in place across the 206 KB files** — strongest case: smaller line diff. Rejected because the prose was organized around retired Rust/Rune internals and duplicated rationale already stored in `.agents/notes/`.
- **Leave both files as historical specs** — strongest case: zero effort. Rejected because `docs/AGENTS.md` requires `docs/` to hold present-tense current facts.

## Consequences

- **Benefit:** `docs/architecture.md` and `docs/scripting.md` are concise (~10 KB and ~8 KB vs. 206 KB combined), accurate present-tense references for the Blood host with zero broken anchors across all 72 Markdown files and 55 decision notes.
- **Cost / trade-off:** Older Rust/Rune-specific prose now lives solely in git history, `docs/history.md`, and `implemented/` notes.
- **Verification:** `check_repo.py --root . --notes --diff-check` passed (`OK: 72 Markdown file(s) checked; notes validated`).
