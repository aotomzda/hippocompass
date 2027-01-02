---
status: implemented
category: architecture
topic: host architecture optimizations
scope:
  - "src/config.blood"
  - "src/content.blood"
  - "src/extensions.blood"
  - "src/workspace_store.blood"
  - "src/host.blood"
  - "src/main.blood"
  - "src/view.blood"
  - "src/drawing.blood"
  - "src/shapes.blood"
  - "src/scene.blood"
  - "src/input.blood"
  - "src/bindings.blood"
  - "src/script_bridge.blood"
  - "src/node_runtime.blood"
  - "src/svg_cache.blood"
decided: 2027-01-02
supersedes: []
---

# Host architecture optimizations

## Problem

An architecture review of the native Blood host (`src/*.blood`) identified ten optimization points across polling I/O, workspace persistence, ink caching/drawing, spatial lookups, idle pointer handling, PsychoScript VM dispatch, SVG/timer checks, and startup sequencing. The user approved implementing all ten optimizations, updating documentation and decision logs, committing, and pushing to `origin blood`.

## Decision

Implement all ten targeted optimizations while keeping existing host invariants, contracts, and `vendor/psychoscript/` unchanged:

1. **Stat-first + streaming-hash polling (`src/config.blood`, `src/content.blood`, `src/extensions.blood`):** Replace full-body source fingerprint concatenation with compact FNV-1a `"v2:<count>:<hex>"` hashes, gate real-POSIX metadata fast paths on `st.mode != 0u16 && st.modified.ns != 0i64` (preserving `MemFs` content comparisons), avoid cloning `ConfigStore.last_attempt`, and scan directories only when fingerprints change.
2. **Debounced, zero-clone, compact workspace saves (`src/workspace_store.blood`, `src/host.blood`, `src/main.blood`):** Remove `std.json.format_pretty` re-parsing, encode directly from borrowed live slices via `encode_live_workspace_json` / `WorkspaceStore.save_encoded`, fast-path `"{}"`/`"null"` in `valid_props_json_or_empty`, remove now-unwired `WorkspaceStore.save` / `WorkspaceSnapshot.encode` public exports, keep `HostState.flush_workspace` immediate for existing tests, and add `HostState.flush_workspace_debounced` (`WORKSPACE_SAVE_DEBOUNCE_MS = 1500`) called from `main.blood`.
3. **Surgical ink invalidation, tile batching, and live `MoveStroke` fast path (`src/drawing.blood`, `src/view.blood`, `src/host.blood`):** Cache the active `ScaleTile` across consecutive segments in `append_centerline_to_octave_tier`, replace prefix scans with O(1) boundary checks when `mutated_revision` matches, add a transient `moving_stroke_*` / `editor.ink.moving` layer for O(1) live `ActiveDrag.MoveStroke` dragging, surgically update `base_entries[si]` and the single scale octave on `end_move_stroke(doc)`, fix `.MoveStroke` commit returning `changed = true`, and support single-stroke surgical rebuilds via `DrawingDocument.last_mutated_stroke_id`.
4. **`id -> index` maps, O(octaves) ink bounds, and cached `element_lod_cache` (`src/drawing.blood`, `src/shapes.blood`, `src/host.blood`, `src/view.blood`):** Maintain `id_to_index` maps in `DrawingDocument` and `ShapeDocument` so `hit_test_d`, `query_region_d`, and shape rendering avoid O(N)/O(V×N) scans and point-Vec cloning; cache total ink bounds (`DrawingDocument.total_bounds_d` / `InkPrimCache.total_bounds_f64`) for landmarks and `zoomToFit`; key `element_lod_cache` on `(TransformKey, root_scene.revision)` and reuse it directly in `host_draw`.
5. **Map-backed input contexts and `KeymapIndex` (`src/input.blood`, `src/bindings.blood`, `src/host.blood`):** Switch `InputStateMachine.contexts` from `Vec<(str, str)>` to `Map<str, str>` with no-op writes, pre-index `Keymap` triggers and pre-parsed `WhenAtom` guards in `KeymapIndex`, demote legacy `InputStateMachine.resolve_trigger` to `priv` for test parity checks, and short-circuit idle `PointerMove` when `!keymap.index.has_pointer_move`.
6. **Single-wrapper VM dispatch, in-place `state.units[i]` mutation, and zero-clone bridge fields (`src/script_bridge.blood`, `src/content.blood`, `src/node_runtime.blood`):** Add `__hippo_dispatch` and `__hippo_poll_timers_meta` wrappers to cut multi-call VM roundtrips down to 1, replace `std.mem.take(mut state.units)` rebuild loops with indexed in-place mutation, and move readonly `config_json`/`extension_status_json`/`active_leader` into `ScriptBridge` on `bridge_take_from_state` and back on return.
7. **Incremental active-stroke primitives and `RootScene.keys` removal (`src/drawing.blood`, `src/view.blood`, `src/scene.blood`):** Advance active stroke primitives incrementally in O(1) per sample (`advance_prefix`/`apply_tail`/`restore_tail`/`prefix_view` + `active_committed_*` freezing up to `safe_end = plen - 2`), remove unwired `ActiveStrokeFilter.centerline_with_stats`, and drop duplicate `RootScene.keys: Set<str>` in favor of `key_to_id.contains`.
8. **Per-tier `max_seg_overhang_w` tile probe pad (`src/view.blood`):** Track `max_seg_overhang_w` per `OctaveLodTier` and pad `emit_octave_tier` probes by `tier.max_seg_overhang_w + oct.max_hw_w` instead of whole-stroke `oct.max_extent_w`.
9. **Targeted render/subsystem fast paths (`src/node_runtime.blood`, `src/content.blood`, `src/host.blood`, `src/svg_cache.blood`, `src/view.blood`, `src/main.blood`):** Add `has_svg`/`has_svg_surfaces` short-circuits, track SVG hit ticks in `last_used_ticks` without rehashing entries, guard `next_timer_wake_ms` scans in `main.blood`, batch visible shape `Line`/`Arrow` primitives, borrow `focused_widget` in `draw_element_node`, and memoize static script canvases with `View.begin_memo`.
10. **Consolidated startup pass (`src/host.blood`):** Mount all startup sources in `HostState.load` before running one `resolve_element_runtimes` + `refresh_element_surfaces` pass.

## Alternatives considered

- **Retiring `Stroke.points` (`Vec<Vec2>`) immediately:** Would save 8 bytes per point, but touches broad existing APIs/tests across `drawing.blood`, `perf_tests.blood`, and `ink_zoom_sweep_tests.blood`. Deferred for a separate focused cleanup.
- **Making `HostState.flush_workspace(false)` itself debounced:** Cleaner single method name, but breaks existing `Clock.Fixed` unit tests in `src/host.blood` that expect immediate persistence. Keeping `flush_workspace` immediate and adding `flush_workspace_debounced` for `main.blood` preserves test contracts without changing unrelated tests.
- **Keeping `std.json.format_pretty` on `WorkspaceSnapshot.encode`:** More readable on disk, but forces a full second JSON parse and re-encode of multi-MB workspaces on every save. Compact single-pass JSON avoids that cost.
- **Modifying `vendor/psychoscript/`:** Rejected to honor the upstream minimal-patch invariant.

## Consequences

- **Benefits:** Eliminates redundant disk reads and multi-MB fingerprint allocations during idle polling, removes `PointerUp` stutter from synchronous pretty-printed clones, keeps live stroke dragging and long active drawing O(1), avoids O(V×N) shape rendering and O(N) pan/wheel landmark scans, cuts VM call roundtrips and `state.units` rebuilds, and reduces idle `PointerMove` and startup work.
- **Costs / trade-offs:** Adds modest cache/bookkeeping state (`id_to_index`, `last_stat_sig`, `KeymapIndex`, `moving_stroke_*`, `active_committed_*`, `last_used_ticks`, `has_svg_surfaces`), compact single-line `state/workspace.json` output, and up to 1.5 s delay before automatic on-disk workspace flush (flushed immediately on `workspace.save` and clean exit). Also fixed a pre-existing bug caught by the new `MoveStroke` regression test where non-cancelled `DragEnd` on `.MoveStroke` left `changed = false`.
- **Verification:** Added 7 targeted regression tests across `src/perf_tests.blood`, `src/input.blood`, `src/host.blood`, `src/content.blood`, `src/drawing.blood`, and `src/shapes.blood`. Verified with `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; 5 unchanged upstream `advice` items in `vendor/psychoscript/`), and `blood test 'hippocompass.' --engine native` (`ok listed=0 picked=180 executed=180 passed=180 failed=0 skipped=0 refused=0`).
