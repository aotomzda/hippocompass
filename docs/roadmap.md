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

## Proposed next increment (not implemented): generic node/unit tree in `World`

This is a design candidate only; no generic node/unit code exists yet.

- Add a uniform node/unit envelope in `World`: stable ID, optional parent/children links, and world-space bounds (`Rect`, still using the `WorldSpace` convention).
- Mutations are host-driven (attach, detach, reparent, replace); scripts do not mutate the tree directly.
- Lifecycle: top-down `enter` when a node is attached, then bottom-up `ready` once the subtree is attached/prepared; detach/unmount invokes `exit` (and clean shutdown behavior mirrors the existing content-unit rules).
- Reuse the viewport/camera contracts: `ViewTransform::layer_transform` for placement, `visible_world_rect` for culling, and `viewport_to_world`/`world_to_viewport` for picking. Do not duplicate transform arithmetic.
- Keep the empty-workspace invariant: an empty tree still means no content VM (no hook VM either unless an explicit hooks root is mounted; hook units stay invisible and separate), the native default wheel policy remains authoritative, and the view still has exactly `editor.viewport` / `editor.background` / `editor.grid`.
- Map the existing single mounted `ContentUnit` to one root node/unit attached to `World`; its current optional `enter`/`ready`/`exit` behavior remains the base case for the tree lifecycle.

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
