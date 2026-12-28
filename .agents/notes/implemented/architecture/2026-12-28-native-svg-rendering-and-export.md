---
status: implemented
category: architecture
topic: Native SVG rendering, GPU vector paths, ink export, and headless SVG test suite
scope:
  - "package.blood"
  - "package.lock"
  - "src/svg_cache.blood"
  - "src/node_runtime.blood"
  - "src/script_bridge.blood"
  - "src/content.blood"
  - "src/host.blood"
  - "src/view.blood"
  - "src/main.blood"
  - "src/drawing.blood"
  - "src/psychoscript_tests.blood"
  - "docs/specs/architecture.md"
  - "docs/specs/scripting.md"
  - "docs/internals/script-runtime.md"
  - "docs/planning/roadmap.md"
  - "docs/history/changelog.md"
decided: 2026-12-28
supersedes: []
---

# Native SVG rendering, GPU vector paths, ink export, and headless SVG test suite

## Problem

The user asked to add native SVG support to Hippocompass (pure Blood, zero custom FFI) with a headless test suite treated as a first-class design requirement. Previously Hippocompass had no SVG element, no `@rune/ui` SVG primitive, and no SVG import/export.

Blood `v0.0.25` ships a pure-Blood static `pkg/svg` rasterizer (`parse_path_d`, shapes, nested `<g>` opacity layers, affine transforms, `<linearGradient>`, stroke expansion, `viewBox`, and RGBA8 `render` / `render_svg_into`) alongside `pkg/ui`'s `ui.Window.{upload_image,replace_image,release_image}`, `ui.View.image_styled`, and `ui.canvas.Ctx`. It does not include `<text>` glyphs or SMIL/CSS animations.

## Decision

Implemented all three stages plus the decoupled headless SVG test suite in two verified milestones on 2026-12-28 (Stage 1 commit `67508b8`, Stages 2 & 3 follow-up):

1. **Stage 1 — Static SVG rendering (`67508b8`):**
   - Added `Dep { name: "svg", source: .Blood }` in `package.blood` (pure Blood, zero new FFI; locked with transitive `pkg/xml` at `v0.0.25`).
   - Built `src/svg_cache.blood` (`SvgTextureCache`): `(source_hash, bucket_px)` power-of-2 zoom buckets (`64..2048` px) with `[0.4x, 1.15x]` hysteresis, reusable `svg.Context` scratch, fail-closed limits (`MAX_SVG_SOURCE_BYTES = 262_144`, `MAX_SVG_DIM_PX = 2048`, `MAX_SVG_ENTRIES = 128`, `MAX_SVG_CACHE_BYTES = 64 MiB`), mip fallback during upgrades, zoom-settle debounce (`100` ms) / `MAX_SVG_UPLOADS_PER_FRAME = 2`, `pending_uploads` deduplication, and owner release on node hibernation / unit unmount.
   - Kept `host_draw` free of `ui.WindowHost` effects; `src/main.blood` flushes `pending_releases` and `pending_uploads` via `runner.with_window(ui.app.MAIN)` (`replace_image` / `upload_image` / `release_image`).
   - Added `UiSurfaceKind.Svg`, `ui.svg({ key?, markup?, asset?, ... })` (`__serializeUi` forwarding `markup`/`asset`), `resolve_surface_svg_assets`, and `.svg` support in `is_script_source_file` / `scan_source_dir` (`caps: []` intact).
2. **Stage 2 — GPU vector paths & ink-to-SVG export:**
   - Wired `svg.parse_path_d` → `UiCanvasPrim.{Line, Quad, Cubic}` in `src/node_runtime.blood` (`append_canvas_svg_path_prims` for `op`/`kind == "path"`, preserving `UiCanvasStroke` / `Drift`, bounded by `MAX_SCRIPT_CANVAS_PRIMS = 2048`) and added `ui.canvasPath(d, style)` in `src/script_bridge.blood`.
   - Added zero-dependency `DrawingDocument.to_svg(padding)` in `src/drawing.blood` serializing Stage-2 smoothed quadratic Bézier centerlines (`M ... Q ...` and `<circle>` for 1-point dots), exposed to scripts as `@app/ink.exportSvg(padding?)` (JSON-escaped for `__hc`'s `JSON.parse`).
3. **Stage 3 — Deep-zoom viewport crop & `<text>` overlay lift:**
   - Added `compute_deep_zoom_svg_crop` in `src/host.blood` so world-space SVGs exceeding `MAX_SVG_DIM_PX` on screen rasterize only their visible normalized `SvgCropRect` via `svg.render_svg_into` and place the cropped texture at its exact sub-rect in `draw_script_svg_body`.
   - Added `extract_svg_text_spans` in `src/svg_cache.blood` (parsing `viewBox` and `<text>` spans with XML entity unescaping once on rasterization, cached on `SvgCacheEntry`) rendered as crisp native `ui.View.text` overlays positioned over `ui.View.image_styled` in `src/view.blood`.
4. **Decoupled headless SVG test suite:**
   - `svg_cache_commit_mock_uploads` / `svg_cache_entry_count` drive the entire rasterize → upload → lookup → replace → LRU/owner release pipeline without a display: pixel-level RGBA8 checks (`rect`, `linearGradient`, `bg`, `SvgCropRect`, error bounds), zoom-bucket/hysteresis/mip/debounce/oversized tests, `DrawingDocument.to_svg` → `rasterize_svg_rgba` colored-ink round-trip, `extract_svg_text_spans`, headless `ui.Scene` tests (`UiSurfaceKind.Svg` fallback → image and lifted `<text>`), and end-to-end `MemFs` PsychoScript tests (`ui.svg` inline + `.svg` unit asset + unmount release + `ui.canvasPath` + `@app/ink.exportSvg` + `100×` deep-zoom crop).

## Alternatives considered

- **Rasterize SVG inside PsychoScript / JS canvas shim** — strongest case: zero host dependencies. Rejected because CPU XML parsing and scanline rasterization in the interpreted JS VM would be slow, duplicate Blood's `pkg/svg`, and bypass host LRU memory caps.
- **Tessellate everything to `ui.canvas.Ctx` without `pkg/svg` rasterization** — strongest case: resolution-independent GPU vectors with zero texture memory. Rejected as the sole renderer because `ui.canvas.Ctx` only supports stroked curves and `tri_solid`, not concave fills, even-odd rules, linear gradients, or group opacity layers.
- **Build a full SMIL/CSS animated SVG engine in Stage 1** — strongest case: plays existing animated `.svg` files directly. Rejected because `pkg/svg` is static-only and GPU-driven `ui.canvas.Drift` + `ui.Style` transitions + timer-driven script updates cover current animation needs with far less complexity.
- **Require a live desktop window to test SVG rendering** — strongest case: tests the real GPU upload path directly. Rejected because CI and headless containers lack displays; decoupling rasterization and cache logic from `ui.Window` makes regressions fast and deterministic to catch.

## Consequences

- **Benefit:** Adds static SVG rendering, deep-zoom viewport cropping, `<text>` overlay lifting, resolution-independent stroked GPU vector paths, and ink-to-SVG export in pure Blood with zero custom FFI while preserving `host_draw` purity, `caps: []` sandboxing, hibernation GPU cleanup, and full headless test coverage.
- **Cost / trade-off:** Adds `pkg/svg` (and transitive `pkg/xml`) to `package.blood`/`package.lock`, CPU rasterization and GPU texture memory budgets (bounded by LRU caps and zoom-settle debouncing), and lightweight `<text>` regex-free scanning (handles common `<text x y font-size fill>` attributes rather than full CSS/tspan layout). Real-window alpha premultiplication edges should still be spot-checked during desktop smoke testing.
- **Verification:** Stage 1 (`67508b8`: `blood check .`, `blood lint .` 0 findings in `src/*.blood`, `blood test 'hippocompass.' --engine native` 107/107) and Stages 2 & 3 (`blood check .`, `blood lint .` 0 findings in `src/*.blood`, `blood test 'hippocompass.' --engine native` 111/111, `agent_notes.py validate`, and `check_repo.py`).
