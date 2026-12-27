---
status: implemented
category: architecture
topic: Completed-ink simplification, zoom LOD, and world-space tile culling
scope:
  - "src/drawing.blood"
  - "src/view.blood"
  - "src/host.blood"
  - "src/perf_tests.blood"
  - "AGENTS.md"
  - "README.md"
  - "docs/architecture.md"
  - "docs/changelog.md"
decided: 2026-12-26
supersedes: []
superseded_by: []
---

# Completed-ink simplification, zoom LOD, and world-space tile culling

## Problem

A `--release` (Clang 23, `1280×800`) scaling benchmark combining unmodified `scripts/proof/{init,card}.js` (2 isolated node VMs, 16 Elements) with 1–2,001 visible 64-point sinusoidal strokes through `ui.Scene.step_with(..., host_draw)` showed that host ink work was O(1) (`1–12 µs` active `extend`, `8–19 µs` pan/zoom, `15–75 µs` `finish`) and proof JS host work stayed flat (~2.7–5.1 ms), while `pkg/ui` `ui.Scene.step_with` scaled linearly with total `completed_prims` (`280 µs` @ 1 stroke → `9.4 ms` @ 201 → `22.2 ms` @ 501 → `44.1 ms` @ 2,001 / 127,878 prims), crossing a 16.6 ms (60 Hz) budget around ~350 dense visible strokes on Colab vCPU:

1. `pkg/ui`'s `View.begin_memo` skips the user closure on memo hit, but still replays all cached strokes into `decl.strokes` and projects all of them into `fb.strokes` every frame.
2. `InkPrimCache` held one flat unculled `completed_prims` array (~500 `canvas_static` chunks at 2,001 strokes), paying per-frame cost for off-screen strokes and invalidating the whole memo on every commit.
3. `filter_centerline` only dropped micro-moves below `width * (0.5 / 4.5)`, producing ~64 segments per 64-point stroke.

## Decision

Approved decisions (2026-12-26): **tile-local draw order** across tile boundaries, **all three zoom LOD tiers (`Fine`/`Medium`/`Coarse`) + RDP simplification + world-space tiling shipped together**, and **no upstream `anomalyco/blood` issue filed** for now.

1. **RDP simplification and 3 discrete zoom LOD tiers (`src/drawing.blood`):**
   - Added `InkLod` (`Fine` `zoom >= 0.75` tol `0.18 * width`, `Medium` `zoom >= 0.25` tol `0.50 * width`, `Coarse` `< 0.25` tol `1.50 * width`) with `for_zoom`, `tolerance`, and `tag`.
   - Added exact `f64` `point_segment_dist_sq`, iterative stack-based `simplify_centerline_rdp` (preserving exact first/last anchors and point order), shared Stage-2 `centerline_from_filtered`, `simplify_filtered_lod`, and `stroke_centerline_lod_stats`.
   - `stroke_centerline_stats` remains unsimplified (preserving bit-exact parity with `ActiveStrokeFilter`); `CachedStrokeWorld` stores Stage-1 `filtered` points plus the `Fine`-simplified `centerline`. `DrawingDocument` raw samples/styles/ids/JSON remain untouched.
2. **World-space spatial tiling and lazy LOD layers (`src/view.blood`, `src/host.blood`):**
   - Partitioned completed ink into fixed `1024×1024` world-space `InkTile`s keyed by sorted `(ty, tx)` via midpoint assignment (zero duplicate segments across tiles), each maintaining its own padded world AABB and monotonic `rev`.
   - Replaced `InkPrimCache`'s flat `completed_prims` array with three lazy `InkLodLayer`s (`fine`, `medium`, `coarse`) synced strictly on demand for `InkLod.for_zoom(vt.zoom)`. Pan/zoom within an LOD or returning to an already-built LOD hits with zero rebuilds; committing a stroke bumps `rev` only for touched tile(s).
   - `emit_world_ink_tiles` culls off-screen tiles against `vt.visible_world_rect(0.0)` and wraps each visible tile in `v.begin_memo("t_${lod}_${tx}_${ty}", tile.rev)` inside the existing O(1) `Style.scale` world transform wrapper (`emit_world_ink_layer` remains for the active stroke).
   - `src/host.blood` passes `vt.zoom` into `InkPrimCache.sync_with_diag`; disabled `HIPPOCOMPASS_DRAW_LOG` stays zero-work.

## Alternatives considered

## Consequences

- **Before/after `--release` benchmark (Clang 23, `1280×800`, unmodified `scripts/proof/{init,card}.js` + 64-pt strokes):**

  | Dense strokes | Prims (before → after) | Stopwatch `ui µs` | Card Press `ui µs` | Active `extend` `ui µs` | Pan/Zoom `ui µs` |
  |---:|---:|---:|---:|---:|---:|
  | 1 | 33 → 29 | 280 → 160 | 253 → 148 | 229 → 104 | 216 → 110 |
  | 51 | 3,202 → 891 | 2,666 → 448 | 2,642 → 400 | 2,680 → 377 | 2,040 → 442 |
  | 201 | 12,771 → 3,453 | 9,427 → 1,304 | 8,633 → 1,247 | 8,407 → 1,200 | 7,900 → 1,078 |
  | 501 | 31,940 → 8,565 | 22,245 → 3,204 | 22,160 → 3,048 | 21,065 → 2,928 | 18,873 → 2,755 |
  | 1,001 | 63,909 → 17,077 | 39,963 → 7,244 | 40,366 → 5,985 | 22,963 → 5,763 | 18,468 → 5,300 |
  | 2,001 | 127,878 → 34,089 | 44,127 → 11,651 | 41,643 → 11,857 | 43,944 → 12,109 | 35,768 → 10,147 |

  - **Zoom LOD sweep at 2,001 dense strokes:** `Fine` (`1.0`): 34,089 prims / 11.5 ms; `Medium` (`0.5`): 14,103 prims / 4.8 ms; `Coarse` (`0.2`): 14,049 prims / 5.2 ms.
  - **4×4 tiled world distribution (2,001 strokes across 16 tiles, viewing tile `(0, 0)`):** 34,017 total prims → 2,138 visible `fb.strokes` → **837 µs** (~53× faster than the 44.1 ms untiled baseline).
- **Trade-offs:** tile-local draw order across tile boundaries for overlapping semi-transparent strokes; small extra CPU cost once on `finish()` for RDP simplification; bounded session-only memory for per-tile metadata and cached LOD layers.
- **Validation:** added 2 tests in `src/perf_tests.blood` (RDP anchor/error-bound/LOD monotonicity; tile commit isolation, border-crossing AABB visibility, off-screen culling, and lazy LOD caching). `blood check .`, `blood lint .` (0 findings in `src/*.blood`), `blood test 'hippocompass.' --engine native` (33/33), `blood build --dev`, and `blood build --release` pass.
