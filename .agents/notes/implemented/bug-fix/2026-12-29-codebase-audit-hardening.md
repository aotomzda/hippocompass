---
status: implemented
category: bug-fix
topic: codebase audit hardening
scope:
  - "src/*.blood"
  - "scripts/extensions/**"
  - "scripts/nodes/**"
  - "scripts/proof/**"
  - "packaging/**"
  - "docs/**"
  - "README.md"
decided: 2026-12-29
supersedes: []
---

# Codebase audit hardening across host, runtime, input, rendering, scripts, and packaging

## Problem

A full codebase review followed by an adversarial soundness check identified real bugs, edge-case precision/ordering flaws, security/sandboxing gaps, stale doc claims, and missing extension tests across the native Blood host (`src/*.blood`), reference PsychoScript extensions/nodes/proof scripts (`scripts/**`), and Linux dev packaging (`packaging/**`). Four candidate review items were disproved as false positives during verification and intentionally excluded (`card.js` hibernation leak gated off by `supports_hot_state = false`, `composer/init.js` stale closure in `update()`, `workspace_store.blood` `saveHotState() => null`, and `workspace_store.blood` `nodes[].script` execution vector).

## Decision

Landed all sound audit findings in five atomic commits on the `blood` branch while preserving existing contracts (microkernel boundary, empty workspace invariant, `openComposerOverlay()` in `composer/init.js` `enter()`, `"space"`/`"space.down"` leader-first dispatch, and byte-identical protected artifacts):

1. **Security, store, and scene (`8b2fca2`):** hardened workspace/config paths (including `scenes[].script` handling), VM limits, and scene/storage invariants.
2. **Script runtime (`ec21985`):** fixed lifecycle reload rollback (`ReferenceError` no longer swallowed as missing export), re-entrancy depth cap, virtual clocks, JSON `require()`, subtree `removeElement` VM disposal, failed `scene.nodes` props-only recovery, and runtime performance paths.
3. **Input, host, history, and drawing (`c6ad431`):** fixed pointer/focus/leader dispatch, `SlotRegistry`/`OverlayRegistry` owner/generation/priority/id dedup with `Option` merging, `OverlayRegistry.take_modal_on_escape`, `CommandCtx.{has_screen,has_world}` coordinate merging, `ActiveDrag.{MoveStroke,Script}`, `HistorySession` pruning/coalescing/deferred replay, `DrawingDocument` `NaN` guards and `defaults_revision`, and `main.blood` shutdown flush and `.FrameTick` arming.
4. **Rendering, camera, SVG, and UI surfaces (`ad10d03`):** upgraded `LayerTransform` to 48 bytes with `f64` center/scale, tightened `Camera` (`zoom_d()` preservation, `+Inf` → `MAX_ZOOM`, deduped save errors) and `Grid` `i64` math, bounded `DrawDiag`, keyed `SvgTextureCache` by `(owner_id, source_hash)` with sanitized crop/XML parsing and slot-reclamation aliasing prevention, enforced oldest-to-newest super-zoom painter's order with opaque cover occlusion and midpoint sagitta quad clipping, fixed `.Split` incremental `dx`/`dy` drag and vertical `Fill`, and updated `HostMsg` non-`Copy` text/focus variants.
5. **Scripts, packaging, reload fix, tests, and docs (this commit):** fixed `src/content.blood` reload regression introduced in `ec21985` (removed `old_rt.exit()` on hot reload so `exit()` runs only on unmount/hibernate per `docs/specs/scripting.md`, preserving `menu-button`'s reopened overlay); fixed `menu-button` hot-state reload preservation, `justify: "between"`, `props.overlayId`, swatch labels/glyphs, and `workspace.save` return checking; `help-button` `props.overlayId`; `proof/card.js` spinner `drift: { kind: "spin", radPerSec }` and `proof/init.js` `export: "render"` + `editor.content` matching; `undo-tree` graph spacing/width/`onHistoryChange`; `composer` `mouseFilter: "stop"` and single-line draft handling; `hold-menu` viewport clamping, coordinate forwarding, and empty state; `packaging/hippocompass-dev-launch` and `packaging/install-dev-desktop.sh` fixes; strengthened `perf_tests.blood`, `ink_zoom_sweep_tests.blood`, and `psychoscript_tests.blood` (adding Batch 5 extension and `menu-button` reload/justify tests); and synced living docs (`docs/specs/scripting.md`, `docs/internals/render-caching.md`, `docs/internals/ink-pipeline.md`, `docs/guides/upstream-updates.md`, `docs/guides/development.md`, `README.md`, `docs/history/changelog.md`).

## Alternatives considered

- **Fix everything in a single monolithic commit:** easier to write once, rejected because splitting into 5 domain-scoped batches kept each commit independently verifiable, bisectable, and reviewable.
- **Modify disproved false-positive sites or vendored `vendor/psychoscript/`:** avoided unnecessary churn and preserved the minimal upstream patch baseline in [docs/guides/upstream-updates.md](../../../../docs/guides/upstream-updates.md).
- **Change `openComposerOverlay()` or leader `"space"` dispatch order:** rejected because both are intentional contracts asserted by existing tests in `src/psychoscript_tests.blood`.

## Consequences

- **Benefits:** eliminates confirmed correctness, precision, Z-order, cache-aliasing, security, and UI bugs across the stack, removes stale documentation claims, and adds regression coverage for reference extensions and `menu-button` reload behavior.
- **Costs/trade-offs:** `HostMsg` is now non-`Copy` (requiring explicit message construction inside draw closures), `src/psychoscript_tests.blood` grew by two end-to-end tests, and `blood test 'hippocompass.' --engine native --timeout 10` must be run standalone (not chained immediately after `blood lint .`) to avoid a cold-run stall.
- **Verification:** `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; same 4 upstream `advice` items in `vendor/psychoscript/`), standalone `blood test 'hippocompass.' --engine native --timeout 10` (`140/140` passing), `blood build --dev`, and `python3 .agents/skills/repo-checks/scripts/check_repo.py --root . --notes`.
