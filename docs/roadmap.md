# Roadmap (Milestone 1)

Status of the thin Rune host experiment on `exp/thin-host`. Checked items are implemented and covered by the M1 tests/docs; unchecked items are explicitly deferred or next-idea candidates, not commitments.

## Milestone 1 — done

- [x] Native shell/window spec (`Hippocompass`, default `960x640`) with clipped full-window viewport.
- [x] Host camera service: state, transforms, zoom-at-cursor, magnify zoom, primary drag pan, fit/focus/reset, clamping, immediate transform, plain-file view persistence; continuous-input scope so script camera commands coalesce during input.
- [x] Adaptive world-aligned grid drawn in screen space; camera-independent screen-space background.
- [x] Host-owned `World` record referenced by `EditorScene` (not a node); `WorldSpace` as coordinate convention only.
- [x] Default invisible workspace-controller PsychoScript VM (`scripts/workspace/init.js`, loaded from disk from `scripts/workspace`, override `HIPPOCOMPASS_WORKSPACE`/`--workspace`, separate from `World`, `with_ui(false)`, no render/lifecycle/hot-state exports or error card): owns wheel policy (plain vertical wheel zooms at cursor with a symmetric exponential factor so equal opposite deltas cancel; trackpad/touch/precise scroll, Shift/Alt, horizontal-dominant scroll pan), raw `@app/input` signal, controller-only capability boundary, logged failures, and minimal native fallback.
- [x] Live workspace-controller source polling/hot reload: distinct source edits swap the VM/top-level listener live while preserving camera pose, persisted state, and view; failed compile/swap reloads keep the last-good VM/policy live (bad snapshot not retried until a distinct edit); unreadable directories log once and keep any old VM; startup missing/unreadable/compile failure leaves the controller not live with the native fallback and a later valid source can recover live.
- [x] Empty-workspace invariant: no tool means `World` empty and no content VM, one default invisible workspace controller VM (never renders), and exactly the three native layers (`editor.viewport`, `editor.background`, `editor.grid`), with no default nodes/panels/overlays/placeholders; controller failure still leaves three usable native layers.
- [x] Explicit proof content unit in `scripts/proof` (`--tool scripts/proof` or `HIPPOCOMPASS_TOOL`), with world content keys, native spin loop, press counter, config label/accent/spin, and hot state.
- [x] Host source polling hot reload for mounted content with `saveHotState`/`loadHotState`, rerun of `enter`/`ready`, syntax-error retention and recovery, error-card Reload reconciliation, screen-space error cards, and `editor.content` lazy layer; the disk-loaded workspace controller reloads live from source without lifecycle/hot-state hooks or error card.
- [x] Generic live config file reload (`config.json`, `HIPPOCOMPASS_CONFIG`) with last-good fallback; `@app/config` read-only `get()` + `changed` signal.
- [x] Narrow `@app/camera` capability: `get`, `panBy`, `zoomAt`, `focusBounds`, `focusPoint`, `reset`.
- [x] M1 lifecycle subset: construct/top-level, optional `saveHotState`/`loadHotState`, host-invoked optional `enter`/`ready` via `Script::query`, per-frame `Script::poll`, `exit` on unmount/shutdown; missing hooks are quiet no-ops.
- [x] In-process test coverage (`cargo test -p hippocompass-host`), Rune headless verification workflow (`--tree`, `--snap`, `--script`), and isolated prebuilt-host fast checks (`scripts/dev/fast-content-check.py`: content and workspace-controller scenarios with a temp controller copy, never invoking Cargo).
- [x] M1 documentation (`README.md`, `AGENTS.md`, `docs/`).

## Proposed next increment (not implemented): generic node/unit tree in `World`

This is a design candidate only; no generic node/unit code exists yet.

- Add a uniform node/unit envelope in `World`: stable ID, optional parent/children links, and world-space bounds (`Rect`, still using the `WorldSpace` convention).
- Mutations are host-driven (attach, detach, reparent, replace); scripts do not mutate the tree directly.
- Lifecycle: top-down `enter` when a node is attached, then bottom-up `ready` once the subtree is attached/prepared; detach/unmount invokes `exit` (and clean shutdown behavior mirrors the existing content-unit rules).
- Reuse the viewport/camera contracts: `ViewTransform::layer_transform` for placement, `visible_world_rect` for culling, and `viewport_to_world`/`world_to_viewport` for picking. Do not duplicate transform arithmetic.
- Keep the empty-workspace invariant: an empty tree still means no content VM (the default invisible workspace controller remains separate, renders nothing, and owns wheel policy/fallback) and exactly `editor.viewport` / `editor.background` / `editor.grid`.
- Map the existing single mounted `ContentUnit` to one root node/unit attached to `World`; its current optional `enter`/`ready`/`exit` behavior remains the base case for the tree lifecycle.

## Design/process model (not yet applied)

- [Promotion model](promotion.md): PsychoScript is the default live implementation tier; promotion to native Rust is deliberate and evidence-driven, keeps one active implementation at a time, and retires/archives the replaced script rather than keeping a duplicate fallback. **Not yet applied:** the workspace wheel policy still uses the disk-loaded, hot-reloaded `scripts/workspace/init.js` controller plus the minimal native fallback (`view.rs`/`input.rs`) with the duplicated exponential wheel factor and parity tests.

## Deferred / next ideas

### Architecture and promotion

- [ ] Apply the [promotion model](promotion.md) to the workspace wheel policy: choose one authoritative implementation and remove or archive the duplicate path (candidate cleanup only, not committed).

### UI and workspace

- [ ] Opt-in screen overlays/panels (no default panels, toolbars, HUD, or overlays).
- [ ] Richer grid/background options.
- [ ] Multi-document/workspace state.

### Script runtime and lifecycle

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
