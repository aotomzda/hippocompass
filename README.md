# Hippocompass

On the `blood` branch, Hippocompass is a **thin, generic native Blood host** (`package.blood`, `workspace.blood`, `src/*.blood`) for a 2D world-space workspace built on Blood's `pkg/ui` and `pkg/ui/app`, embedding pure-Blood PsychoScript (`vendor/psychoscript/`, MIT, `caps: []`, zero FFI) as the default live tier for script-owned content and optional direct input hooks. The host owns `Viewport`/`CameraController`/`ViewTransform`, the always-present `RootScene` with default native `Camera`, `Background`, and `Grid` nodes (plus generic `Element` nodes and `Background`/`Grid` controller commands), the adaptive grid (`GridCache`/`GridPrimCache`), the session-only freehand `DrawingDocument` with incremental `ActiveStrokeFilter`, `InkWorldCache`, and revision-keyed world-space `InkPrimCache` (transformed in O(1) across pan/zoom/resize via `Style.scale` + `View.begin_memo`), opt-in `HIPPOCOMPASS_DRAW_LOG` draw diagnostics (`src/draw_diag.blood`), `RenderPlanCache`, bounds-based click selection, the native default wheel policy, the host `ToolLayer`/hold-left menu, tolerant `config.json` + reserved `input.bindings`, atomic `state/workspace-view.json` persistence, reload generation transactions, host-managed per-scripted-Element node VMs, `@app/*` capabilities, and opt-in wheel hooks. See [Blood host rewrite](.agents/notes/implemented/architecture/2026-12-25-blood-host-rewrite.md), [pure-Blood PsychoScript embedding](.agents/notes/implemented/architecture/2026-12-25-blood-psychoscript-embedding.md), [Blood host performance](.agents/notes/implemented/architecture/2026-12-25-blood-host-performance.md), and [world-space ink and draw diagnostics](.agents/notes/implemented/architecture/2026-12-25-blood-world-ink-and-draw-diag.md).

## Requirements

- [Blood](https://github.com/anomalyco/blood) (`v0.0.23+`) and Clang 16+.
- Dependency pin & upgrade workflow: [docs/upstream-updates.md](docs/upstream-updates.md).

### Linux GUI setup

Headless tests (`blood test 'hippocompass.' --engine native`) run without GUI libraries. Opening a native window requires Clang 19+, a Vulkan driver, `wgpu-native` v29, and the Linux `-dev` packages probed by `pkg/ui`; without them, builds succeed with stubs and `ui.run` exits with code `2`.

1. Install `wgpu-native` v29 directly into `/usr/local` (do **not** use `$HOME/.local/wgpu-native` + `BLOOD_CC`, which Blood's external `.Blood` package sandbox rejects; see [`anomalyco/blood#5959`](https://github.com/anomalyco/blood/issues/5959)):
   - Headers: `/usr/local/include/webgpu/webgpu.h` and `/usr/local/include/webgpu/wgpu.h`
   - Library: `/usr/local/lib/libwgpu_native.so`
   - Run `sudo ldconfig`
2. Install the Linux `-dev` headers probed by `pkg/ui`: `libwayland-dev`, `libxcb1-dev`, `libxcb-randr0-dev`, `libxkbcommon-dev`, `libfontconfig-dev`, `libfreetype-dev`, and `libharfbuzz-dev`.
3. Rebuild without `BLOOD_CC` (clearing cached `ui` C objects if an earlier headerless build cached them): `blood run --release`.

Note: on `pkg/ui` `v0.0.23`, the Linux X11/Wayland shells currently drop right/middle mouse buttons and horizontal scroll, so primary-drag ink, click selection, hold-menu, and vertical wheel zoom work while middle-drag pan is a `pkg/ui` Linux limitation.

## Quick start

### Empty workspace

```bash
blood run
# or optimized:
blood run --release
```

The default `RootScene` exists with its native `Camera`, `Background`, and `Grid` nodes. No tool or hooks root is configured by default (`Paths.tool == None`, `Paths.hooks == None`), so no script VM exists and no hook directory is scanned. Native wheel zooms/pans through the native default policy (`src/input.blood`), mouse middle-button hold-drag pans natively, and primary drag draws session-only freehand ink. See [Architecture: Empty workspace invariant](docs/architecture.md#empty-workspace-invariant).

### Mount the proof content unit

```bash
blood run -- --tool scripts/proof
# or
HIPPOCOMPASS_TOOL=scripts/proof blood run
```

`--tool DIR` and `--tool=DIR` are accepted; explicit CLI wins over `HIPPOCOMPASS_TOOL`, and empty env values are ignored. The proof mounts `scripts/proof/init.js` and `scripts/proof/card.js` as a `Content` node with two scripted card root Elements and 14 plain children (16 Elements total, 2 isolated node VMs) featuring **Press proof**, spinning accent tiles, configured labels, 100 ms **stopwatches** (frozen under `full` pause), **Background logic** toggles (`full`/`render`), and cross-card **Sync**/**Stop** signals via `@app/signals`.

A stationary primary-mouse hold (350 ms, at most 6 pt movement) anywhere in the workspace opens the host-owned placeholder menu (`editor.menu`); releasing keeps it open and suppresses held presses. Item clicks log `tool:menu:item1`/`tool:menu:item2` and close the menu; an outside primary press closes it passively.

### Hot reload & live config

- **Content (`scripts/proof`):** editing `init.js` or `card.js` is picked up on the 200 ms watch cadence (`WATCH_INTERVAL_MS` in `src/host.blood`). Reload generation transactions commit new generations cleanly or roll back failures keeping the last-good live state and node VMs intact.
- **Config (`config.json`):** scanned on the same 200 ms watch cadence (override with `HIPPOCOMPASS_CONFIG`). Valid changes re-parse `input.bindings` and fire `config.changed` into content, awake node VMs, and hooks (`ConfigStore.encoded` cached). Proof-specific keys (`proof.label`, `proof.accent`, `proof.spinSeconds`) are interpreted only by script content.
- **Native wheel default:** implemented in `src/input.blood` (`apply_wheel_default`, `wheel_zoom_factor`). The retired workspace controller remains archived non-live at [`scripts/archive/workspace-controller/`](scripts/archive/workspace-controller/README.md).
- **Optional direct input hooks (`--hooks` / `HIPPOCOMPASS_HOOKS`):** each immediate subdirectory carries `hook.json` (`schema_version: 1`, `id`, `priority`, `points: ["wheel"]`) and script sources exporting `handleInput(event)`. See [Scripting: Direct input hooks](docs/scripting.md#direct-input-hooks).

### Persisted workspace view state

Default: `state/workspace-view.json` (gitignored), schema version `1` with only `center` and `zoom`; viewport size is runtime-only and never persisted. Override with `HIPPOCOMPASS_STATE`. Writes use atomic replacement. Drawing strokes and derived ink caches are session-only in memory and never persisted.

### Drawing performance diagnostics (opt-in)

`HIPPOCOMPASS_DRAW_LOG` enables the host-only observational drawing monitor (`src/draw_diag.blood`); it is off by default with zero clock reads, allocations, or I/O:

- unset, empty, or `0`: disabled;
- `1` or `stderr`: emit bounded `hippocompass-host: draw-monitor: ...` lines to stderr;
- any other non-empty value: append to that file path (creating it if absent; parent directories are never created). Open/write failures emit one bounded warning to stderr and disable monitoring.

```bash
HIPPOCOMPASS_DRAW_LOG=stderr blood run
HIPPOCOMPASS_DRAW_LOG=/tmp/hippocompass-draw.log blood run -- --tool scripts/proof
```

Lines include per-stroke `commit`/`cancel` summaries (id, outcome, duration, pointer events, accepted/ignored, raw/filtered/segments, rate, build timings) and ~1 s `rolling` summaries (build cadence, stage/view averages and maxima, peak/total counts, redraw-cause counts, and ink-cache hit/miss counts). Never writes to `HostState.logs` or `state/`.

## Build, check, lint, and test

```bash
blood check .
blood lint .
blood test 'hippocompass.' --engine native
blood build --dev
blood build --release
```

`blood lint .` reports 0 warnings and 0 advice in `src/*.blood` (only 4 known upstream `advice` items inside vendored `vendor/psychoscript/`; see [docs/upstream-updates.md](docs/upstream-updates.md#upstream-lint-baseline)).

Legacy Rust/Rune host scripts, desktop launcher, and headless `--tree`/`--snap`/`--script` CLI tooling live on the `exp/thin-host` branch and in [History](docs/history.md).

## Documentation

- [Documentation map](docs/index.md)
- [Architecture](docs/architecture.md)
- [Scripting boundary, capabilities, hooks, tools, and reload](docs/scripting.md)
- [Roadmap, deferred items, and open rationale questions](docs/roadmap.md)
- [Open problems](docs/problems.md)
- [Promotion process and current status](docs/promotion.md)
- [Upstream updates (Blood & PsychoScript)](docs/upstream-updates.md)
- [History (completed Milestones 1–2)](docs/history.md)
- [Changelog](docs/changelog.md)
- [Wheel zoom fix audit (historical report)](docs/reports/wheel-zoom-fix-audit.html)
- [Archived workspace controller (non-live)](scripts/archive/workspace-controller/README.md)
- [Agent guide](AGENTS.md)
- [Docs editing rules](docs/AGENTS.md)
- Decision notes: `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md` (no global index; frontmatter `scope` is the index).

## Credits

### Dependencies and tools

- [Blood](https://github.com/anomalyco/blood) (`v0.0.23`): native host language, compiler, `pkg/ui`, `pkg/ui/app`, `ui.tokens`, and `regex` packages.
- [PsychoScript](https://github.com/anomalyco/psychoscript): pure-Blood ECMAScript bytecode VM, GC, and compiler vendored from `blood/psychoscript` (`a3de80e8f9aaf2bb175ae9dda288ba17108228ab`, MIT, `caps: []`, zero FFI).
- Clang 16+: native backend compiler toolchain used by Blood.

### References

Design and agent-workflow references; none are runtime dependencies.

- [Godot Engine documentation](https://github.com/godotengine/godot-docs): node/scene-tree, instancing, tag-style groups, and subtree pause semantics behind the Element scene model.
- [Excalidraw](https://github.com/excalidraw/excalidraw): freehand stroke data model (raw samples, pressures, style, atomic stroke commit).
- [Hex](https://github.com/anomalyco/hex): screen annotation and freehand drawing smoothing reference.
- [Code Mode](https://anoma.ly/notes/codemode): agent tool-execution reference.

## License

Hippocompass is licensed under the MIT License. See [LICENSE](LICENSE).
