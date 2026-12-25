---
status: implemented
category: architecture
topic: host draw operations
scope:
  - "crates/host/src/drawing.rs"
  - "crates/host/src/bindings.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/view.rs"
  - "crates/host/tests/**"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
  - "docs/roadmap.md"
  - "AGENTS.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Host draw operations

**Landed drawing increment after Excalidraw research.** Click selection and click bindings are implemented separately in [host click selection and bindings](../../implemented/architecture/2026-12-25-host-click-selection.md); this decision covers the approved freehand drawing increment.

## Problem

The user wants hold-and-move freehand drawing before coding-agent wiring. The first increment is session-only in memory, with stroke data, ownership, and operations supporting later persisted freehand drawing and future Excalidraw-inspired behavior. Drawing landed separately from the approved click scope, which initially accepted only click bindings and had no drag bindings or ink.

Excalidraw reference findings (read-only checkout; files under `packages/element/src`, `packages/excalidraw/`, `packages/history/src/`):

- Excalidraw stores a `freedraw` element as raw input samples: element-local `points`, a parallel `pressures` list (empty when simulated), `simulatePressure`, and `strokeOptions {variability, streamline}`, alongside common element style fields (`strokeColor`, `strokeWidth`, `opacity`, etc.) and identity/ordering/collaboration fields (`id`, `x`/`y`, `version`, `versionNonce`, `seed`, fractional `index`, `isDeleted`, timestamps, groups/bindings). Mouse input simulates pressure; pen input records pressure, with a slower streamline for precise pointers. The current default variability is `constant`.
- Rendering derives geometry from stored raw points; it does not persist a flattened path. Variable-width strokes use `perfect-freehand` (size `strokeWidth * 4.25`, thinning 0.6, smoothing 0.5, streamline) to produce an outline; constant-width strokes use a laser-pointer centerline/thick outline with streamline. The smoothing/streamline is applied at render/derived-geometry time, so raw samples remain editable and re-renderable.
- Scene serialization writes `{type:"excalidraw", version:2, source, elements, appState, files}`; deleted elements remain in `elements` as `isDeleted`, and restore validates/sanitizes element fields.
- Undo/redo uses immutable element snapshots/deltas and inverse deltas; a gesture is captured as one durable change at finalize, not one entry per pointer sample (freedraw mutations during a stroke do not create per-point history entries).
- Excalidraw is tool-mode based (selection, freedraw, eraser, hand, etc.): selection/lasso/box select operate on elements; the eraser deletes whole intersecting elements (not partial strokes); pan uses middle drag, secondary drag after its threshold, space+primary drag, or hand mode. Excalidraw's toolbar modes do not match this project's requested gesture split (unmodified click selects, hold-drag draws).

## Decision

The first drawing increment is implemented with this scope:

**Host-owned document and stroke model.** A host-owned `DrawingDocument` in editor state holds session-only world-space freehand strokes, independent of the `Content` node and its reload generations; it works in the empty workspace, survives content reloads in-process, and clears on process exit. No drawing file is written now. The records are plain and serializable so a later persistence layer can save/load the document without changing input routing or rendering:

- each stroke has a stable host stroke id, raw world-coordinate centerline samples in draw order, optional aligned pressure samples and a pressure-simulated/unavailable flag, and the stroke's concrete style: color, width in world units, opacity, `variability` (`constant`|`variable`), and `streamline`. Do not store derived outlines or smoothed points; derive them at render time.
- Excalidraw's collaboration/order/tool metadata (`versionNonce`, `seed`, fractional `index`, `isDeleted`, groups, bindings, timestamps) is not copied; those serve multi-user reconciliation and other element types. A document-level schema version is added when persistence is introduced.
- First-increment style is fixed: a concrete theme-derived color captured at stroke start, a small constant world-unit width (default 2.0), full opacity, constant variability, and mouse streamline default; no style picker exists. Stroke records retain style fields so later style controls and variable-width rendering need no format rewrite.

**Operations and rendering.** `draw_begin(world_point)`, `draw_extend(world_point)`, `draw_finish()`, and `draw_cancel()`. A bound drag begins one stroke, moves append raw world samples (ignore an identical last point), finish commits one stroke atomically, and cancel discards the in-progress stroke. In-progress gesture state is host gesture state separate from tool captures and is not exposed as a new `session.capture` kind. Constant-width rendering derives smoothed world-space centerline geometry at render time from the raw world samples without mutating them: a Hex/tldraw-style exponential streamline filter (fixed alpha 0.45, exact first and last raw anchors, width-relative micro-move dropping) followed by midpoint quadratic Bézier segments, mapped through the canonical camera transform into `rune::Path`, adaptively flattened in viewport space, and stroked via `Shape::stroke_path` with round caps/joins in the non-interactive host overlay above scene elements, below the click-selection outline and host menu so ink follows pan/zoom. Two-sample/very-short strokes remain exact endpoint straight segments and single points render nothing. The stored `style.streamline` stays unchanged; constant-width smoothing uses the fixed Hex-equivalent alpha. Pressure-sensitive/variable-width outlines, perfect-freehand-style outlines, smoothing tuning, and per-stroke style UI are deferred; the stored raw samples and style fields keep those additions renderer-only. Overlay output is omitted when there are no strokes and no displayable selection, preserving untouched empty-workspace output. No new NodeKinds or content capabilities are added.

**Drag bindings and precedence.** Extend the existing `input.bindings` config namespace with an optional `drag` gesture on each bindable button (`primary`, `secondary`, `middle`), accepting `draw` or `none`; click bindings remain unchanged. The existing config replacement rule extends to both gestures: when `input.bindings` is absent, built-in defaults apply (primary click select, primary drag draw; secondary/middle click and drag none); when present, the supplied map replaces all gesture defaults in full, omitted gestures/buttons mean `none`, and an explicit `drag` entry is needed to keep drawing while remapping clicks. Invalid sections (including unknown operations/buttons/keys) are still rejected wholesale with last accepted bindings retained. The same operation may be bound to multiple triggers.

- Default middle drag remains `none`, so native mouse middle-button pan is unchanged. Binding `middle.drag` to `draw` deliberately claims that drag for drawing before the native middle-pan fallback, disabling middle-drag pan while bound; setting it back to `none` (or removing `input.bindings`) restores pan. This resolves the middle-drag conflict by explicit configuration rather than silently ignoring the binding; middle click selection from the click scope remains independent.
- Precedence for unclaimed viewport drags: Rune controls that own drags keep them; host tool captures and active scripted tools keep their existing priority; otherwise a bound drag operation runs before the native middle-pan fallback (so only a bound middle-drag draw preempts pan); if no binding applies, existing behavior follows. A stationary primary hold remains hold-menu long-press, and mouse pointer kind only. Bindings are mouse-button drags; touch/pen input is not added.

**Explicitly deferred, not part of this implementation:** writing/loading stroke files; Excalidraw file-format import/export or compatibility; undo/redo stacks, clear/erase commands, redo; selecting/editing/moving/restyling/deleting existing strokes; variable-width/pressure/perfect-freehand rendering and constant-width smoothing tuning; tool modes, toolbar, style controls, laser, collaboration, PDF/image export. Finished strokes commit atomically so a later drawing-only undo/redo can treat one stroke as one entry and a canceled stroke as none, without changing input operations. Persistence should reuse the plain document records rather than the Excalidraw JSON schema.

## Alternatives considered

- **Adopt Excalidraw's variable-width perfect-freehand rendering now** — strongest case: closest visual fidelity and pressure response immediately. Rejected for the first increment because it needs a Rust port of the outline algorithm plus smoothing/pressure tuning and visualization work; constant-width polyline is usable sooner and Excalidraw itself now defaults to constant variability, while raw samples keep the door open.
- **Store only world points now and add style/pressure fields later** — strongest case: smallest first schema. Rejected because the user wants persistence-ready ownership now, and adding style/pressure later would require touching capture, storage, rendering, and serialization together; storing raw samples plus optional pressure/style fields is modest and avoids rework.
- **Store derived smoothed/outline geometry** — strongest case: fastest redraw. Rejected because derived geometry bakes in smoothing/style and cannot support later styling, pressure changes, or editing; Excalidraw derives it from raw samples for the same reason.
- **Copy Excalidraw's full element schema or JSON file format** — strongest case: possible future import/export parity. Rejected: most fields serve collaboration, ordering, other element types, or Excalidraw app state; adopting them now would add speculative state and false compatibility claims. A host document can later convert to/from Excalidraw in a separate scope.
- **Reserve middle drag for pan and reject `middle.drag` bindings** — strongest case: pan can never be lost by configuration. Rejected as the default recommendation because the user asked for middle bindability; explicit `middle.drag: "draw"` with clear precedence and default `none` preserves pan by default while honoring the binding.
- **Add a drawing/selection tool mode like Excalidraw** — strongest case: familiar whiteboard model and avoids gesture ambiguity. Rejected by the user's explicit gesture split: click selects, hold-move draws, no mode UI; Excalidraw's toolbar/tool selection UI is out of scope.
- **Content/script-owned drawing, strokes as nodes/new NodeKinds, persist now, or page-wide undo/redo/eraser now** — strongest cases: reuse content VMs/node lifecycle or deliver whiteboard editing immediately. Rejected for the same ownership/scope reasons as the earlier draft: drawing must work in the empty workspace, remain independent of content lifetime, avoid node-kind expansion, and stay session-only until a separate persistence/editing decision.
- **Implement undo/redo/clear/eraser with the first drawing increment** — strongest case: immediately recover or remove mistakes. Rejected because the user asked for basic drawing first and general undo/history/editing is deferred; atomic stroke commits provide the seam.

## Consequences

- **Benefit:** basic freehand drawing works without mounted content, remains independent of content reloads, and uses a plain host-owned record designed for later persistence and rendering upgrades without changing input routing. Excalidraw research confirms the key split between raw samples and derived rendering, plus gesture-level atomic commits.
- **Cost / trade-off:** strokes are constant-width smoothed ink with a fixed style, not Excalidraw-quality variable-width ink; no pressure smoothing, erasing, selection/editing, undo/redo, clear, persistence, or export yet. The document grows with strokes and raw samples in memory (no hard cap decided; limits/serialization belong with persistence). Config remapping that replaces `input.bindings` must list `drag` explicitly to retain drawing, and assigning middle drag to draw disables middle-drag pan while bound. Ink is a fixed host overlay rather than tree-ordered scene content.
- **Validation:** authoritative target `cargo fmt --all -- --check`, `cargo build -p hippocompass-host`, and `cargo test -p hippocompass-host` pass 191 tests (drawing tests included) with `git diff --check` clean; tests cover raw-sample append/dedup, finish vs cancel atomicity, style/field preservation, overlay draw order/non-interactivity/camera transform/empty-workspace omission, drag-binding defaults/replacement/middle-overrides-pan and pan restoration, active strokes across live binding changes, tool/scripted-tool/hold-menu precedence, mouse-only filtering, unchanged click selection/wheel/magnify, and constant-width smoothing (streamline endpoint anchors/jitter damping/micro-move dropping, midpoint quadratic world geometry, straight two-point segments, adaptive viewport-space flattening and Rune tolerance across zoom/length, round style/width/opacity, raw record immutability). Proof content and root `config.json` are unchanged; no files/persistence/editing/undo are implemented.
