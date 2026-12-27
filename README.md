# Hippocompass

Hippocompass is a thin, generic native [Blood](https://github.com/anomalyco/blood) host (`src/*.blood`) for an extensible 2D world-space workspace built on Blood's `pkg/ui` and `pkg/ui/app`, embedding pure-Blood [PsychoScript](https://github.com/anomalyco/psychoscript) (`vendor/psychoscript/`, MIT, `caps: []`, zero FFI) as the live scripting tier. The host acts as a microkernel: it owns the viewport/camera, `RootScene` node tree, layered raw/managed pointer and keymap pipeline, session-only world-space ink (streaming LOD + `1024×1024` tiling), reload generation transactions, and host-managed per-Element node VMs—leaving tools, overlays, and workspace behavior extensible in PsychoScript without recompiling the host.

## Requirements

- [Blood](https://github.com/anomalyco/blood) (`v0.0.24+`) and Clang 16+.
- Linux GUI (`wgpu-native` v29 + `-dev` packages), desktop launcher, diagnostics, and profiling setup: [docs/development.md](docs/development.md).
- Toolchain/package pin & upgrade workflow: [docs/upstream-updates.md](docs/upstream-updates.md).

## Quick start

```bash
# Empty workspace (native camera, background, grid, freehand ink, middle-pan, hold-menu)
blood run --release

# Mount the proof content unit (scripts/proof/{init,card}.js)
blood run --release -- --tool scripts/proof

# Mount opt-in reference extensions (hold-menu, ink-editor, leader-hud)
blood run --release -- --extensions scripts/extensions
```

### Hot reload & live config

Mounted content (`--tool`), extensions (`--extensions`), and `config.json` (override with `HIPPOCOMPASS_CONFIG`) are scanned on a 200 ms watch cadence with transactional reload/rollback. Camera view state persists atomically to `state/workspace-view.json` (`center` + `zoom` only; override with `HIPPOCOMPASS_STATE`); ink strokes and caches are session-only in memory.

## Build, check, lint, and test

```bash
blood check .
blood lint .
blood test 'hippocompass.' --engine native
blood build --dev
blood build --release
```

`blood lint .` reports 0 warnings and 0 advice in `src/*.blood` (only 4 known upstream `advice` items inside vendored `vendor/psychoscript/`; see [docs/upstream-updates.md](docs/upstream-updates.md#upstream-lint-baseline)).

## Documentation

- [Documentation map](docs/index.md)
- [Development, diagnostics, and profiling](docs/development.md)
- [Architecture](docs/architecture.md) and [Scripting](docs/scripting.md)
- [Roadmap](docs/roadmap.md), [Open problems](docs/problems.md), and [Promotion process](docs/promotion.md)
- [Upstream updates (Blood & PsychoScript)](docs/upstream-updates.md)
- [History](docs/history.md) and [Changelog](docs/changelog.md)
- [Agent guide](AGENTS.md) and [Docs editing rules](docs/AGENTS.md)
- Decision notes: `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md` (frontmatter `scope` is the index; no global index).

## Credits

- **Dependencies:** [Blood](https://github.com/anomalyco/blood) (`v0.0.24`), [PsychoScript](https://github.com/anomalyco/psychoscript) (`0b43902d`, MIT), Clang 16+.
- **Design references:** [Godot Engine](https://github.com/godotengine/godot-docs) (node tree, groups, subtree pause), [Excalidraw](https://github.com/excalidraw/excalidraw) (stroke data model), [Hex](https://github.com/anomalyco/hex) (ink smoothing), [Code Mode](docs/references/codemode.md) (agent tool composition).

## License

MIT — see [LICENSE](LICENSE).
