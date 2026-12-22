# Hippocompass agent guide

## What this repo is

Hippocompass is a thin, generic native **Rune host** for a 2D world-space workspace on `exp/thin-host`, with Milestones 1–2 implemented. The host owns the shell, camera/transform/persistence, config store, native default wheel policy, always-present `RootScene` node tree/lifecycle, host-owned input/tool layer + editor session + hold-left menu, narrow capabilities, VM runtimes, and content reload generation transactions. `World` is an id-only runtime record referenced by `RootScene`; `EditorScene` is removed. `scripts/proof/init.js` is proof content, not built-in/default content. The retired workspace-controller script is archived non-live at `scripts/archive/workspace-controller/` and is never loaded by the host or build.

The default `RootScene` exists with native `Camera`, `Background`, and `Grid` nodes, but by default there is **no script VM**: no `Content`/`Controller` node, no scripted tools, and (with `Paths.hooks == None`) no hook VM or hook directory scan. Script VMs are opt-in: one mounted content unit as a `Content` node under `RootScene` (`--tool`/`HIPPOCOMPASS_TOOL`) and optional direct input hook units from an explicit hooks root (`--hooks`/`HIPPOCOMPASS_HOOKS`).

## Repository map

- `crates/host/src/lib.rs`: `State` (owns `Paths`, `Viewport`, `CameraHandle`, id-only `World`, `SceneHandle` `root_scene`, `ToolLayer` `tools`, `InputPipeline` `input`, config/logs/waker/revisions/dirty flag), `AppSpec` wiring, mount/unmount helpers, `State::poll`, input/tool handlers, `run()`.
- `crates/host/src/scene.rs`: `RootScene`/`SceneHandle`, `NodeId`/`NodeKind`/`NodeSpec`/`NodeState`, snapshots/revision, host-driven tree ops, lifecycle/trace, controller commands/events, tree-order `RenderNode`s.
- `crates/host/src/world.rs`: id-only `World`/`WorldId` and `WorldSpace` convention; referenced by `RootScene`.
- `crates/host/src/tools.rs`: host-owned `ToolLayer` (not a node), built-in native tools (`navigation`, `middle-pan`, `hold-menu`), `EditorSession`/capture, scripted tool registration, hold-left menu state/geometry.
- `crates/host/src/editor_api.rs`: content-only `@app/nodes` and `@app/tools`, controller event draining, scripted tool event payloads/result interpretation.
- `crates/host/src/content_runtime.rs`: per-VM boot generation/candidate transactions, generation-filtered candidate reads, commit/rollback cleanup.
- `crates/host/src/content.rs`: `ContentUnit` VM, node-driven script lifecycle, source polling/hot reload, hot state, error cards, generation transactions.
- `crates/host/src/view.rs`: native Rune view, runtime viewport sizing, tree-order rendering, host menu overlay, input routing.
- `crates/host/src/camera.rs`: low-level `Camera`, `CameraHandle` policy commands/persistence, continuous-input and candidate scopes, `ViewState`/`ViewStore`.
- `crates/host/src/input.rs`: native default wheel policy (`apply_wheel_default`, `wheel_zoom_factor`), magnify math, pan drag facades.
- `crates/host/src/input_hooks.rs`: optional direct input hook pipeline (`hook.json` manifests, invisible VMs, priority/id dispatch, wheel envelope/result/error rules, live reload, hooks-only dispatch).
- `crates/host/src/viewport.rs`: `Viewport`, canonical `ViewTransform`/inverse, `LayerTransform`, `Rect`.
- `crates/host/src/grid.rs`: adaptive world-aligned grid geometry/screen-space drawing.
- `crates/host/src/config.rs`: generic JSON config snapshot/live scan.
- `crates/host/src/capabilities.rs`: `@app/camera`/`@app/config` for content and hooks; `@app/input` retired and never registered.
- `crates/host/src/paths.rs`: repo-root defaults, env/CLI overrides (`HIPPOCOMPASS_CONFIG`, `HIPPOCOMPASS_STATE`, `HIPPOCOMPASS_TOOL`, `HIPPOCOMPASS_HOOKS`, `--tool`, `--hooks`; CLI wins; empty ignored; no default tool/hooks root).
- `crates/host/tests/`: integration tests across `camera`, `content`, `extensions`, `extensions_tools`, `extensions_generation`, `input_default`, `input_gestures`, `input_hooks`, `nodes`, `tools`, and `workspace`; 113 in-process tests total including the camera unit test.
- `scripts/proof/init.js`: proof card/spinner/press/config/hot state/lifecycle; renders no `proof.surface`/`proof.menu` (host owns the hold-left menu and global input gestures).
- `scripts/dev/fast-content-check.py`: prebuilt-host isolated headless checks (temp workspaces/config/state/hooks; never Cargo), 15 scenarios: `baseline`, `press`, `config-reload`, `source-reload`, `native-wheel-zoom`, `native-wheel-cancel`, `native-middle-drag-pan`, `node-controller`, `scripted-tool`, `hold-left-menu`, `hook-pass-through`, `hook-handles`, `hook-stateful`, `hook-error-consumes`, `hook-reload`. See [README](README.md) for scenario details and binary resolution.
- `scripts/archive/workspace-controller/{init.js,README.md}`: retired controller snapshot/provenance; **ARCHIVED / NON-LIVE** reference only — never loaded, mounted, embedded, polled, watched, compiled into, or used as a fallback by the host, build scripts, tests, launchers, or any runtime path.
- `packaging/`: dev desktop entry/launcher/installer/icon. `config.json`: generic host config with proof settings; `state/` is generated/gitignored.
- `docs/`: implementation docs (architecture, scripting, roadmap, promotion, index) and `docs/design/` (implemented M2 subset vs remaining target/deferrals for RootScene/nodes and input/tools).

## Rune pin

Workspace dependencies pin both `rune` and `rune-psychoscript` to the **same** revision:

`https://github.com/anomalyco/rune` rev `7ef18eff12cd8e255715015061509fa46f07d5f1`

Keep them on the same revision so Rune host/UI types and the PsychoScript VM API stay compatible and tested together; do not bump one independently.

## Build, run, test (from repo root)

```bash
cargo build -p hippocompass-host
cargo run -p hippocompass-host                              # empty native workspace (default RootScene; no Content/Controller nodes/script VM)
cargo run -p hippocompass-host -- --tool scripts/proof     # mount proof content as a Content node
HIPPOCOMPASS_TOOL=scripts/proof cargo run -p hippocompass-host
cargo test -p hippocompass-host
```

Headless verification uses Rune's `--tree`, `--snap`, and `--script` flags, combinable with host `--tool DIR`/`--hooks DIR` (CLI wins over env; empty env ignored):

```bash
cargo run -p hippocompass-host -- --tool scripts/proof --tree /tmp/hippocompass-tree.json
cargo run -p hippocompass-host -- --tool scripts/proof --snap /tmp/hippocompass.png
cargo run -p hippocompass-host -- --tool scripts/proof --script /tmp/events.json
cargo run -p hippocompass-host -- --tree /tmp/empty-tree.json   # no tool/hooks: view emits viewport/background/grid; default RootScene has native nodes; no script VM
```

Run from the repo root; default config/state paths resolve from the repository root via `Paths`, with env overrides `HIPPOCOMPASS_CONFIG`, `HIPPOCOMPASS_STATE`, `HIPPOCOMPASS_TOOL`, `HIPPOCOMPASS_HOOKS` (non-empty only). No default tool, hooks root, or workspace controller exists. Wheel input runs active scripted tools first; when navigation is active, hooks run before the native default (`input::apply_wheel_default`, symmetric exponential zoom factor/clamps/pan rules), while inactive navigation runs hooks only with no native fallback. Mouse middle-button hold-drag pans through `middle-pan`; primary/right/other buttons and touch/stylus/pen do not pan natively. Optional direct input hooks need `hook.json` plus `handleInput(event)` source and run in priority/id order before the native default. See [README](README.md), [architecture](docs/architecture.md), and [scripting](docs/scripting.md) for full input/hook/headless contracts.

After building once, run `python3 scripts/dev/fast-content-check.py` (all 15 scenarios; pass names to filter; `--list` needs no binary). It never invokes Cargo; resolve output/contract details in [README](README.md#fast-content-native-input-host-menu-nodetool-and-hook-checks-prebuilt-host).

## Hard boundaries

- **Thin generic host:** keep app-specific behavior/content in scripts; no proof-specific Rust host concepts. The native default wheel policy in `input.rs` is authoritative and optional direct input hooks never duplicate it. Do not reintroduce a disk-loaded controller, `--workspace`/controller paths, `@app/input`, or a duplicate native fallback.
- **Viewport/camera/scene boundary:** viewport owns runtime surface geometry; camera owns only canonical `ViewTransform`/editor commands/persistence; `RootScene` owns the node tree and references the id-only `World`; the view renders `RootScene` render nodes in pre-order tree order (no hardcoded layer order) with the host menu overlay topmost; `ToolLayer` is a host controller above the scene, not a node. Never put viewport size/content/tree on `Camera`, reintroduce `EditorScene`, or duplicate transform arithmetic outside `ViewTransform`. See [architecture](docs/architecture.md).
- **No old app stack:** do not reintroduce old `hc-server`, `hc-protocol`, or client code, or their server/restaurant architecture docs.
- **No default UI furniture / empty-workspace invariant:** default `RootScene` has native `Camera`/`Background`/`Grid` nodes, but no default panels, toolbars, HUD, overlays, presets, content placeholders, or open menu. With no tool: no `Content`/`Controller` nodes, no content VM, no scripted tools; `Paths.hooks == None`: no hook VM/scan; by default no script VM. View emits only `editor.viewport` containing `editor.background`/`editor.grid`; hook units are invisible (`with_ui(false)`); content renders only through its `Content` wrapper `editor.content`; host menu `editor.menu` exists only while opened by the hold-left gesture. Native wheel and mouse middle-button pan keep the empty workspace usable.
- **Scripts own content and hook behavior:** content gets `@rune/ui`, `@app/camera`/`@app/config`, and content-only `@app/nodes`/`@app/tools`; it never receives raw global input. Hook units get only `@app/camera`/`@app/config` with `with_ui(false)`, never `@app/nodes`/`@app/tools`; `@app/input` is retired. No fs/net/process/OpenCode capabilities; host does not interpret config keys; native wheel policy is native Rust.
- **RootScene/node invariants:** `RootScene` is always present with default `Camera`/`Background`/`Grid`; `NodeKind` is limited to six kinds (`RootScene`/`Camera`/`Background`/`Grid`/`Content`/`Controller`), with monotonic never-reused ids, stable keys, parent/ordered children, optional finite non-negative bounds, entered/ready lifecycle, snapshots/revision. Tree mutations are host-driven only and reject invalid root/reparent/cycle/id/key/bounds operations without mutation. Lifecycle/tree-order rendering follow [architecture](docs/architecture.md) and [design/scene-and-nodes](docs/design/scene-and-nodes.md): pre-order rendering with no hardcoded layer order; `Background`/`Grid` extend only via owned `Controller` children with narrow validated commands; scripts get only `@app/nodes` controller attach/remove/command, never arbitrary node mutation or general serialize/undo. 2D, no node/tool catalog.
- **Host input/tool layer invariants:** `ToolLayer` is not a node; built-ins `navigation`/`middle-pan`/`hold-menu` are active by default, active tool defaults to `navigation`, and there is no tool catalog. Precedence is UI/menus → active scripted tools (registration order) → hooks/native tool behavior → passed-through content/local handlers; wheel runs active scripted → hooks → native default once only when navigation is active (inactive navigation hooks-only, no native fallback), and magnify is native only when navigation is active. Captures route Move/Up to the captured tool even if deactivated; native middle-pan is mouse-only; scripted `ToolDrag` captures through Up and flushes on Up. The hold-left menu is host-owned UI overlay (not a node), armed only while `hold-menu` is active; native tool/menu labels/items are fixed, scripted long-press runs only while `hold-menu` is active, and the proof `proof.surface`/`proof.menu` workaround is removed. Scripted handlers/captures/errors follow the scripting contract (2D only; no tool selection UI/shortcuts/custom menus/gameplay runtime input layer; hooks are wheel-only). See [design/input-and-tools](docs/design/input-and-tools.md) and [scripting](docs/scripting.md).
- **Content node + reload generation safety:** one mounted content unit is a real `Content` node under `RootScene` after defaults; its node id is reserved before VM construction and its node lifecycle drives script `enter`/`ready`/`exit` (`ContentUnit::load` does not auto-run); root/default/content ids persist across reload. Per-VM boot generations/candidate transactions isolate candidate reads/mutations; successful commit cleans old-generation controllers/tools/events (including `render`/`saveHotState` creations) and reruns `enter`/`ready`; failed reload/error-card candidate rolls back candidate mutations and keeps the last-good generation live when one exists; failed initial runtime start rolls back candidate mutations and attaches/remains in error-card state with no live VM (`script_live = false`, `enter`/`ready` do not run). Unmount/detach cleans owned controllers/tools/events and invokes `exit` once (never reload). Selection/focus validate on set and are not auto-pruned on general host detach (only generation cleanup prunes missing refs); one content node; render is not a lifecycle boundary. Full rules in [scripting](docs/scripting.md#reload-generation-transactions).
- **Direct input hook invariants:** opt-in explicit hooks root; each unit needs `hook.json` (schema 1, id, priority, points `["wheel"]`) plus script sources and exports `handleInput(event)`. Invisible `with_ui(false)` VMs run after active scripted tools in priority/id order; first handled result consumes/skips native default, falsy passes, errors consume without native default/later hooks and rate-limit diagnostics; failed reloads keep last-good VM/manifest/state; idle unchanged polls never enter a VM. Only `wheel`; full envelope/result/reload contract in [scripting](docs/scripting.md).
- **Default live tier and promotion:** PsychoScript is the default live tier for script-owned behavior/content; native Rust promotion is deliberate/evidence-driven per [docs/promotion.md](docs/promotion.md), keeping one active implementation and retiring/archiving replaced scripts. Applied to the workspace wheel policy (2026-12-22): native default authoritative; retired controller archived non-live under `scripts/archive/workspace-controller/` (never loaded/embedded/polled/watched or used as fallback). Optional direct input hooks are opt-in extensions, not a duplicate default policy.
- **Plain local files for durable state:** `config.json` and `state/workspace-view.json` (defaults under repo root; env overrides above); no database/server state; hot state is in-memory reload state only. Keep live config outside script source and hook unit directories (`.json` files are part of source snapshots).
- **Documented subset and current deferrals:** content uses construct/top-level, optional `saveHotState`/`loadHotState`, node-driven `enter`/`ready`/`exit`, per-frame node poll (`Script::poll` tasks/timers + error-card reconciliation); node lifecycle subset is implemented as above; hook units have no host lifecycle/error-card contract and ignore idle polls. Deferred/not implemented: 3D, node/tool catalog or extra kinds/tools, arbitrary script node mutation/general node serialize/undo, pause/resume, fixed-step, multiple content nodes/worlds, `Script::watch`, VM snapshot, tool selection UI/shortcuts/custom/scripted menu items, scripted long-press while `hold-menu` inactive, gameplay runtime input, hook points beyond `wheel`, time-windowed tool diagnostics (current dedup is lifetime per tool+message), selection/focus auto-clear on general host detach, broader controller commands. Do not claim or wire unimplemented features.
- **Host crate safety:** `crates/host` has `#![forbid(unsafe_code)]`.
- **Workflow:** follow the active global OpenCode agent workflow for roles, worktrees, review, integration, and build/test execution, together with project-specific rules/contracts here and in docs.

## Docs

- [README](README.md): quick start, commands, default RootScene/empty workspace, native wheel, input hooks, host menu, content hot reload, config/state, fast checks.
- [docs/index.md](docs/index.md): documentation map.
- [docs/architecture.md](docs/architecture.md): implemented host structure: RootScene/node tree/lifecycle/tree-order rendering, world/camera/grid, empty-workspace invariant, tool layer/menu, native wheel/hooks, persistence, content node/error cards/reload transactions.
- [docs/scripting.md](docs/scripting.md): host/script boundary, native wheel/tool precedence, direct hooks contract, `@app/nodes`/`@app/tools`/scripted tools, proof contract, lifecycle subset, hot state, `@app/config`/`@app/camera`, reload generation transactions, errors/limits.
- [docs/roadmap.md](docs/roadmap.md): M1/M2 done checklists and deferred/next ideas.
- [docs/promotion.md](docs/promotion.md): implementation tier/promotion/archive model (applied to workspace wheel policy 2026-12-22).
- [docs/design/index.md](docs/design/index.md): implemented M2 subset vs remaining target/deferrals for [scene/nodes](docs/design/scene-and-nodes.md) and [input/tools](docs/design/input-and-tools.md).
