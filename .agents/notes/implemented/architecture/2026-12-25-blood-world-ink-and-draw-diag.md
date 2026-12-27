---
status: implemented
category: architecture
topic: Blood world-space ink transform and opt-in draw diagnostics
scope:
  - "src/drawing.blood"
  - "src/view.blood"
  - "src/paths.blood"
  - "src/draw_diag.blood"
  - "src/host.blood"
  - "src/main.blood"
  - "src/perf_tests.blood"
  - "AGENTS.md"
  - "README.md"
  - "docs/architecture.md"
  - "docs/index.md"
  - "docs/problems.md"
  - "docs/roadmap.md"
  - "docs/changelog.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Blood world-space ink transform and opt-in draw diagnostics

## Problem

1. `InkPrimCache` previously stored projected viewport-space `CanvasPrim`s keyed by `(revision, TransformKey)`. Every camera pan, zoom, or viewport resize rebuilt the completed ink layer across all visible strokes, scaling CPU work with stroke count even though `pkg/ui` supports GPU-side scale/translate transforms and memoized pure canvases (`View.canvas_static` + `View.begin_memo`).
2. The Blood host lacked the opt-in `HIPPOCOMPASS_DRAW_LOG` diagnostic monitor (`src/draw_diag.blood`), leaving no way to observe stroke commit/cancel counts, build timings, or cache hit/miss rates with zero disabled overhead.
3. Root and `docs/` files (`AGENTS.md`, `README.md`, `docs/problems.md`, `docs/roadmap.md`) still carried stale Rust/Rune (`crates/host`, `cargo`, `Rune lockstep pin`, `exp/thin-host`) sections on the `blood` branch.

## Decision

1. **O(1) world-space pan/zoom ink layer (`src/drawing.blood`, `src/view.blood`, `src/host.blood`):**
   - `InkPrimCache` now stores **world-space** `CanvasPrim`s keyed solely by `completed_revision` (completed layer) and `revision` (active layer), appending only newly committed strokes on `finish()` and checking stroke-id prefix equality for rollback safety.
   - `emit_world_ink_layer` in `src/view.blood` splits the canonical camera offset `(tx, ty)` into non-negative `pad` (`pos_x`, `pos_y`) and an anchor-shifted `scale: 2.0` (`anchor_x: 1.0, anchor_y: 1.0`) wrapper of fixed size `(neg_x, neg_y)`, then nests `scale: vt.zoom * 0.5` (`anchor_x: 0.0, anchor_y: 0.0`) around `v.begin_memo("world", memo_stamp)` containing chunked pure `canvas_static` boxes.
   - `pkg/ui`'s `routing/projection.blood` evaluates `total_scale = 2.0 * (vt.zoom * 0.5) = vt.zoom` (exact power-of-2 IEEE-754 arithmetic) and shifts by `(pos_x - neg_x, pos_y - neg_y) = (tx, ty)` while clipping off-screen strokes against `VIEWPORT_KEY`'s `clip_children: true` rect.
   - Added `stroke_centerline_stats` and `ActiveStrokeFilter.centerline_with_stats` in `src/drawing.blood` so enabled diagnostics obtain exact filtered-point and segment counts without extra passes when disabled.
2. **Opt-in `HIPPOCOMPASS_DRAW_LOG` monitor (`src/paths.blood`, `src/draw_diag.blood`, `src/host.blood`, `src/main.blood`):**
   - Added `ENV_DRAW_LOG` (`HIPPOCOMPASS_DRAW_LOG`) and `Paths.draw_log`; `parse_draw_log` accepts unset/empty/`"0"` (disabled), `"1"`/`"stderr"` (stderr), or any other non-empty string (append/create file path without creating parent directories).
   - `DrawDiag` is structurally zero-work when disabled (`enabled: false`, `monitor: .None`; hooks return immediately with zero clock reads, allocations, formatting, or I/O).
   - Enabled monitoring records per-stroke `commit`/`cancel` lines (bounded 1536 bytes, FIFO pending cap 16 via head index) and ~1 s `rolling` summaries (saturating counters, `completed_hits`/`completed_misses`/`active_hits`/`active_misses`, redraw causes `drag`/`poll`/`both`/`other`), never touching `HostState.logs` or `state/workspace-view.json`. File-open/write failures emit one bounded warning (256 bytes) to stderr and disable monitoring.
   - Added `_at` pointer/hold entrypoints plus `sync_if_unmonitored` and `sync_caches_timed` on `HostState` so monitored runs measure actual smoothing and prim-build work rather than pre-warming the cache.
3. **Blood branch documentation cleanup:**
   - Updated `AGENTS.md`, `README.md`, `docs/problems.md`, `docs/roadmap.md`, `docs/architecture.md`, `docs/index.md`, and `docs/changelog.md` to reflect the native Blood host as the current implementation on the `blood` branch while pointing to `docs/history.md` and `exp/thin-host` for legacy Rust/Rune context.

## Alternatives considered

## Consequences

- **Benefit:** Camera pan, zoom, and viewport resize produce zero `completed_misses` and zero stroke re-smoothing; finishing stroke #N+1 appends only that one stroke in O(1); `pkg/ui` transforms and viewport-clips the memoized world-space ink layers directly; `HIPPOCOMPASS_DRAW_LOG` provides opt-in observability with zero disabled overhead; `blood` branch docs no longer give contradictory Cargo/Rune instructions.
- **Validation:** `src/perf_tests.blood` verifies pan/zoom zero completed rebuilds, `+1` append on stroke #201, and `ui.Window.headless(.Dark)` GPU stroke coordinate/width parity across `(0, 0) @ 1.0`, `(300, 250) @ 1.0`, `(-300, -200) @ 1.0`, `(150, 100) @ 4.0` (negative `tx, ty`), `(40, -20) @ 3.5`, `(-100, 80) @ 0.25`, off-screen culling, and pan-back. `src/draw_diag.blood` covers `parse_draw_log`, disabled zero-work, commit/cancel/rolling/causes/overflow cap, file append + missing-parent open failure (`MemFs`), and `HostState` integration (`Clock.Test`). `blood check .`, `blood lint .` (0 warnings/advice in `src/*.blood`), `blood test 'hippocompass.' --engine native` (31/31), `blood build --dev`, and `blood build --release` pass.
