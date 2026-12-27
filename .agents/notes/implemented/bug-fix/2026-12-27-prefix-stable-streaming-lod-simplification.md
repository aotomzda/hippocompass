---
status: implemented
category: bug-fix
topic: Prefix-stable streaming LOD simplification for wobble-free active ink
scope:
  - "src/drawing.blood"
  - "src/perf_tests.blood"
decided: 2026-12-27
supersedes: []
superseded_by: []
---

# Prefix-stable streaming LOD simplification for wobble-free active ink

## Problem

After [active and completed ink LOD parity](2026-12-27-active-completed-ink-lod-parity.md), `InkPrimCache` applied `simplify_centerline_lod` to `doc.active` on every `PointerMove`. Because `simplify_centerline_lod` delegated to global top-down Ramer-Douglas-Peucker (`simplify_centerline_rdp`), moving `points[n - 1]` rotated the top-level chord and re-partitioned earlier segments on every sample—causing already-drawn segments (especially at `Coarse` / `zoom = 0.1`) to shift and shimmer non-stop while drawing.

## Decision

1. **Prefix-stable streaming chord-error simplifier (`src/drawing.blood`):**
   - Replaced `simplify_centerline_rdp` with deterministic left-to-right `simplify_centerline_streaming(points: [Vec2], tolerance: f64) -> Vec<Vec2>`: emits `points[0]`, advances `end` from `2` to `n - 1` committing `points[end - 1]` whenever any intermediate point in `(anchor + 1)..end` exceeds `tolerance`, and emits `points[n - 1]`.
   - Both `simplify_centerline_lod` and `simplify_filtered_lod` call `simplify_centerline_streaming(flat, tol * 0.8)`, guaranteeing every omitted point stays within `<= tolerance`, already-committed prefix segments stay bit-for-bit immutable as new points arrive, and active and completed strokes remain bit-for-bit identical on release across all 4 zoom LODs.
2. **Regression tests (`src/perf_tests.blood`):**
   - Updated the simplifier unit test to `simplify_centerline_streaming` (exact endpoints, bounded curve error, LOD monotonicity) and added a `Coarse` (`zoom = 0.1`) active-stroke prefix-stability test verifying earlier committed primitives in `active_prims` never shift as new samples are appended.

## Alternatives considered

- **Keep global RDP on completed strokes and render active strokes unsimplified (`Detail`)** — strongest case: no change to `src/drawing.blood`. Rejected because it reintroduces the visible line jump on button release fixed in [active and completed ink LOD parity](2026-12-27-active-completed-ink-lod-parity.md).
- **Windowed/chunked RDP on fixed-size point blocks** — strongest case: preserves RDP optimality inside each chunk. Rejected because chunk tails still wobble up to the chunk size and introduce arbitrary seam vertices.

## Consequences

- **Benefit:** Eliminates non-stop wobble/shimmer of already-drawn ink while drawing at zoomed-out LODs, preserves bit-for-bit active-to-completed parity with zero pop on release, and enforces the same `<= tolerance` curve-error bound.
- **Cost / trade-off:** Left-to-right greedy chord simplification can emit slightly more segments (~5–15%) than globally optimal RDP on long smooth arcs.
- **Verification:** `blood check .`, `blood lint .` (0 findings in `src/*.blood`), and `blood test 'hippocompass.' --engine native` (62/62) pass.
