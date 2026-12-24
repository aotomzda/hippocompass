# Hippocompass agent guide

Hippocompass is a thin, generic native Rune host for a 2D world-space workspace (`exp/thin-host`, Milestones 1–2 implemented). Rust owns the shell, `Viewport`/`CameraHandle`/`ViewTransform`, always-present `RootScene` node tree/lifecycle, host `ToolLayer`/session/hold-left menu, native default wheel policy, grid/background, config/state, narrow capabilities, VM runtimes, and reload generation transactions. `World` is an id-only runtime record referenced by `RootScene`; `EditorScene` is removed. Scripts own content and optional direct input hooks. `scripts/proof/init.js` is proof content, not default content; the retired controller under `scripts/archive/workspace-controller/` is archived, non-live, and never loaded.

## Scope and knowledge

- Do exactly what the user asked; literal request only. Propose additions instead of implementing them. Non-trivial changes need alignment, a `proposed/` note, and explicit user approval before implementation; record decisions with the `agent-notes` skill.
- **Mechanical doc alignment:** Edits that only bring existing docs/notes into line with an already-approved change — its changelog entry, affected current-fact docs (`README.md`, `docs/**`, `AGENTS.md`), index/link/anchor repairs, and required note transitions — are authorized by that change's approval (no separate approval round) when made by an executor of that scope or the central integrator during integration. They must stay strictly entailed by the approved change, be reported in the result, and add no new behavior, policy, rationale, alternatives, or commitments; substantive doc content still needs alignment and explicit approval. Historical artifacts remain byte-identical; never overwrite user work.
- Knowledge model: root `AGENTS.md` is the concise always-on rule set; `docs/` holds current present-tense facts (see [docs/AGENTS.md](docs/AGENTS.md)); `.agents/notes/` holds bounded decisions under `proposed/`, `implemented/`, `rejected/`, `archived/` and six categories (`feature`, `bug-fix`, `simplification`, `architecture`, `process`, `testing`). There is no global `INDEX.md`; find notes by status/category and frontmatter `scope`. Implemented notes describe current facts; rationale, alternatives, and costs live in notes, not docs.
- Keep docs current facts, link rather than duplicate, preserve historical artifacts byte-identical, and update `docs/index.md` and links when docs change.

## Project rules and invariants

- **Thin generic host:** no proof-/app-specific Rust host concepts; no old `hc-server`/`hc-protocol`/client stack; host does not interpret config keys. `crates/host` has `#![forbid(unsafe_code)]`.
- **Process/tier:** PsychoScript is the default live tier for script-owned behavior; native promotion is deliberate, evidence-driven, single-implementation, and retires/archives replaced scripts non-live. [docs/promotion.md](docs/promotion.md) is current project process/status material; rationale/evidence lives in process and architecture notes.
- **Rune lockstep pin:** keep `rune` and `rune-psychoscript` on the same revision `7ef18eff12cd8e255715015061509fa46f07d5f1` (`https://github.com/anomalyco/rune`); never bump one independently.
- **Viewport/camera/scene boundary:** `Viewport` owns runtime surface size only; `CameraHandle` owns camera policy/persistence and the canonical `ViewTransform` inverse (never viewport size/content/tree); `RootScene` owns the node tree and references id-only `World`; the view renders `RootScene` render nodes in pre-order tree order (no hardcoded layer order) with the host menu overlay topmost; `ToolLayer` is a host controller above the scene, not a node.
- **Empty workspace / no default UI furniture:** default `RootScene` has native `Camera`/`Background`/`Grid`; no `Content`/`Controller`/`Element`, no script VM, no panels/toolbars/HUD/overlays/presets/open menu (`Paths.tool == None`, `Paths.hooks == None`). View emits exactly `editor.viewport` containing `editor.background`/`editor.grid`; hook units are invisible; content's own `render(view)` surface renders through `editor.content`, while content-owned `Element` nodes render through their host-owned world-space wrappers; `editor.menu` exists only while opened. Native wheel and mouse middle-button pan keep it usable.
- **RootScene/node invariants:** `RootScene` is always present; `NodeKind` is limited to seven kinds (`RootScene`, `Camera`, `Background`, `Grid`, `Content`, `Controller`, and one generic content-owned `Element`); monotonic never-reused ids, stable keys, parent/ordered children, optional finite non-negative bounds, entered/ready lifecycle, snapshots/revision; mutations are host-driven only and invalid operations are rejected without mutation. `Background`/`Grid` extend only via owned `Controller` children with narrow validated commands; `Element` nodes are content-owned with pure-data state `{ownerContent, export, props}` (opaque plain JSON props, validated bounded render export name, no Rune `El` inspection/serialization, never written to durable `state/`, no host-built/default Elements) and attach under any existing non-`Controller` parent in `RootScene`. Scripts get only narrow owner-scoped `@app/nodes` ops for their content-owned `Controller`/`Element` nodes, never arbitrary node mutation/serialize/undo. 2D only; no node/tool catalog. See [generic Element scene node](.agents/notes/implemented/architecture/2026-12-24-generic-element-node.md).
- **Scripts and capabilities:** content gets `@rune/ui`, `@app/camera`/`@app/config`, and content-only `@app/nodes`/`@app/tools`, never raw global input; hooks get only `@app/camera`/`@app/config` with `with_ui(false)` and `handleInput(event)` for wheel; `@app/input` is retired; no fs/net/process/OpenCode capabilities.
- **Input/tool precedence:** UI/menus → active scripted tools (registration order) → hooks/native tool behavior → passed-through content/local handlers. Wheel runs scripted → hooks → native default once only when `navigation` is active (inactive navigation runs hooks-only, no native fallback); magnify is native only when navigation is active; hooks are wheel-only. Captures route Move/Up to the captured tool even if deactivated; native pan is mouse middle-button drag only; the hold-left menu is host UI, armed only while `hold-menu` is active, with fixed labels/items, and scripted long-press dispatch exists only while active.
- **Content reload safety:** content is a real `Content` node; node lifecycle drives script `enter`/`ready`/`exit`; per-VM generation transactions isolate candidate reads/mutations, clean old generation-tagged controllers/elements/tools/events on commit, roll back failed candidates, preserve last-good live state, and keep failed initial starts in error-card state with `script_live = false`; one content node; render is not a lifecycle boundary. See [docs/scripting.md](docs/scripting.md#reload-generation-transactions).
- **Durable state:** plain local files `config.json` and `state/workspace-view.json`; keep live config outside script/hook source dirs; hot state is memory-only.
- **Deferred:** 3D, node/tool catalog, additional node kinds beyond the generic `Element`, extra tools, arbitrary node mutation/serialize/undo, pause/resume/fixed-step, multiple content nodes/worlds, `Script::watch`, VM snapshot, live coding-agent wiring or no-reload live execution of agent-authored UI, tool selection UI/shortcuts/custom/scripted menus, scripted long-press while `hold-menu` is inactive, gameplay runtime input, hook points beyond `wheel`, time-windowed tool diagnostics, selection/focus auto-prune, broader controller commands. Do not wire or claim unimplemented features.

## Build, run, test (repo root)

```bash
cargo build -p hippocompass-host
cargo run -p hippocompass-host                              # empty workspace, no script VM
cargo run -p hippocompass-host -- --tool scripts/proof     # mount proof content
cargo test -p hippocompass-host
python3 scripts/dev/fast-content-check.py                  # prebuilt host, 15 scenarios, never Cargo
```

Headless Rune flags: `--tree OUT.json`, `--snap OUT.png`, `--script FILE.json` (combine with `--tool`/`--hooks`). Run from repo root; config/state/CLI env keys: `HIPPOCOMPASS_CONFIG`, `HIPPOCOMPASS_STATE`, `HIPPOCOMPASS_TOOL`, `HIPPOCOMPASS_HOOKS` (CLI wins; empty ignored). See [README](README.md), [architecture](docs/architecture.md), and [scripting](docs/scripting.md).

## Documentation

- [README](README.md): quick start, commands, desktop launcher, headless and fast checks.
- [docs/index.md](docs/index.md): docs map, process, history/changelog, reports/archive, and note convention.
- [docs/architecture.md](docs/architecture.md): implemented host structure and boundaries.
- [docs/scripting.md](docs/scripting.md): host/script boundary, capabilities, hooks, tools, and reload rules.
- [docs/roadmap.md](docs/roadmap.md): current status, deferred/next items, and open rationale questions.
- [docs/promotion.md](docs/promotion.md): current process/tier status (default PsychoScript tier, deliberate native promotion, retire/archive).
- [docs/history.md](docs/history.md): completed M1/M2 history; [docs/changelog.md](docs/changelog.md): forward changelog.
- [docs/AGENTS.md](docs/AGENTS.md): docs editing rules.
- Decision notes: `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md`; use the `agent-notes` skill; no global index.
