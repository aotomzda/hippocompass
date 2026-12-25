---
status: implemented
category: architecture
topic: rewrite Hippocompass host core and workspace in Blood
scope:
  - "package.blood"
  - "src/**"
  - "Cargo.toml"
  - "Cargo.lock"
  - ".cargo/**"
  - "crates/host/**"
  - "AGENTS.md"
  - "README.md"
  - "docs/architecture.md"
  - "docs/roadmap.md"
  - "docs/changelog.md"
  - "docs/index.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Rewrite Hippocompass host core and workspace in Blood

## Problem

On the `blood` branch (branched from `7cdae96` in an isolated worktree at `/content/hippocompass-blood`, leaving `exp/thin-host` untouched), the user requested rewriting the Hippocompass host into the [Blood](https://github.com/anomalyco/blood) language using Blood's native `pkg/ui` + `pkg/ui/app` toolkit.

The prior host (`crates/host`) was written in Rust against Rune and `rune-psychoscript`. Blood has no Rune UI or `rune-psychoscript` VM, and instead provides `std` (`std.json`, `std.sys.Fs`/`Env`/`Clock`, `std.math`, `std.sys.MemFs`) plus `pkg/ui` and `pkg/ui/app` (retained UI tree, `ui.canvas.Ctx` line/quadratic Bézier primitives, `View.on_input`, `Cmds.after`, and `ui.Scene`/`ui.FakeShell`/`ui.OutlineText` headless testing).

## Decision

The `blood` branch replaces the Rust `crates/host` workspace with a pure Blood package at the repository root (`package.blood`, `src/*.blood`) implementing the core 2D world-space workspace host on `pkg/ui` + `pkg/ui/app` without an embedded scripting VM (scripting in Blood is deferred to a separate follow-up decision).

### Package and dependencies

- Root `package.blood` (`name: "hippocompass"`, `entry: "hippocompass.main"`, `caps: [.Env, .Fs, .Stdio, .Clock]`, `test_caps: [.Env, .Fs, .Stdio, .Clock]`) depends on `ui` (`allow_ffi: true`, `allow_callbacks: ["blood_ui_live_relayout_cb"]`), `ui.app` (`allow_ffi: true`), and `ui.tokens`.
- Rust workspace files (`Cargo.toml`, `Cargo.lock`, `.cargo/**`, `crates/host/**`) are removed on the `blood` branch. Historical artifacts (`docs/reports/**`, `scripts/archive/workspace-controller/**`) remain byte-identical.

### Implemented modules (`src/`)

- `src/world.blood`: `Vec2`, finite/clamp math helpers, `WorldSpace` constants, id-only `World` / `WorldId`.
- `src/paths.blood`: `Paths` resolving `config.json` and `state/workspace-view.json` with `HIPPOCOMPASS_CONFIG` / `HIPPOCOMPASS_STATE` env overrides.
- `src/viewport.blood`: `Rect`, runtime-only `Viewport`, `LayerTransform`, and canonical `ViewTransform` (`world_to_viewport`, exact inverse `viewport_to_world`, `viewport_delta_to_world_delta`, `visible_world_rect`, `layer_transform`).
- `src/camera.blood`: low-level `Camera` pose (`0.1..=8.0` zoom clamp), `ViewState` JSON v1 codec, atomic `ViewStore` persistence (`std.sys.Fs.write_atomic`), and `CameraController` policy commands + incremental middle-button drag pan.
- `src/input.blood`: authoritative native default wheel policy (`wheel_zoom_factor = exp(dy / 200).clamp(0.05, 20)`, pan on precise/touch/Shift/Alt/horizontal-dominant, zoom-at-cursor otherwise) and magnify zoom-factor math.
- `src/config.blood` & `src/bindings.blood`: tolerant generic JSON `ConfigStore` (`{}` fallback, live scan, bounded diagnostics) and reserved `input.bindings` (`primary`/`secondary`/`middle`, `click: select|none`, `drag: draw|none`, built-in defaults primary select + primary draw, wholesale replacement when present, fail-closed invalid sections).
- `src/scene.blood` & `src/selection.blood`: always-present `RootScene` with default `Camera`, `Background`, `Grid`, generic pure-data `Element` nodes, validated `Background`/`Grid` `Controller` commands, host-driven tree ops, Godot-style lifecycle, pre-order render plan, and bounds-based `selection` hit-testing/outline eligibility.
- `src/grid.blood`: adaptive world-aligned grid geometry (`BASE_WORLD_STEP = 16.0`, screen spacing `[24.0, 96.0]`, `MAJOR_LINE_EVERY = 4`, `LINE_WIDTH = 1.0`, `MAX_LINES_PER_AXIS = 512`) and single-entry `GridCache`.
- `src/drawing.blood`: session-only `DrawingDocument`, two-stage constant-width ink smoother (`filter_centerline` alpha `0.45` + width-relative micro-move drop + `smoothed_centerline` midpoint quadratic Béziers), and lazy per-stroke padded-bounds culling `InkWorldCache`.
- `src/tools.blood`: host `ToolLayer` above the scene (`navigation`, `middle-pan`, `hold-menu`), `EditorSession`, and world-anchored `190x84` pt `MenuState`/`menu_world_rect`/`MenuScreenLayout`.
- `src/host.blood`, `src/view.blood`, `src/main.blood`: unified `HostState`, input precedence, `pkg/ui` tree-order view builder with multi-canvas `<= 256`-stroke chunking (`ui.canvas.CTX_STROKES`), non-interactive ink/selection overlays, topmost hold-left menu, `ui.app.run` entry point, and headless `ui.Scene`/`ui.FakeShell` integration test.

### Explicitly deferred

- Embedded scripting VM (`rune-psychoscript`, `pkg/lua`, content reload generation transactions, scripted `Element` node VMs, `@app/signals`, direct input hooks, `scripts/proof/**` execution).
- Optional drawing performance monitor (`HIPPOCOMPASS_DRAW_LOG`) and Rune-specific Python fast harness (`scripts/dev/fast-content-check.py`).
- Linux desktop GPU/windowing dev headers (`wgpu-native` v29, Wayland/XCB/HarfBuzz/Fontconfig) beyond `pkg/ui`'s optional headless-safe link configuration.

## Alternatives considered

- **Replace PsychoScript immediately with `pkg/lua`:** rejected to isolate the language/UI/build-system rewrite from the scripting architecture decision.
- **Keep `crates/host` alongside the Blood package:** rejected because `blood` lives in a dedicated worktree separate from `exp/thin-host`, keeping the branch single-implementation.
- **Headless CLI/library only (deferring `pkg/ui`):** rejected because `pkg/ui` and `pkg/ui/app` compile and link cleanly on Linux in headless-safe mode while delivering native quadratic Bézier canvas drawing, `ui.FakeShell` tests, and desktop windowing in one stack.

## Consequences

- **Benefit:** native Blood host on the `blood` branch with zero unsafe code, compile-time ownership/effect verification, fast incremental checks/tests, native quadratic Bézier canvas strokes, and `exp/thin-host` preserved untouched in the main checkout.
- **Cost / trade-off:** scripting (`Content` VMs, scripted `Element`s, `@app/signals`, input hooks, `scripts/proof/**`) is absent until a follow-up scripting decision lands; `pkg/ui` desktop hosts currently forward `Left` on the host wire (`Right`/`Middle` depend on upstream host wire support); `ui.canvas.Ctx`'s 256-stroke cap requires multi-canvas chunking.
- **Verification performed:** `blood test` (17/17 passed including `std.sys.MemFs` persistence/config tests and `ui.Scene`/`ui.FakeShell` headless workspace integration test), `blood check` (`ok: check`), `blood lint` (`ok: 0 lint findings`), and `blood build --dev` (`ok: built hippocompass.main -> hippocompass`). Historical artifacts verified unchanged.
