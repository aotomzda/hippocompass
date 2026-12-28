---
status: implemented
category: architecture
topic: Ink pipeline simplification
scope:
  - "src/drawing.blood"
  - "src/view.blood"
  - "src/host.blood"
  - "src/perf_tests.blood"
decided: 2026-12-28
supersedes: []
superseded_by: []
---

# Ink pipeline simplification

## Problem

After landing world-space tiling, active-ink fast paths, `UndoTree`, and capture-scale smoothing, the ink pipeline carried duplicated caching and geometry code plus dead pre-`UndoTree` scaffolding:

1. `InkWorldCache` (`src/drawing.blood`) duplicated revision/prefix validation alongside `InkPrimCache` (`src/view.blood`), retained full filtered `Vec<Vec2>` arrays only to read `.len()`, and was bypassed for off-screen strokes (causing `sync_lod_layer` to re-smooth them up to 4× across LODs) and when `collect_diag = true`.
2. `ActiveStrokeFilter.centerline_with_stats` re-implemented Stage-2 midpoint `.Quad` / sharp-`.Line` construction and tail handling instead of calling `centerline_from_filtered`.
3. `InkPrimCache.sync_with_diag` duplicated `sync_active_only`, `emit_world_ink_layer` duplicated `emit_world_ink_tiles`'s transform math, `point_to_seg_dist_sq` duplicated `point_segment_dist_sq`, `simplify_filtered_lod` duplicated `simplify_centerline_lod`, and `HostState.sync_caches` / `sync_caches_timed` duplicated scene/grid cache sync.
4. `MAX_INK_HISTORY`, `DrawingDocument.to_json`, `Stroke.to_json`, and `StrokeVariability.as_str` were dead/unreachable from production code.

## Decision

1. **Fold `InkWorldCache` into `InkPrimCache` (`src/drawing.blood`, `src/view.blood`, `src/host.blood`):**
   - Remove `CachedStrokeWorld`, `InkWorldCache`, and `HostState.ink_cache`.
   - Add `BaseStrokeCache { stroke_id, filtered_len, centerline }` plus `base_entries`, `base_completed_rev`, `base_mutated_rev`, `smoothed_count`, and `sync_base(doc)` directly on `InkPrimCache`.
   - Simplify `sync_lod_layer` to consume `base_entries` directly across all 4 zoom LODs (including when `collect_diag = true`), guaranteeing each completed stroke is smoothed at most once.
2. **Deduplicate ink pipeline helpers (`src/drawing.blood`, `src/view.blood`, `src/host.blood`):**
   - Rewrite `ActiveStrokeFilter.centerline_with_stats` to temporarily adjust/restore `f.prefix` and call `centerline_from_filtered(f.prefix)` directly.
   - Extract `InkPrimCache.sync_active_layer` (shared by `sync_with_diag` and `sync_active_only`), `WorldInkTransform` / `world_ink_transform` (shared by `emit_world_ink_tiles` and `emit_world_ink_layer` while preserving `INK_COMPLETED_KEY` / `INK_ACTIVE_KEY`), and `HostState.sync_scene_and_grid_caches`.
   - Reuse `point_segment_dist_sq` in `DrawingDocument.hit_test` (with `len_sq <= 1.0e-12`) and delegate `simplify_filtered_lod` to `simplify_centerline_lod`.
3. **Delete dead code while keeping placeholder schema fields (`src/drawing.blood`):**
   - Remove `MAX_INK_HISTORY`, `DrawingDocument.to_json`, `Stroke.to_json`, and `StrokeVariability.as_str`.
   - Keep `Stroke.{pressures, simulate_pressure}` and `StrokeStyle.{opacity, variability, streamline}` intact (safe pass).

## Alternatives considered

- **Keep `InkWorldCache` visibility-lazy and also skip off-screen strokes in `InkLodLayer`** — strongest case: avoids smoothing far-off-screen strokes before they enter view. Rejected because `InkLodLayer` needs every committed stroke indexed once per LOD tile, and keeping two parallel caches with per-stroke `Vec<Vec2>` storage cost more memory and complexity than single-pass `BaseStrokeCache`.
- **Full pass removing placeholder ink fields (`pressures`, `simulate_pressure`, `variability`, `streamline`, `opacity`)** — strongest case: shrinks `Stroke` and `StrokeStyle` further. Rejected for this pass to keep the change strictly non-breaking against planned variable-width/pressure ink work.

## Consequences

- **Benefit:** Net code reduction with a single base-stroke cache owned by `InkPrimCache`, zero redundant Stage-1/Stage-2 smoothing across LODs or diagnostic runs, no full filtered `Vec<Vec2>` retention per completed stroke, and guaranteed active/completed Stage-2 parity by construction.
- **Cost / trade-off:** Off-screen newly committed strokes are smoothed once into `base_entries` on commit instead of waiting until panned into view.
- **Verification:** `blood check .`, `blood lint .` (0 findings in `src/*.blood`), `blood test 'hippocompass.' --engine native` (89/89), `agent_notes.py validate`, and `check_repo.py`. Related: [ink simplification and world tiling](2026-12-26-ink-simplification-and-world-tiling.md), [active-ink fast path](2026-12-27-active-ink-fast-path.md), [capture-scale-aware ink smoothing](../bug-fix/2026-12-28-capture-scale-ink-smoothing.md).
