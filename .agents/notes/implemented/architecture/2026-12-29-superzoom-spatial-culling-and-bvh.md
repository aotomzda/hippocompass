---
status: implemented
category: architecture
topic: Super-zoom spatial culling, occupancy bitmasks, chunk AABBs, empty safe-box, and cover occlusion
scope:
  - "src/view.blood"
  - "src/perf_tests.blood"
  - "docs/internals/ink-pipeline.md"
  - "docs/internals/render-caching.md"
  - "docs/history/changelog.md"
decided: 2026-12-29
supersedes: []
---

# Super-zoom spatial culling, occupancy bitmasks, chunk AABBs, empty safe-box, and cover occlusion

## Problem

After landing the [multi-scale ink pyramid, `f64` `log_zoom` camera, adaptive smoothing, and `f64` spatial index](2026-12-29-multiscale-ink-pyramid-and-log-zoom.md), worst-case wheel hitches dropped `3.6×` (`40,670 → 11,258 µs`) and tile counts dropped `10.9×` (`7,892 → 722`), **but** `wheel_us` p50/p95 rose on accumulated hollow/concentric scenes (`ALL`: `128/2996/11258 µs`; `concentric-out-in-screen`: `2428/3844/10497 µs`; `tangent-world`: `512/3366/8294 µs`).

Research into infinite-canvas deep-zoom vector rendering (segment/sub-path BVHs, tile bitmasks, temporal empty-space coherence, and thick-stroke occlusion) and profiling `src/view.blood` pinpointed three root causes:

1. **Pre-AABB `libm` `hypot` calls:** `superzoom_clip_quad` called `std.f64.hypot()` up to 4 times per segment *before* rejecting segments via a 4-float AABB check.
2. **Whole-octave / whole-stroke scans for hollow curves:** `sync_superzoom` scanned every stroke (`O(N_coarse)`) and every segment (`O(S)`) of concentric/border strokes whose outer AABBs enclosed the viewport.
3. **No temporal safe-box or opaque occlusion:** monotonic zoom-in inside verified empty hollow space re-scanned every coarse octave on every click, and stacked opaque thick strokes emitted redundant full-viewport cover primitives.

## Decision

Implemented a 5-layer geometric acceleration stack in `src/view.blood` (`a2f4e93`):

1. **`8×8` (`u64`) tile occupancy bitmask & tile stroke index:** added `occ_mask: u64` and deduplicated `stroke_indices: Vec<u64>` to `ScaleTile`, plus `max_hw_w` and `max_seg_overhang_w` to `ScaleOctave`. Unpadded centerline segment AABBs set sub-cell bits in `occ_mask` via `tile_subcell_mask` so empty tiles and hollow interiors are rejected in O(1).
2. **Per-stroke 16-segment sub-path chunk AABBs:** added `SegChunk` (`56` bytes, `Copy`, `INK_SUPERZOOM_CHUNK_SEGS = 16`) on `BaseStrokeCache.chunks`, built once in `sync_base` (`build_centerline_chunks`) so `append_superzoom_stroke` skips off-screen runs in 1 AABB check instead of scanning all segments.
3. **AABB-first, zero-`hypot` squared-distance clipping:** reordered `superzoom_clip_line` and `superzoom_clip_quad` to run 4-float AABB rejection first, then world-space squared Euclidean reject (`reject_r_w_sq`), then squared cover check (`cover_lim_w_sq`)—calling `std.f64.sqrt` only inside the rare `hw_px > INK_SUPERZOOM_SAFE_HW_PX * 2.0` tangent-edge branch.
4. **Temporal empty-space safe-box coherence:** tracked `superzoom_empty_{valid, mut_rev, x0, y0, x1, y1, min_z, min_k}` on `InkPrimCache`. Monotonic zoom-in inside the verified empty box returns in O(1) when `new_min_k >= empty_min_k`, and scans only newly crossed octaves `[new_min_k, empty_min_k)` otherwise—tightening the safe-box bounds `(x0..x1, y0..y1, min_z)` to the current verified viewport whenever `empty_min_k` is lowered (fixing a caught invariant bug in `scale-octave pyramid...`).
5. **Tile-indexed octave scan & opaque full-viewport cover occlusion:** extracted `scan_superzoom_octave` to probe `(tx0..tx1, ty0..ty1)` against `occ_mask` when `nx * ny <= min(16, tiles.len() * 2)` (falling back to reverse `oct.stroke_indices` for huge thick-stroke query pads). Iterates candidate strokes newest-first; when an opaque stroke (`a >= 0.999`) triggers `superzoom_emit_cover`, truncates its partial segments, returns `.Some(cover)`, and stops scanning coarser octaves behind it—emitting `cover` underneath `detail_out`.

## Alternatives considered

- **Full per-segment BVH/R-tree inside each stroke** — stronger asymptotic pruning for 10,000+ segment single strokes, but adds pointer/array tree build overhead and memory for typical 32–129 segment freehand strokes. Contiguous 16-segment `SegChunk` AABBs + `8×8` tile `occ_mask` capture nearly all pruning with zero pointer chasing and O(1) build cost.
- **Persistent per-wheel-click screen-space clip cache across octaves** — adds complex per-octave invalidation state on pan/zoom; empty-space safe-box + tile `occ_mask` + chunk AABBs keep active non-empty tangent scenes fast (`144–164 / 923–963 µs`) with a minimal invariant.

## Consequences

- **Before / after (`HIPPOCOMPASS_INK_CIRCLE_SWEEP=1 --release --engine native`, `1e-6..1e6`, 232 levels, 2,942 circles, 3,906 wheel clicks):**
  - `concentric-out-in-screen` `wheel_us`: `2428/3844/10497` → **`28/97/170 µs`** (**86.7× / 39.6× / 61.7×**)
  - `concentric-out-in-world` `wheel_us`: `917/3226/11258` → **`21/69/189 µs`** (**43.7× / 46.8× / 59.6×**)
  - `tangent-screen` `wheel_us`: `364/1206/5282` → **`144/963/6166 µs`** (**2.5× / 1.3×**)
  - `tangent-world` `wheel_us`: `512/3366/8294` → **`164/923/2896 µs`** (**3.1× / 3.6× / 2.9×**)
  - `moving-areas-screen` `wheel_us`: `240/2503/6029` → **`12/644/1059 µs`** (**20.0× / 3.9× / 5.7×**)
  - `reinspection-screen` `wheel_us`: `30/112/203` → **`2/4/14 µs`** (**15.0× / 28.0× / 14.5×**)
  - `reinspection-world` `wheel_us`: `20/98/162` → **`5/6/54 µs`** (**4.0× / 16.3× / 3.0×**)
  - `ALL`: `wheel_us` `128/2996/11258` → **`18/487/6166 µs`** (**7.1× / 6.2× / 1.8×**), `draw_us` `5/20/65` → `4/5/36`, `commit_us` `114/207/6147` → `108/172/4252`, `ui_us` `1651/7607/17615` → `1090/3821/9038`, elapsed `55.0 s` → **`30.3 s`**, roundness and tile counts unchanged (`0.160 px` dense, `0.721 px` `sparse32`, `max_total_tiles = 722`).
- **`HIPPOCOMPASS_PERF_PROBE=1` (`--release --engine native`):** `PERF_PROBE 2001`: `ext_host_us = 41`, `commit_host_us = 135`, `panzoom_host_us = 44`; `LOD_SWEEP zoom=0.2 lod=mid tiles=48 fb_strokes=52226 ui_us=12307`; `TILED_4X4 strokes=2001 tiles=177 visible_fb_strokes=8084 ui_us=2477`.
- **Verification:** `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`), `blood test 'hippocompass.' --engine native` (`123/123` passed, including new unit test `"super-zoom tile occupancy mask, chunk AABBs, empty safe-box, and opaque cover occlusion stay exact and bounded"`), `blood build --dev`, `blood build --release`, `HIPPOCOMPASS_INK_CIRCLE_SWEEP=1`, `HIPPOCOMPASS_PERF_PROBE=1`, `agent_notes.py validate`, and `check_repo.py --notes --diff-check`.
