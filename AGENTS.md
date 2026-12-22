# Hippocompass agent guide

## What this repo is

Hippocompass Milestone 1 is a thin, generic native **Rune host** for a 2D world-space workspace, plus one explicitly mounted **PsychoScript content unit**. It is an experiment on `exp/thin-host`: the host owns the shell, camera, input, grid/background, config store, narrow capabilities, and content runtime; scripts own app behavior and content. `scripts/proof/init.js` is proof content, not built-in/default content.

## Repository map

- `crates/host/src/lib.rs`: `State` (owns shared runtime `Viewport`, `CameraHandle`, and `World`), `AppSpec` wiring, mount/unmount helpers, `State::poll`, `run()`.
- `crates/host/src/paths.rs`: repo-root defaults, env overrides, `--tool` parsing.
- `crates/host/src/viewport.rs`: `Viewport` shared runtime surface geometry, canonical `ViewTransform` with exact world<->viewport inverse, `LayerTransform`, `Rect`.
- `crates/host/src/camera.rs`: low-level `Camera` pose (center + zoom only), `CameraHandle` service/controller (editor policy commands, shared viewport view transform, persistence/drag state), `ViewState`/`ViewStore`; `input.rs`: pure wheel/magnify classification/factor math and drag facades.
- `crates/host/src/grid.rs`: adaptive world-aligned grid geometry derived from `ViewTransform` and screen-space drawing.
- `crates/host/src/world.rs`: `World`, `WorldId`, `EditorScene`, `WorldSpace` convention.
- `crates/host/src/view.rs`: native Rune view, runtime viewport sizing, and layer/input wiring using the canonical transform/layer placement.
- `crates/host/src/config.rs`: generic JSON config snapshot and tolerant live file scan.
- `crates/host/src/capabilities.rs`: `@app/camera` and `@app/config` host modules/signals.
- `crates/host/src/content.rs`: mounted `ContentUnit`, source polling/hot reload, error cards, M1 lifecycle subset.
- `crates/host/tests/`: in-process camera, workspace/layer, and content/hot-reload/config tests.
- `scripts/proof/init.js`: mounted proof content.
- `packaging/`: dev desktop entry template, launcher wrapper, per-user installer (`install-dev-desktop.sh`), and icon.
- `config.json`: default generic host config (currently holds proof settings). `state/` is generated runtime state and gitignored.
- `docs/`: architecture, scripting boundary, roadmap, index.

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

Run from the repo root so relative `scripts/proof` resolves; default config/state paths resolve from the repository root through `Paths`. Environment overrides: `HIPPOCOMPASS_CONFIG`, `HIPPOCOMPASS_STATE`, `HIPPOCOMPASS_TOOL` (non-empty values only). `--help` lists Rune flags.

## Hard boundaries

- **Thin generic host:** keep app-specific behavior/content in scripts. Do not add proof-specific concepts to the Rust host.
- **Viewport/camera boundary:** the viewport owns runtime surface geometry, the view/`World` own layers and content, and the camera service contributes only the canonical `ViewTransform` and editor commands. Do not put viewport size, content, or layers on `Camera`, and do not duplicate world<->viewport arithmetic outside `ViewTransform` (use `layer_transform`, `visible_world_rect`, and `viewport_delta_to_world_delta`).
- **No old app stack:** do not reintroduce old `hc-server`, `hc-protocol`, or client code, or their server/restaurant architecture docs.
- **No default UI furniture:** no default panels, toolbars, HUD, overlays, presets, or content placeholders. Preserve the empty-workspace invariant: with no tool mounted, `World` is empty, no script VM exists, and the view emits only `editor.viewport` containing `editor.background` and `editor.grid` (no text/labels/focusable controls).
- **Scripts own content:** mounted content renders world-space UI through `@rune/ui`; host capabilities are deliberately narrow (currently `@app/camera` and `@app/config`). The host does not interpret config keys.
- **Plain local files for durable state:** `config.json` and `state/workspace-view.json` (defaults under repo root; env overrides above). No database/server state. Hot state is in-memory reload state only. Keep live config outside the script source directory.
- **Documented lifecycle subset only:** construct/top-level, optional `saveHotState`/`loadHotState`, optional host-invoked `enter`/`ready` via `Script::query`, per-frame `Script::poll`, and `exit` on unmount/shutdown. Pause/fixed-step, children, parent readiness, and `Script::watch` watchers are deferred. Do not claim or wire features that are not implemented.
- **Host crate safety:** `crates/host` has `#![forbid(unsafe_code)]`.
- **Workflow:** follow the global agent workflow expectations: work only in your assigned worktree, make scoped commits, and do not amend, rebase, reset, or rewrite history. Independent review and rebase-only integration are handled outside this worktree.

## Docs

- [README](README.md): quick start and commands.
- [docs/index.md](docs/index.md): documentation map.
- [docs/architecture.md](docs/architecture.md): host/view/world/camera/grid architecture.
- [docs/scripting.md](docs/scripting.md): host/script boundary, proof contract, lifecycle, config/camera APIs.
- [docs/roadmap.md](docs/roadmap.md): M1 status and deferred ideas.
