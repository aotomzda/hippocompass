# Roadmap (Milestone 1)

Status of the thin Rune host experiment on `exp/thin-host`. Checked items are implemented and covered by the M1 tests/docs; unchecked items are explicitly deferred or next-idea candidates, not commitments.

## Milestone 1 — done

- [x] Native shell/window spec (`Hippocompass`, default `960x640`) with clipped full-window viewport.
- [x] Host camera service: state, transforms, zoom-at-cursor, magnify zoom, mouse middle-button hold-drag pan (primary drag reserved for content/interaction; right/secondary, other buttons, and touch/stylus/pen drags do not pan), fit/focus/reset, clamping, immediate transform, plain-file view persistence; continuous-input scope so hook/native camera commands coalesce during input.
- [x] Adaptive world-aligned grid drawn in screen space; camera-independent screen-space background.
- [x] Host-owned `World` record referenced by `EditorScene` (not a node); `WorldSpace` as coordinate convention only.
- [x] Native default wheel policy promoted to native Rust as the single authoritative implementation (`input::apply_wheel_default` / `wheel_zoom_factor` in `crates/host/src/input.rs`, dispatched via `InputPipeline::dispatch_wheel` / `view::on_wheel` inside `CameraHandle::with_continuous_input`): plain vertical wheel zooms at cursor with a symmetric exponential factor so equal opposite deltas cancel; touch/precise scroll, Shift/Alt, horizontal-dominant scroll pan; clamps, non-finite sanitization, canonical transform anchoring, persistence.
- [x] Workspace wheel-policy promotion applied per [promotion.md](promotion.md): retired disk-loaded workspace-controller script archived non-live at `scripts/archive/workspace-controller/init.js` with provenance/README (never loaded, mounted, embedded, polled, watched, or used as a fallback); removed `WorkspaceController`/`workspace.rs`, `State.workspace`, `Paths.workspace`, `--workspace`/`HIPPOCOMPASS_WORKSPACE`, controller-only `@app/input`, and the duplicate native fallback.
- [x] Optional direct input hooks (`crates/host/src/input_hooks.rs`): opt-in explicit hooks root via `--hooks DIR`/`--hooks=DIR` or `HIPPOCOMPASS_HOOKS` (default `Paths.hooks = None` means zero hook VMs and no hook directory scanning); hook-unit subdirectories with strict `hook.json` manifest (`schema_version: 1`, id, priority, points `["wheel"]`) and recursive source snapshot; one invisible `with_ui(false)` VM per unit separate from `World`/layers, no render/lifecycle/hot-state contract or error card, capabilities only `@app/camera` and `@app/config` (`@app/input` retired); `handleInput(event)` envelope (`schema`, `point`, monotonic `sequence`, non-decreasing `time_ms`, raw `event`, immutable `context`); ascending priority then id ordering; first truthy/handled stops chain and skips native default, falsy/undefined/`{handled:false}` passes through to native default once, `{handled}` must be boolean; direct `@app/camera` mutation inside continuous input; throw/timeout/invalid result consumes event, skips default and later hooks, keeps mutations, rate-limited per-hook diagnostics (1000 ms event time with suppressed count); source polling/live reload with last-good VM/manifest/state retention, duplicate-id handling, root/unit removal/unreadable handling, idle polls without VM entry; only the `wheel` point is implemented.
- [x] Empty-workspace invariant: no tool means `World` empty and no content VM; no hooks root means no hook VM and no hook directory scanning; by default no script VM at all; exactly the three native layers (`editor.viewport`, `editor.background`, `editor.grid`), with no default nodes/panels/overlays/placeholders. Opt-in hook units are invisible and separate; native default wheel keeps input usable.
- [x] Explicit proof content unit in `scripts/proof` (`--tool scripts/proof` or `HIPPOCOMPASS_TOOL`), with world content keys, native spin loop, press counter, config label/accent/spin, and hot state.
- [x] Host source polling hot reload for mounted content with `saveHotState`/`loadHotState`, rerun of `enter`/`ready`, syntax-error retention and recovery, error-card Reload reconciliation, screen-space error cards, and `editor.content` lazy layer; optional hook units reload live from source without host lifecycle/error-card handling.
- [x] Generic live config file reload (`config.json`, `HIPPOCOMPASS_CONFIG`) with last-good fallback; `@app/config` read-only `get()` + `changed` signal for mounted content and hook listeners.
- [x] Narrow capabilities: `@app/camera` (`get`, `panBy`, `zoomAt`, `focusBounds`, `focusPoint`, `reset`) for content and hooks; `@app/config` read-only; `@app/input` retired and never registered.
- [x] M1 lifecycle subset for content: construct/top-level, optional `saveHotState`/`loadHotState`, host-invoked optional `enter`/`ready` via `Script::query`, per-frame `Script::poll`, `exit` on unmount/shutdown; missing hooks are quiet no-ops. Hook units share construct/top-level + polled tasks/timers and source reload, with no host lifecycle calls or error card.
- [x] In-process test coverage (`cargo test -p hippocompass-host`), Rune headless verification workflow (`--tree`, `--snap`, `--script`), and isolated prebuilt-host fast checks (`scripts/dev/fast-content-check.py`: 12 content/native-wheel/middle-drag-pan/hook scenarios with temp proof copy, per-scenario temp hooks root via `HIPPOCOMPASS_HOOKS`, isolated config/state, and live temp hook-source reload; never invoking Cargo).
- [x] M1 documentation (`README.md`, `AGENTS.md`, `docs/`) updated for native wheel default, native middle-button pan drag, archive, optional input hooks, and the new empty-workspace invariant.

## Agreed target design (not implemented): RootScene, node tree, and input/tool layer

The earlier "generic node/unit tree in `World`" candidate is superseded by the agreed target design in [docs/design/index.md](design/index.md). **None of it is implemented yet**; the checked M1 items above remain the current host.

- [Scene and nodes](design/scene-and-nodes.md): default `RootScene` with native `Camera`, `Background`, and `Grid` nodes under the same node tree/envelope/lifecycle as any other node; paint order follows tree order; `RootScene` persists across content reloads and references the active runtime `World`.
- [Input and tools](design/input-and-tools.md): host-owned input/tool layer above the scene with session state and precedence (UI/menus → tool layer/active tools → content/local node handlers); global gestures move there, replacing the temporary proof `proof.surface` hold-left workaround.

Target implementation increments (in order):

1. Minimal generic node envelope/tree + host-owned lifecycle (`enter`/`ready`/`poll`/`exit`; host-driven mutations; no node catalog).
2. Native `Camera`/`Background`/`Grid` as default `RootScene` nodes (same lifecycle/tree; default root order; remove fixed hardcoded layer-order assumptions when this lands).
3. Content node migration (`RootScene` persists across content reloads; content mounted under `RootScene`; active runtime `World` referenced by `RootScene`; preserve the no-VM default when nothing scripted is mounted).
4. Host-owned input/tool layer + session state and precedence; move global gestures including the proof hold-left menu trigger into the tool layer and retire the temporary proof surface workaround.
5. Add new node kinds only on concrete need; no node catalog.

## Design/process model (applied to the workspace wheel policy)

- [Promotion model](promotion.md): PsychoScript is the default live implementation tier; promotion to native Rust is deliberate and evidence-driven, keeps one active implementation at a time, and retires/archives the replaced script rather than keeping a duplicate fallback. **Applied to the workspace wheel policy on 2026-12-22:** the native default (`input::apply_wheel_default`/`wheel_zoom_factor`) is authoritative, the retired controller is archived non-live at `scripts/archive/workspace-controller/`, and the duplicate fallback is removed. Optional direct input hooks are explicit opt-in extensions, not a duplicate default policy.

## Deferred / next ideas

### Architecture and promotion

- [ ] Future promotions of other script-owned mechanisms beyond the applied workspace wheel policy (candidate following [promotion.md](promotion.md), not committed).

### UI and workspace

- [ ] Opt-in screen overlays/panels (no default panels, toolbars, HUD, or overlays).
- [ ] Richer grid/background options.
- [ ] Multi-document/workspace state.

### Script runtime and lifecycle

- [ ] Input hook points beyond `wheel` (the hook pipeline is generic, but manifests currently accept only `"wheel"` and only wheel dispatch is wired).
- [ ] Multiple mounted tools/children worlds and parent/child readiness.
- [ ] Pause/resume and fixed time steps.
- [ ] `Script::watch` watchers and/or richer file-reload strategies.
- [ ] Preview `World`/isolation.
- [ ] Process/preview isolation.

### Capabilities and scale

- [ ] OpenCode capability.
- [ ] File capabilities.
- [ ] Spatial culling/virtualization.

### Polish

- [ ] Documentation and test polish.
