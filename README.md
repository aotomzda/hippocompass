# Hippocompass

Hippocompass is a thin, generic native [Blood](https://github.com/anomalyco/blood) host (`src/*.blood`) for an extensible 2D world-space workspace built on Blood's `pkg/ui` and `pkg/ui/app`, embedding pure-Blood [PsychoScript](https://github.com/anomalyco/psychoscript) (`vendor/psychoscript/`, MIT, `caps: []`, zero FFI) as the live scripting tier. The host acts as a microkernel: it owns the viewport/camera, `RootScene` node tree, layered raw/managed pointer and keymap pipeline, world-space ink (`f64` precision, C1 streaming LOD + per-LOD tile-local tiling), reload generation transactions, and host-managed per-Element node VMs—leaving tools, overlays, and workspace behavior extensible in PsychoScript without recompiling the host.

## Requirements

- [Blood](https://github.com/anomalyco/blood) (`v0.0.30+`) and Clang 16+ (Clang 19+ for native Linux GUI windows).
- Linux GUI (`wgpu-native` v29 + `-dev` packages), desktop launcher, diagnostics, and profiling setup: [docs/guides/development.md](docs/guides/development.md).
- Toolchain/package pin & upgrade workflow: [docs/guides/upstream-updates.md](docs/guides/upstream-updates.md).

## Quick start

```bash
# Empty workspace (native camera, background, grid, freehand ink, middle-pan, hold-menu)
blood run --release

# Mount the proof content unit (scripts/proof/{init,card}.js)
blood run --release -- --tool scripts/proof

# Mount opt-in reference extensions (composer, hold-menu, ink-editor, leader-hud, undo-tree)
blood run --release -- --extensions scripts/extensions
```

### Hot reload & live config

Mounted content (`--tool`), extensions (`--extensions`), configured `extensions` in `config.json`, and `scene.nodes` are scanned on a 200 ms watch cadence with transactional reload/rollback. Config `extensions` entries may be local directories or GitHub repositories (cloned into `state/extensions-cache/` on first use). Camera view state persists atomically to `state/workspace-view.json` (`center` + `zoom` only; override with `HIPPOCOMPASS_STATE`), and schema-v1 workspace state persists atomically to `state/workspace.json` (ink strokes + pen defaults, host-owned `Element` nodes, and `ScriptUnit` hot states; override with `HIPPOCOMPASS_WORKSPACE`; Day-0 blank invariant). Viewport size, selection, overlays, and render caches remain session-only in memory.

## Build, check, lint, and test

```bash
blood check .
blood lint .
blood test 'hippocompass.' --engine native
blood build --dev
blood build --release
```

`blood lint .` reports 0 warnings and 0 advice in `src/*.blood` (only 5 known upstream `advice` items inside vendored `vendor/psychoscript/`; see [docs/guides/upstream-updates.md](docs/guides/upstream-updates.md#upstream-lint-baseline)).

## Documentation

- [Documentation map](docs/index.md)
- **Specs:** [Architecture](docs/specs/architecture.md) · [Scripting](docs/specs/scripting.md) · [Promotion](docs/specs/promotion.md)
- **Internals:** [Input pipeline](docs/internals/input-pipeline.md) · [Ink pipeline](docs/internals/ink-pipeline.md) · [Render & caching](docs/internals/render-caching.md) · [Script runtime](docs/internals/script-runtime.md)
- **Guides:** [Development, diagnostics, and profiling](docs/guides/development.md) · [Upstream updates](docs/guides/upstream-updates.md)
- **Planning & history:** [Roadmap](docs/planning/roadmap.md) · [Open problems](docs/planning/problems.md) · [Changelog](docs/history/changelog.md) · [History](docs/history/history.md)
- **References (research):** [Code Mode](docs/references/codemode.md) · [OpenCode Reloaded](docs/references/opencode-reloaded.md) · [Agent canvas research](docs/references/agent-canvas-research.md) · [OpenCode plugin system](docs/references/opencode-plugin-system.md) · [Stage 3 ZUI rebasing research](docs/references/stage3-zui-rebasing-research.md)
- **Agent workflow:** [AGENTS.md](AGENTS.md) · [docs/AGENTS.md](docs/AGENTS.md) · immutable decision log under `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md` · skills vendored from `agent-dx` (see [.agents/skills/VENDORED.txt](.agents/skills/VENDORED.txt)).

## Credits

- **Dependencies:** [Blood](https://github.com/anomalyco/blood) (`v0.0.30`), [PsychoScript](https://github.com/anomalyco/psychoscript) (`main`, `1a770354`, post-`v0.23.0`, MIT), Clang 16+ (Clang 19+ for native Linux GUI windows).
- **Design references:** [Godot Engine](https://github.com/godotengine/godot-docs) (node tree, groups, subtree pause), [Excalidraw](https://github.com/excalidraw/excalidraw) (stroke data model), [Hex](https://github.com/anomalyco/hex) (ink smoothing), [Code Mode](docs/references/codemode.md) (agent tool composition).

## License

MIT — see [LICENSE](LICENSE).
