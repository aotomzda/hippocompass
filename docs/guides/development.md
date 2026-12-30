# Development, diagnostics, and profiling

Operational guide for building, running, diagnosing, and benchmarking the native Blood host on the `blood` branch. For quick start see [README](../../README.md); for Blood and PsychoScript pins/upgrades see [Upstream updates](upstream-updates.md).

## Linux GUI setup

Headless tests (`blood test 'hippocompass.' --engine native`) run without GUI libraries. Opening a native window requires Clang 19+, a Vulkan driver, `wgpu-native` v29, and the Linux `-dev` packages probed by `pkg/ui`; without them, builds succeed with stubs and `ui.run` exits with code `2`.

1. Install `wgpu-native` v29 directly into `/usr/local` (do **not** use `$HOME/.local/wgpu-native` + `BLOOD_CC`, which Blood's external `.Blood` package sandbox rejects; see [`anomalyco/blood#5959`](https://github.com/anomalyco/blood/issues/5959)):
   - Headers: `/usr/local/include/webgpu/webgpu.h` and `/usr/local/include/webgpu/wgpu.h`
   - Library: `/usr/local/lib/libwgpu_native.so`
   - Run `sudo ldconfig`
2. Install the Linux `-dev` headers probed by `pkg/ui`: `libwayland-dev`, `libxcb1-dev`, `libxcb-randr0-dev`, `libxkbcommon-dev`, `libfontconfig-dev`, `libfreetype-dev`, and `libharfbuzz-dev`.
3. Rebuild without `BLOOD_CC` (clearing cached `ui` C objects if an earlier headerless build cached them): `blood run --release`.

Note: on `pkg/ui` `v0.0.26`, the Linux X11/Wayland shells support primary, secondary, and middle mouse buttons (including middle-drag pan) and vertical wheel scroll, while horizontal scroll is still dropped by `pkg/ui`'s Linux shells.

## Desktop launcher (Linux)

Install a per-user `.desktop` entry and `~/.local/bin/hippocompass-dev-launch` symlink from a source checkout (no `sudo`):

```bash
packaging/install-dev-desktop.sh
```

The launcher checks `package.blood` / `workspace.blood` and runs `blood run --release` (falling back to `$HIPPOCOMPASS_HOST_BIN` or `$ROOT/hippocompass`), defaulting to `--tool scripts/proof` when no `--tool` argument or `HIPPOCOMPASS_TOOL` env var is set.

## Environment variables and CLI flags

Explicit CLI flags (`--tool DIR`, `--tool=DIR`, `--extensions DIR`, `--extensions=DIR`) win over environment variables; empty env values are ignored:

- `HIPPOCOMPASS_CONFIG`: path to `config.json` (default: `./config.json`).
- `HIPPOCOMPASS_STATE`: path to persisted view state JSON (default: `./state/workspace-view.json`, gitignored, atomic writes, `center` + `zoom` only).
- `HIPPOCOMPASS_WORKSPACE`: path to durable schema-v1 workspace store JSON (default: `./state/workspace.json`, gitignored, atomic writes; ink strokes + pen defaults, host-owned `Element` nodes, and `ScriptUnit` bounds/lifecycle/hot-state snapshots; Day-0 blank invariant).
- `HIPPOCOMPASS_TOOL` / `--tool DIR`: optional mounted PsychoScript content directory (default: none).
- `HIPPOCOMPASS_EXTENSIONS` / `--extensions DIR`: optional multi-extension directory loading immediate non-dot/non-underscore subdirectories in sorted order (default: none).
- `HIPPOCOMPASS_EXTENSION_CACHE`: optional directory override for cloned GitHub extensions (default: `<workspace-dir>/extensions-cache`).
- `HIPPOCOMPASS_OPENCODE` / `--opencode`: opt-in loopback bridge to a running local OpenCode v2.6.7 server (`service.json` Basic auth, restricted strictly to free Go-subscription models `opencode-go/beam-contributor` and `opencode-go/iceman-contributor-free`). Launch cleanly with just the Drawing Board toolbar & Agent Studio dock (or use `--extensions scripts/extensions` to mount all reference extensions):
  ```bash
  blood run --release -- --opencode --tool scripts/extensions/agent-studio
  ```
- `HIPPOCOMPASS_OPENCODE_URL` / `--opencode-url URL`: optional explicit loopback OpenCode URL override (non-loopback URLs are rejected).
- `HIPPOCOMPASS_OPENCODE_SERVICE` / `--opencode-service PATH`: optional override for OpenCode `service.json`.
- `HIPPOCOMPASS_OPENCODE_LIVE_TEST`: set to `1` to enable the opt-in live smoke test (`opencode_live_smoke`) against the local OpenCode daemon.
- `HIPPOCOMPASS_DRAW_LOG`: opt-in drawing monitor sink (see below).
- `HIPPOCOMPASS_PERF_PROBE`: opt-in headless CPU scaling benchmark (see below).
- `HIPPOCOMPASS_INK_CIRCLE_SWEEP`: opt-in scroll-wheel zoom-sweep circle roundness and performance ink test (see below).
- `HIPPOCOMPASS_SEED_STROKES`: opt-in startup stroke seeding for GUI stress testing (see below).

## Drawing performance diagnostics (opt-in)

`HIPPOCOMPASS_DRAW_LOG` enables the host-only observational drawing monitor (`src/draw_diag.blood`); it is off by default with zero clock reads, allocations, or I/O:

- unset, empty, or `0`: disabled;
- `1` or `stderr`: emit bounded `hippocompass-host: draw-monitor: ...` lines to stderr;
- any other non-empty value: append to that file path (creating it if absent; parent directories are never created). Open/write failures emit one bounded warning to stderr and disable monitoring.

```bash
HIPPOCOMPASS_DRAW_LOG=stderr blood run
HIPPOCOMPASS_DRAW_LOG=/tmp/hippocompass-draw.log blood run -- --tool scripts/proof
```

Lines include per-stroke `commit`/`cancel` summaries (id, outcome, duration, pointer events, accepted/ignored, raw/filtered/segments, rate, build timings) and ~1 s `rolling` summaries (build cadence, stage/view averages and maxima, peak/total counts, redraw-cause counts, and ink-cache hit/miss counts). Never writes to `HostState.logs` or `state/`.

## Developing extensions (hot reload)

Extensions are PsychoScript directories mounted via `--extensions DIR`, `HIPPOCOMPASS_EXTENSIONS`, configured `extensions` in `config.json`, or declarative `scene.nodes`. The host hot-reloads them on the 200 ms watch cadence without restarting:

- **Atomic writes**: write files via temp + rename so scans never observe partial sources.
- **Fingerprint stability**: the host reloads only when the source fingerprint changes; to avoid churn on in-progress edits, prefer saving in complete, coherent steps.
- **Transactional safety**: `mount_or_reload_unit` builds a candidate VM in isolation and rolls back to the last-good unit on any failure; a bad edit never replaces the running extension (it surfaces as an error card/log).
- **Hot state**: implement `saveHotState`/`loadHotState` so UI state survives reloads.
- **Mid-clone safety (GitHub/remote)**: clone into a temp dir, then atomically rename into the cache; only load when `.hippocompass-ready` and `init.js`/`init.ts` are present.
- **Heavy refactors**: temporarily set `enabled: false` in config or test with `--tool` in isolation, then re-enable.
- **CLI vs config**: `--extensions` and config `extensions` use distinct origins; they do not clobber each other.

## Scaling perf probe (headless and full GUI, opt-in)

### Headless CPU probe (`blood test`)

`src/perf_tests.blood` includes an opt-in scaling benchmark (`perf probe: proof cards with scaling ink`) that returns immediately during normal `blood test` runs unless `HIPPOCOMPASS_PERF_PROBE` is set to a non-empty value other than `0`:

```bash
BLOOD_NO_VERDICT_CACHE=1 HIPPOCOMPASS_PERF_PROBE=1 \
  blood test 'hippocompass.' -k 'perf probe' --release --engine native --show-output
```

It runs unmodified `scripts/proof/{init,card}.js` (2 isolated node VMs, 16 Elements) inside a headless `1280×800` `ui.Scene` with `ui.Window.headless(.Dark)` and prints `PERF_PROBE` (`1`–`2,001` dense 64-pt strokes), `LOD_SWEEP` (`zoom = 1.0`, `0.5`, `0.2` against the intrinsic scale-octave pyramid), and `TILED_4X4` (`2,001` strokes across 16 `1024×1024` world-unit cells on the scale-octave pyramid). `host_us` measures host logic plus `sync_caches()`, while `ui_us` measures `pkg/ui`'s CPU retained-tree and `fb.strokes` projection pass (excluding GPU rasterization and compositor latency).

### Scroll-wheel zoom-sweep circle ink test (opt-in)

`src/ink_zoom_sweep_tests.blood` includes an opt-in circle roundness and performance test (`ink zoom-sweep circle roundness and performance`) that returns immediately during default `blood test` runs unless `HIPPOCOMPASS_INK_CIRCLE_SWEEP` is set to a non-empty value other than `0`:

- `1` or `all`: runs all 7 scenarios in both `PenWidthMode.Screen` (`4.0 px`) and `PenWidthMode.World` (`2.0 wu`) on accumulated canvases across all 232 discrete `dy = ±24.0` wheel-click zoom levels (`1e-6..1e6`).
- `<scenario>`: runs one scenario (`concentric-out-in`, `concentric-in-out`, `tangent`, `moving-areas`, `mid-stroke-move`, `capture-variants`, or `reinspection`).

```bash
BLOOD_NO_VERDICT_CACHE=1 HIPPOCOMPASS_INK_CIRCLE_SWEEP=1 \
  blood test 'hippocompass.' -k 'ink zoom-sweep circle' --release --engine native --show-output --timeout 600
```

It prints `INK_CIRCLE_SWEEP` rows plus per-scenario and global `INK_CIRCLE_SUMMARY` lines covering `f64` centerline and GPU `fb.strokes` roundness, tangent contact error, tile counts, and `p50/p95/max` microsecond timings (`draw_us`, `commit_us`, `ui_us` CPU projection excluding GPU rasterization, and `wheel_us`).

### Full GUI stress test (`HIPPOCOMPASS_SEED_STROKES`)

`HIPPOCOMPASS_SEED_STROKES` seeds deterministic 64-pt freehand strokes at startup (off by default so the empty workspace invariant is preserved; session-only in memory, never persisted, capped at `10,000`). When active, startup overrides the camera to `(0, 0) @ 1.0` without reading or modifying `state/workspace-view.json` or `state/workspace.json`:

- unset, empty, `0`, or invalid: disabled;
- `<N>` or `<N>:dense`: `N` strokes packed inside the initial `1280×800` viewport;
- `<N>:tiled`: `N` strokes spread across a `4×4` grid of `1024×1024` world tiles centered around the origin.

```bash
HIPPOCOMPASS_SEED_STROKES=2000 HIPPOCOMPASS_DRAW_LOG=stderr \
  blood run --release -- --tool scripts/proof

HIPPOCOMPASS_SEED_STROKES=2000:tiled HIPPOCOMPASS_DRAW_LOG=stderr \
  blood run --release -- --tool scripts/proof

HIPPOCOMPASS_SEED_STROKES=2000 \
  blood run --release -- --tool scripts/proof --headless-render /tmp/gui-2000.png --frames 10
```
