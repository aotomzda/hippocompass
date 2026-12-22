# Hippocompass agent guide

## What this repo is

Hippocompass Milestone 1 is a thin, generic native **Rune host** for a 2D world-space workspace, with one default invisible **workspace-controller PsychoScript VM** plus one explicitly mounted **PsychoScript content unit**. It is an experiment on `exp/thin-host`: the host owns the shell, camera, input dispatch, grid/background, config store, narrow capabilities, and VM runtimes; scripts own app behavior and content. `scripts/workspace/init.js` is the generic default wheel-policy controller (embedded, invisible); `scripts/proof/init.js` is proof content, not built-in/default content.

## Repository map

- `crates/host/src/lib.rs`: `State` (owns shared runtime `Viewport`, `CameraHandle`, `World`, and the default invisible `WorkspaceController`), `AppSpec` wiring, mount/unmount helpers, `State::poll`, `run()`.
- `crates/host/src/paths.rs`: repo-root defaults, env overrides, `--tool` parsing.
- `crates/host/src/viewport.rs`: `Viewport` shared runtime surface geometry, canonical `ViewTransform` with exact world<->viewport inverse, `LayerTransform`, `Rect`.
- `crates/host/src/camera.rs`: low-level `Camera` pose (center + zoom only), `CameraHandle` service/controller (editor policy commands, shared viewport view transform, persistence/drag state, continuous-input deferral scope), `ViewState`/`ViewStore`; `input.rs`: wheel/magnify zoom-factor math (wheel factor used only by the native fallback) and drag facades.
- `crates/host/src/grid.rs`: adaptive world-aligned grid geometry derived from `ViewTransform` and screen-space drawing.
- `crates/host/src/world.rs`: `World`, `WorldId`, `EditorScene`, `WorldSpace` convention.
- `crates/host/src/view.rs`: native Rune view, runtime viewport sizing, layer placement, drag/magnify handlers, and wheel input dispatch to the workspace controller with a minimal native fallback.
- `crates/host/src/config.rs`: generic JSON config snapshot and tolerant live file scan.
- `crates/host/src/capabilities.rs`: `@app/camera` and `@app/config` host modules/signals for content, plus controller-only `@app/input`.
- `crates/host/src/workspace.rs`: default invisible workspace-controller VM (embedded source, no render/lifecycle/hot reload, raw input dispatch to `@app/input`, startup error logging).
- `crates/host/src/content.rs`: mounted `ContentUnit`, source polling/hot reload, error cards, M1 lifecycle subset.
- `crates/host/tests/`: in-process camera, workspace/layer, workspace-controller/input/fallback, and content/hot-reload/config tests.
- `scripts/proof/init.js`: mounted proof content.
- `scripts/workspace/init.js`: default workspace-controller policy script (embedded at build time; plain vertical wheel zooms at cursor with a symmetric exponential factor so equal opposite deltas cancel, trackpad/touch/Shift/Alt/horizontal scroll pans).
- `scripts/dev/fast-content-check.py`: stdlib Python 3 isolated headless content checks against a prebuilt host binary (temp proof copy, config, and state; never invokes Cargo or build tooling). Covers baseline, press, config-reload, and source-reload; controller-specific checks are deferred because the workspace controller is embedded at build time.
- `packaging/`: dev desktop entry template, launcher wrapper, per-user installer (`install-dev-desktop.sh`), and icon.
- `config.json`: default generic host config (currently holds proof settings). `state/` is generated runtime state and gitignored.
- `docs/`: architecture, scripting boundary, roadmap, promotion model, index.

## Rune pin

Workspace dependencies pin both `rune` and `rune-psychoscript` to the **same** revision:

`https://github.com/anomalyco/rune` rev `7ef18eff12cd8e255715015061509fa46f07d5f1`

Keep them on the same revision so Rune host/UI types and the PsychoScript VM API stay compatible and tested together; do not bump one independently.

## Build, run, test (from repo root)

```bash
cargo build -p hippocompass-host
cargo run -p hippocompass-host                              # empty native workspace
cargo run -p hippocompass-host -- --tool scripts/proof     # mount proof content
HIPPOCOMPASS_TOOL=scripts/proof cargo run -p hippocompass-host
cargo test -p hippocompass-host
```

Headless verification uses Rune's tooling flags. `--tool DIR` / `--tool=DIR` is a host extra arg (unrecognized Rune args become `rune::extra_args()`), so it can be combined with `--tree`, `--snap`, and `--script`; explicit CLI `--tool` wins over `HIPPOCOMPASS_TOOL`:

```bash
cargo run -p hippocompass-host -- --tool scripts/proof --tree /tmp/hippocompass-tree.json
cargo run -p hippocompass-host -- --tool scripts/proof --snap /tmp/hippocompass.png
cargo run -p hippocompass-host -- --tool scripts/proof --script /tmp/events.json
cargo run -p hippocompass-host -- --tree /tmp/empty-tree.json   # verifies empty 3-layer workspace
```

Run from the repo root so relative `scripts/proof` resolves; default config/state paths resolve from the repository root through `Paths`. Environment overrides: `HIPPOCOMPASS_CONFIG`, `HIPPOCOMPASS_STATE`, `HIPPOCOMPASS_TOOL` (non-empty values only). The default workspace controller is embedded from `scripts/workspace/init.js` at build time (no hot reload; rebuild to change it). `--help` lists Rune flags.

After building the host once, run fast isolated headless content checks with `python3 scripts/dev/fast-content-check.py` (pass scenario names to filter; `--list` needs no binary). It never invokes Cargo and resolves the prebuilt binary via `HIPPOCOMPASS_HOST_BIN` (relative to invocation cwd), else `$CARGO_TARGET_DIR/debug/hippocompass-host` (relative `CARGO_TARGET_DIR` resolves from the repo root), else `target/debug/hippocompass-host`; custom target triples need `HIPPOCOMPASS_HOST_BIN`. Scenarios cover baseline, press, config-reload, and source-reload in temp tool/config/state paths. Controller-specific fast checks are deferred until the embedded workspace controller can load from disk.

## Hard boundaries

- **Thin generic host:** keep app-specific behavior/content in scripts. Do not add proof-specific concepts to the Rust host. The default workspace controller is generic infrastructure (wheel policy lives in `scripts/workspace/init.js`); the host keeps only the minimal native fallback and raw input admissibility.
- **Viewport/camera boundary:** the viewport owns runtime surface geometry, the view/`World` own layers and content, and the camera service contributes only the canonical `ViewTransform` and editor commands. Do not put viewport size, content, or layers on `Camera`, and do not duplicate world<->viewport arithmetic outside `ViewTransform` (use `layer_transform`, `visible_world_rect`, and `viewport_delta_to_world_delta`).
- **No old app stack:** do not reintroduce old `hc-server`, `hc-protocol`, or client code, or their server/restaurant architecture docs.
- **No default UI furniture:** no default panels, toolbars, HUD, overlays, presets, or content placeholders. Preserve the empty-workspace invariant: with no tool mounted, `World` is empty and no content VM exists; one default invisible workspace-controller VM exists separately (never in `World`, never renders a layer/element), and the view emits only `editor.viewport` containing `editor.background` and `editor.grid` (no text/labels/focusable controls). If the controller fails to start or a listener throws, log the error and keep the workspace usable via the minimal native wheel fallback; the fallback runs only when dispatch failed and the camera pose is still unchanged (no double application after a listener mutates the camera then throws), and the view stays three native layers.
- **Scripts own content and controller behavior:** mounted content renders world-space UI through `@rune/ui` with only `@app/camera` and `@app/config`; the default workspace controller additionally gets controller-only `@app/input` for raw viewport input. Content must never receive `@app/input`. The host does not interpret config keys; wheel policy lives in the controller (plus the minimal fallback).
- **Default live tier and promotion:** PsychoScript is the default live implementation tier for script-owned behavior, content, and policy; promote a script-owned mechanism to native Rust only deliberately and evidence-driven per [docs/promotion.md](docs/promotion.md), keeping one active implementation at a time and archiving retired scripts instead of leaving duplicate fallbacks. This model is not yet applied: the workspace wheel policy still has the embedded controller script plus the minimal native fallback.
- **Plain local files for durable state:** `config.json` and `state/workspace-view.json` (defaults under repo root; env overrides above). No database/server state. Hot state is in-memory reload state only. Keep live config outside the script source directory.
- **Documented lifecycle subset only:** content units use construct/top-level, optional `saveHotState`/`loadHotState`, optional host-invoked `enter`/`ready` via `Script::query`, per-frame `Script::poll`, and `exit` on unmount/shutdown. The workspace controller is embedded (not hot-reloaded), has no render/lifecycle exports, and only polls due controller tasks plus fires raw input/config signals. Pause/fixed-step, children, parent readiness, and `Script::watch` watchers are deferred. Do not claim or wire features that are not implemented.
- **Host crate safety:** `crates/host` has `#![forbid(unsafe_code)]`.
- **Workflow:** follow the active global OpenCode agent workflow for roles, worktrees, review, integration, and build/test execution, together with the project-specific rules and contracts in this guide and docs.

## Docs

- [README](README.md): quick start and commands.
- [docs/index.md](docs/index.md): documentation map.
- [docs/architecture.md](docs/architecture.md): host/view/world/camera/grid architecture, default workspace controller, wheel routing/fallback.
- [docs/scripting.md](docs/scripting.md): host/script boundary, workspace controller policy, proof contract, lifecycle, config/camera/input APIs.
- [docs/roadmap.md](docs/roadmap.md): M1 status and deferred ideas.
- [docs/promotion.md](docs/promotion.md): implementation tier and promotion model (PsychoScript as the default live tier, deliberate native Rust promotion, retire/archive discipline; design model not yet applied).
