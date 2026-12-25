---
status: implemented
category: architecture
topic: drawing performance monitor
scope:
  - "crates/host/src/draw_diag.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/view.rs"
  - "crates/host/tests/draw_monitor.rs"
  - "crates/host/tests/**"
  - "docs/architecture.md"
  - "README.md"
  - "docs/changelog.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Drawing performance monitor

## Problem

The user reports that freehand drawing feels a little laggy and wants a way to monitor the drawing path's performance before changing any drawing behavior. This is an observability-only increment: it does not change smoothing, geometry, flattening, caching, redraw decisions, input cadence, bindings, config, or persistence.

Likely costs to distinguish with real measurements: every view build with ink re-smooths and re-flattens all completed strokes plus the active stroke, and each pointer move can request an instant redraw while the drawing revision also changes `poll`. Host-side timing cannot see Rune's GPU/paint cost, so the monitor needs to separate host ink-build time, total host view-build time, build cadence, and per-stroke input/sample counts.

Existing host logging is the in-memory `LogBuffer` (used by tests and script console capture) plus a few direct stderr writes for camera persistence errors. There is no lightweight opt-in diagnostics path; the monitor must be off by default, bounded, and independent of script-visible logs.

## Decision

`crates/host/src/draw_diag.rs` is a dedicated host-only diagnostics module, owned by `State` and instrumented from `lib.rs` (drawing/revision/redraw hooks) and `view.rs` (view and ink-build timings/counts). The monitor is observational and leaves all existing drawing and view behavior unchanged.

**Enablement and output.** One environment variable, `HIPPOCOMPASS_DRAW_LOG`, is read at state initialization:

- Unset, empty, or `0`: disabled. The disabled path performs only a cheap option/bool check; it takes no clocks, allocates no counters or strings, performs no formatting/I/O, and changes no existing logs/tests.
- `1` or `stderr`: emit monitor lines to stderr, flushed per line/batch.
- Any other non-empty value: append to that path (create the file if absent; no default location, no writes under `state/`, no LogBuffer insertion, no rotation). Open/write failure logs one bounded warning to stderr and disables monitoring rather than affecting drawing. Paths are used as given; parent directories are not created.

Output goes through a small dedicated sink (stderr, append-file buffered writer, and an in-memory/test sink), never through `LogBuffer` or durable state. Tests inject the sink/config directly and exercise pure parse/format/aggregation code; they do not mutate process environment or depend on real elapsed time. No new dependencies are added.

**Metrics.** IDs, counts, and timings only: no stroke coordinates, colors, payloads, or raw samples. Counters saturate; formatted lines have fixed fields and are bounded in length.

- **Per stroke (emitted at finish or cancel):** stroke id, outcome (`commit`/`cancel`), duration, pointer/drag events delivered, accepted samples, ignored samples (duplicates/non-finite), final raw/filtered/centerline-segment/flattened-point counts, pointer sample rate, and ink-build statistics observed during the stroke (build count, smoothing avg/max, flatten+stroke avg/max, total ink avg/max).
- **Per ink build (accumulated only):** active vs idle (whether a stroke is in progress), completed+active stroke counts, total raw/filtered/flattened-point counts, time spent in world-space smoothing, time spent mapping/flattening/stroking the path, total ink-build time, and total host view-build time. This exposes growth with stroke count/length and the 0.1-point adaptive flatten point count without logging every build.
- **Redraw causes:** before each ink build, record which causes were observed since the previous build: `drag-input` (the viewport drag handler requested an instant redraw for a drawing change), `poll-drawing-revision` (the poll loop observed a drawing revision change), their combination, or `other` when neither was recorded. Summary counts per cause expose one-vs-two builds per pointer move.
- **Rolling summary (at most once per second while ink builds occur):** builds in the window, active/idle build counts, build interval avg/max, builds/second, ink-build and smoothing/flatten+stroke and total-view timing avg/max, peak/total stroke and point counts, and redraw-cause counts. A summary is emitted only on a later ink build after the window elapses (and may be flushed on stroke completion where appropriate); there is no new timer, wake, poll, or redraw. Windows with no ink builds emit nothing.

Timing uses `std::time::Instant` only on enabled paths; output rounds to readable microseconds/milliseconds. This monitor measures host-side work only and makes no claim about Rune GPU/paint cost.

**Non-goals.** No smoothing/curve/geometry/flatten changes, no geometry caching or incremental rendering, no redraw/input/config/binding changes, no per-view verbose trace mode, no in-app panel/overlay, no automation of benchmarks, and no log rotation or durable metrics history. If measurements identify a hotspot, optimizing the drawing path is a separate approved change.

## Alternatives considered

- **`HIPPOCOMPASS_DRAW_LOG` with stderr or append-file destination (chosen)** — strongest case: terminal runs see lines immediately while desktop/launcher runs can capture a file; no default files and zero work when off. Rejected alternatives: stderr-only misses non-terminal file capture without shell redirection; file-only requires a path even for quick terminal checks.
- **Per-view detailed trace** — strongest case: exact per-build samples. Rejected because it is noisy, much higher volume/overhead, and unnecessary when per-stroke totals plus 1s summaries expose the relevant cadence and costs.
- **Reuse `LogBuffer` / `State::logs()`** — strongest case: existing diagnostics accumulation and test inspection. Rejected because it is not presented to normal app users (especially desktop), grows unbounded in memory, and would pollute existing log assertions/captures. A dedicated sink with in-memory test support keeps monitoring separate.
- **Write logs under `state/` by default or add a UI panel** — strongest case: no environment setup/visible inspector. Rejected to avoid durable-state pollution and default UI/no-default-furniture changes; explicit env output is opt-in.
- **Optimize now (cache completed ink, skip rebuilds, coalesce input redraws)** — strongest case: immediate possible speedup. Rejected for this scope by the user's monitor-only request; changing the drawing process before measuring could obscure or introduce behavior regressions. The monitor is designed to produce the evidence for a later optimization decision.
- **Add a tracing/metrics dependency or benchmark harness** — strongest case: richer sinks/tooling. Rejected as unnecessary for bounded host-side counters/timings; standard library timing/writing suffices and keeps the host dependency-free.

## Consequences

- **Benefit:** users can opt into readable per-stroke and rolling timing/count/cadence logs with no behavior or default-path change; zero clocks/allocations/I/O when disabled; metrics directly distinguish active-stroke work, all-stroke rebuild cost, flattening vertex growth, per-move sample rates, and one-vs-two redraw causes.
- **Cost / trade-off:** enabled monitoring adds a few time reads/counters per build and synchronous line writes (bounded; can itself add small overhead, so use only while investigating). It cannot attribute Rune paint/GPU time; if host timings are small while cadence still lags, downstream paint/input is the remaining suspect. No rotation/retention for a file path; user controls the destination. Log format is diagnostic and not a stable public API.
- **Validation:** authoritative target `cargo fmt --all -- --check`, `cargo build -p hippocompass-host`, and `cargo test -p hippocompass-host` pass 216 tests (15 library tests including 13 `draw_diag`; 11 `draw_monitor` integration tests) with `git diff --check` clean; unit/integration tests cover env-string parsing (unset/empty/`0` disabled, `1`/`stderr`, path), disabled-mode zero sink/clock/formatted work, bounded/saturating formatting without coordinates/colors, window aggregation/timing and cause combinations (`drag-input`, `poll-drawing-revision`, both, `other`), commit/cancel per-stroke summaries with sample/ignored/build counts, file/stderr sink failure fallback, and no changes to `State::logs()`, drawing operations, view output, redraw behavior, config, or persistence. An empty-workspace smoke with `HIPPOCOMPASS_DRAW_LOG` set to a temp path created an empty log with no monitor lines and no `state/` side effects; README test count is 216.
- **Docs:** `docs/architecture.md` (diagnostics module/env/output/metrics, observational only), `README.md` (env flag, capture examples, test count 216), and `docs/changelog.md` are updated. No scripting capability, root `config.json`, state files, proof content, or other notes changed.
