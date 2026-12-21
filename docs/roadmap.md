# Roadmap (Milestone 1)

Status of the thin Rune host experiment on `exp/thin-host`. Checked items are implemented and covered by the M1 tests/docs; unchecked items are explicitly deferred or next-idea candidates, not commitments.

## Milestone 1 — done

- [x] Native shell/window spec (`Hippocompass`, default `960x640`) with clipped full-window viewport.
- [x] Host camera service: state, transforms, plain-wheel pan, Ctrl/Cmd (not Alt) zoom-at-cursor, magnify zoom, primary drag pan, fit/focus/reset, clamping, immediate transform, plain-file view persistence.
- [x] Adaptive world-aligned grid drawn in screen space; camera-independent screen-space background.
- [x] Host-owned `World` record referenced by `EditorScene` (not a node); `WorldSpace` as coordinate convention only.
- [x] Empty-workspace invariant: no tool means no VM and exactly the three native layers (`editor.viewport`, `editor.background`, `editor.grid`), with no default nodes/panels/overlays/placeholders.
- [x] Explicit proof content unit in `scripts/proof` (`--tool scripts/proof` or `HIPPOCOMPASS_TOOL`), with world content keys, native spin loop, press counter, config label/accent/spin, and hot state.
- [x] Host source polling hot reload with `saveHotState`/`loadHotState`, rerun of `enter`/`ready`, syntax-error retention and recovery, error-card Reload reconciliation, screen-space error cards, and `editor.content` lazy layer.
- [x] Generic live config file reload (`config.json`, `HIPPOCOMPASS_CONFIG`) with last-good fallback; `@app/config` read-only `get()` + `changed` signal.
- [x] Narrow `@app/camera` capability: `get`, `panBy`, `zoomAt`, `focusBounds`, `focusPoint`, `reset`.
- [x] M1 lifecycle subset: construct/top-level, optional `saveHotState`/`loadHotState`, host-invoked optional `enter`/`ready` via `Script::query`, per-frame `Script::poll`, `exit` on unmount/shutdown; missing hooks are quiet no-ops.
- [x] In-process test coverage (`cargo test -p hippocompass-host`) plus Rune headless verification workflow (`--tree`, `--snap`, `--script`).
- [x] M1 documentation (`README.md`, `AGENTS.md`, `docs/`).

## Deferred / next ideas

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
