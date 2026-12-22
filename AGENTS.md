# Hippocompass agent guide

## What this repo is

Hippocompass Milestone 1 is a thin, generic native **Rune host** for a 2D world-space workspace, with one default invisible **workspace-controller PsychoScript VM** plus one explicitly mounted **PsychoScript content unit**. It is an experiment on `exp/thin-host`: the host owns the shell, camera, input dispatch, grid/background, config store, narrow capabilities, and VM runtimes; scripts own app behavior and content. `scripts/workspace/init.js` is the generic default wheel-policy controller (disk-loaded, hot-reloaded, invisible); `scripts/proof/init.js` is proof content, not built-in/default content.

## Repository map

- `crates/host/src/lib.rs`: `State` (owns shared runtime `Viewport`, `CameraHandle`, `World`, and the default invisible `WorkspaceController`), `AppSpec` wiring, mount/unmount helpers, `State::poll`, `run()`.
- `crates/host/src/paths.rs`: repo-root defaults, env overrides (`HIPPOCOMPASS_CONFIG`, `HIPPOCOMPASS_STATE`, `HIPPOCOMPASS_TOOL`, `HIPPOCOMPASS_WORKSPACE`), `--tool`/`--workspace` parsing (CLI wins over env).
- `crates/host/src/viewport.rs`: `Viewport` shared runtime surface geometry, canonical `ViewTransform` with exact world<->viewport inverse, `LayerTransform`, `Rect`.
- `crates/host/src/camera.rs`: low-level `Camera` pose (center + zoom only), `CameraHandle` service/controller (editor policy commands, shared viewport view transform, persistence/drag state, continuous-input deferral scope), `ViewState`/`ViewStore`; `input.rs`: wheel/magnify zoom-factor math (wheel factor used only by the native fallback) and drag facades.
- `crates/host/src/grid.rs`: adaptive world-aligned grid geometry derived from `ViewTransform` and screen-space drawing.
- `crates/host/src/world.rs`: `World`, `WorldId`, `EditorScene`, `WorldSpace` convention.
- `crates/host/src/view.rs`: native Rune view, runtime viewport sizing, layer placement, drag/magnify handlers, and wheel input dispatch to the workspace controller with a minimal native fallback.
- `crates/host/src/config.rs`: generic JSON config snapshot and tolerant live file scan.
- `crates/host/src/capabilities.rs`: `@app/camera` and `@app/config` host modules/signals for content, plus controller-only `@app/input`.
- `crates/host/src/workspace.rs`: default invisible workspace-controller VM (disk-loaded source from `paths.workspace`, source polling/live reload swapping VM/listener, no render/lifecycle/hot-state exports/error card, raw input dispatch to `@app/input`, startup/directory/reload error logging).
- `crates/host/src/content.rs`: mounted `ContentUnit`, source polling/hot reload, error cards, M1 lifecycle subset.
- `crates/host/tests/`: in-process camera, workspace/layer, workspace-controller/input/fallback, and content/hot-reload/config tests.
- `scripts/proof/init.js`: mounted proof content.
- `scripts/workspace/init.js`: default workspace-controller policy script, loaded from disk by default from `scripts/workspace` (override `HIPPOCOMPASS_WORKSPACE` or `--workspace DIR`) and source-polled/hot-reloaded live (plain vertical wheel zooms at cursor with a symmetric exponential factor so equal opposite deltas cancel, trackpad/touch/Shift/Alt/horizontal scroll pans).
- `scripts/dev/fast-content-check.py`: stdlib Python 3 isolated headless content and workspace-controller checks against a prebuilt host binary (temp proof copy, workspace-controller copy, config, and state; never invokes Cargo or build tooling). Covers baseline, press, config-reload, source-reload, controller-wheel-zoom, controller-wheel-cancel, and controller-reload; controller scenarios use the temp controller copy via env and edit it live without rebuilding.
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

Headless verification uses Rune's tooling flags. `--tool DIR` / `--tool=DIR` and `--workspace DIR` / `--workspace=DIR` are host extra args (unrecognized Rune args become `rune::extra_args()`), so they can be combined with `--tree`, `--snap`, and `--script`; explicit CLI `--tool`/`--workspace` win over `HIPPOCOMPASS_TOOL`/`HIPPOCOMPASS_WORKSPACE`:

```bash
cargo run -p hippocompass-host -- --tool scripts/proof --tree /tmp/hippocompass-tree.json
cargo run -p hippocompass-host -- --tool scripts/proof --snap /tmp/hippocompass.png
cargo run -p hippocompass-host -- --tool scripts/proof --script /tmp/events.json
cargo run -p hippocompass-host -- --tree /tmp/empty-tree.json   # verifies empty 3-layer workspace
cargo run -p hippocompass-host -- --workspace scripts/workspace --tree /tmp/controller-tree.json
```

Run from the repo root so relative `scripts/proof`/`scripts/workspace` resolve; default config/state/workspace-controller paths resolve from the repository root through `Paths`. Environment overrides: `HIPPOCOMPASS_CONFIG`, `HIPPOCOMPASS_STATE`, `HIPPOCOMPASS_TOOL`, `HIPPOCOMPASS_WORKSPACE` (non-empty values only); `--workspace DIR` also selects the controller source directory. The default workspace controller source is `scripts/workspace` (`scripts/workspace/init.js`), loaded from disk at startup and source-polled/hot-reloaded live (no rebuild; explicit CLI wins over env). A successful reload swaps the VM/top-level listener live while preserving camera pose/persisted state/view; a compile/swap failure logs `workspace controller reload failed for <dir>: ...` and keeps the last-good VM live without retrying the bad snapshot until a distinct edit; an unreadable directory logs once and keeps the old VM; an initial missing/unreadable/compile failure logs the directory error if applicable plus `workspace controller failed to start: ...`, leaves the controller not live, and the minimal native wheel fallback works while a later valid source can recover live. `--help` lists Rune flags.

After building the host once, run fast isolated headless content and workspace-controller checks with `python3 scripts/dev/fast-content-check.py` (pass scenario names to filter; `--list` needs no binary). It never invokes Cargo and resolves the prebuilt binary via `HIPPOCOMPASS_HOST_BIN` (relative to invocation cwd), else `$CARGO_TARGET_DIR/debug/hippocompass-host` (relative `CARGO_TARGET_DIR` resolves from the repo root), else `target/debug/hippocompass-host`; custom target triples need `HIPPOCOMPASS_HOST_BIN`. Scenarios cover baseline, press, config-reload, source-reload, controller-wheel-zoom, controller-wheel-cancel, and controller-reload in fresh temp tool/controller/config/state paths: the host loads the controller from a temp copy via `HIPPOCOMPASS_WORKSPACE`, and controller scenarios verify empty-tree/persisted-state behavior and edit the temp controller source to prove live reload without a rebuild.

## Hard boundaries

- **Thin generic host:** keep app-specific behavior/content in scripts. Do not add proof-specific concepts to the Rust host. The default workspace controller is generic infrastructure (wheel policy lives in `scripts/workspace/init.js`); the host keeps only the minimal native fallback and raw input admissibility.
- **Viewport/camera boundary:** the viewport owns runtime surface geometry, the view/`World` own layers and content, and the camera service contributes only the canonical `ViewTransform` and editor commands. Do not put viewport size, content, or layers on `Camera`, and do not duplicate world<->viewport arithmetic outside `ViewTransform` (use `layer_transform`, `visible_world_rect`, and `viewport_delta_to_world_delta`).
- **No old app stack:** do not reintroduce old `hc-server`, `hc-protocol`, or client code, or their server/restaurant architecture docs.
- **No default UI furniture:** no default panels, toolbars, HUD, overlays, presets, or content placeholders. Preserve the empty-workspace invariant: with no tool mounted, `World` is empty and no content VM exists; one default invisible workspace-controller VM exists separately (never in `World`, never renders a layer/element), and the view emits only `editor.viewport` containing `editor.background` and `editor.grid` (no text/labels/focusable controls). The controller source is loaded from disk and hot-reloaded live: a successful reload swaps the VM/listener without changing camera pose/persisted state/view; a failed reload logs `workspace controller reload failed for <dir>: ...` and keeps the last-good VM/listener/policy live (bad snapshot not retried until a distinct edit); an unreadable controller directory logs once and keeps the old VM; an initial missing/unreadable/compile failure logs the directory error if applicable plus `workspace controller failed to start: ...`, leaves the controller not live, and the minimal native wheel fallback keeps input usable with the view still three native layers (no controller error card). A later readable/distinct valid source can recover live. If a listener throws, log the error; the fallback runs only when dispatch failed and the camera pose is still unchanged (no double application after a listener mutates the camera before throwing).
- **Scripts own content and controller behavior:** mounted content renders world-space UI through `@rune/ui` with only `@app/camera` and `@app/config`; the default workspace controller additionally gets controller-only `@app/input` for raw viewport input. Content must never receive `@app/input`. The host does not interpret config keys; wheel policy lives in the controller (plus the minimal fallback).
- **Default live tier and promotion:** PsychoScript is the default live implementation tier for script-owned behavior, content, and policy; promote a script-owned mechanism to native Rust only deliberately and evidence-driven per [docs/promotion.md](docs/promotion.md), keeping one active implementation at a time and archiving retired scripts instead of leaving duplicate fallbacks. This model is not yet applied: the workspace wheel policy still has the disk-loaded, hot-reloaded controller script plus the minimal native fallback.
- **Plain local files for durable state:** `config.json` and `state/workspace-view.json` (defaults under repo root; env overrides above). No database/server state. Hot state is in-memory reload state only. Keep live config outside the script source directory.
- **Documented lifecycle subset only:** content units use construct/top-level, optional `saveHotState`/`loadHotState`, optional host-invoked `enter`/`ready` via `Script::query`, per-frame `Script::poll`, and `exit` on unmount/shutdown. The workspace controller is disk-loaded and source-polled/hot-reloaded live (a successful reload swaps the VM/top-level listener with no lifecycle/hot-state calls and preserves camera pose/state/view; failed reload keeps the last-good VM live), has no render/lifecycle/hot-state exports or error card, and only polls due controller tasks plus receives raw input/config signals. Pause/fixed-step, children, parent readiness, and `Script::watch` watchers are deferred. Do not claim or wire features that are not implemented.
- **Host crate safety:** `crates/host` has `#![forbid(unsafe_code)]`.
- **Workflow:** follow the active global OpenCode agent workflow for roles, worktrees, review, integration, and build/test execution, together with the project-specific rules and contracts in this guide and docs.

## Docs

- [README](README.md): quick start and commands.
- [docs/index.md](docs/index.md): documentation map.
- [docs/architecture.md](docs/architecture.md): host/view/world/camera/grid architecture, disk-loaded/hot-reloaded default workspace controller, wheel routing/fallback.
- [docs/scripting.md](docs/scripting.md): host/script boundary, disk-loaded/hot-reloaded workspace controller policy, proof contract, lifecycle, config/camera/input APIs.
- [docs/roadmap.md](docs/roadmap.md): M1 status and deferred ideas.
- [docs/promotion.md](docs/promotion.md): implementation tier and promotion model (PsychoScript as the default live tier, deliberate native Rust promotion, retire/archive discipline; design model not yet applied).
