# Stage 3 ZUI rebasing and navigation research

Research notes for the remaining scope in [Stage 3 camera rebasing and ZUI navigation safeguards](../../.agents/notes/proposed/architecture/2026-12-31-stage3-camera-rebasing-and-zui-navigation.md). This is a reference document (not a current-behavior spec): Stage 1/2 are already landed; Stage 3 is not.

## Current Hippocompass baseline (landed)

- `Camera` / `ViewTransform` use `f64` log-zoom and camera-relative projection into `f32` UI coordinates (`src/camera.blood`, `src/viewport.blood`), with zoom range `[1e-6, 1e6]`.
- Ink uses multi-scale octave/pyramid tiling and f64 spatial indexing; pen width mode is togglable (`World` / `Screen` capture).
- The remaining gap is *mathematically unbounded* nested depth and navigation safety. A single-frame world coordinate system still accumulates precision/error as pan/zoom depth grows, and there is no camera-anchor rebasing or desert-fog navigation aids.

## 1. Camera-relative projection (already used; confirms the pattern)

Pad++ identified the core precision trap: transform `zoom * (xobject - xview)` rather than `(xobject * zoom) - (xview * zoom)`, because the latter overflows/loses precision as `xview * zoom` grows. Pad++ also split view and object transform stacks so the subtraction happens before scaling, and noted the alternative of higher-precision arithmetic (slower / not always available).

- Bederson & Meyer, *Implementing a Zooming User Interface: Experience Building Pad++*, SPE 1998. https://www.cs.umd.edu/projects/hcil/jazz/learn/papers/spe-98-padimplementation.pdf

Implication: Hippocompass' existing f64 camera-relative projection is the right Stage 1/2 foundation; Stage 3 addresses the remaining case where even "world minus camera center" becomes large inside a very deep or very distant local frame.

## 2. Nested local coordinate frames / anchor rebasing

### Piccolo2D / Jazz model (scene graph of local transforms)

Piccolo2D/Jazz represent zoom/pan as transforms in a scene graph:

- `PNode` has a local affine transform; bounds are local, full bounds are in parent coordinates.
- `PCamera` is a node with an extra view transform and layers; camera children are "sticky" (not affected by view transform). Internal cameras act as portals/lenses.
- Coordinate conversion walks local/global/canvas systems (`localToGlobal`, `globalToLocal`, `cameraToLocal`, etc.). `PCamera` maps canvas/screen coordinates through the camera into a target node's local coordinates.

Sources:
- Piccolo2D patterns: https://piccolo2d.org/learn/patterns.html
- Piccolo2D `PCamera` API: https://piccolo2d.github.io/doc/piccolo2d.java/release-3.0/core/org/piccolo2d/PCamera.html
- Jazz `ZCamera.cameraToLocal` / internal camera portals: https://piccolo2d.github.io/doc/jazz/release-0.6/apidocs/edu/umd/cs/jazz/ZCamera.html

Implication: a camera can be modeled as "look at this node/layer through this transform" rather than as one global pan/zoom over a flat world.

### ExplainerKit `referenceFrame` / `rebaseCamera` (modern explicit rebasing)

ExplainerKit models nested similarity frames (translation + uniform scale + rotation, no skew/reflection):

- A child maps to parent as `origin + unit * rotate(localPoint)`.
- Conversion walks up to the least common ancestor, then down to the target; it does **not** flatten through a global root coordinate.
- `frameView(camera,{width,height})` projects/unprojects screen points. `rebaseCamera(camera, targetFrame)` converts pose into another frame while preserving the physical view.
- Limits are explicit (max frames/depth, finite bounds, ratio/coordinate bounds) and rejected with errors (e.g. precision limit).

Source: https://explainerkit.github.io/docs/modules/deep-zoom.html

Implication: this is close to the proposal's "anchor the camera to a frame" idea. A practical API shape for Hippocompass would be camera pose `{anchor/frame, local_center, local_zoom}` plus `rebase_camera(target_frame)` that preserves the on-screen anchor point.

### "Telescoping" / frame-reset implementations (true deep-zoom hack)

Several implementations avoid float overflow by resetting local zoom and changing the active frame:

- **Labyrinth-canvas (Swift/Metal):** linked list of nested `Frame`s; when zoom passes a threshold, create/enter a child (or parent) frame, reset zoom to ~1.0, and solve pan so the finger/world anchor stays fixed. Strokes store coordinates local to their frame ("Local Realism"); renderer composes parent/active/child frames with relative transforms. The key invariant is "numbers stay small (roughly 0.5..1000) in the active frame".
  https://github.com/LiquidInfinity/Labyrinth-canvas
- **Khoraz / SpatialGraph:** resolves nodes through parent rectangles (no single global magnification); `createCameraFrame` keeps local `camZoom`; `rebaseZoom` preserves world point under pointer when changing scale.
  https://github.com/pynshai-nongsiej/khoraz-infinite-spatial-workspace

Implication: the telescoping reset gives mathematically unbounded depth on f32/f64 renderers, but requires strict anchor-locking during transitions and a frame graph. For Hippocompass, a milder version is: keep f64 math, but store camera as anchored local pose and rebase before values become extreme.

### Design constraints for Stage 3

- **Anchor invariant:** rebasing must preserve the world point under cursor / gesture centroid (`zoomAt`/pinch anchor solve). This is the same invariant used by normal zoom-at-cursor.
- **No global flattening:** convert source->LCA->target, not source->global->target.
- **Bounded local values:** keep `local_zoom` in a bounded band (proposal: ~[0.25,4.0], rebase when crossing); keep local coordinates small.
- **Stable IDs / persistence:** anchored camera needs a stable frame/anchor node id in persisted workspace-view state and a migration path from center+zoom.
- **Hysteresis:** rebase thresholds need hysteresis or one-way crossing rules to avoid oscillation at boundaries.

## 3. Desert fog and ZUI navigation safeguards

### Desert fog (Jul & Furnas)

"Desert fog" is a ZUI view with no information to base navigation on. Causes include empty homogeneous space and objects that are invisible outside min/max render scales. Their remedies: provide multiscale residue (cues visible across scales) and structure cues so only a small amount is shown per view; critical zones mark regions guaranteed to contain interesting views.

- Jul & Furnas, *Critical Zones in Desert Fog: Aids to Multiscale Navigation*, UIST 1998. https://dl.acm.org/doi/10.1145/288392.288578
- Jul & Furnas, CHI 98 workshop paper (desert fog/navigation problems taxonomy): https://doi.org/10.1145/286498.286527

### Navigation aids relevant to the proposal

- **Zoom-to-fit / jump-to-parent / home:** direct recovery actions when lost (also standard in minimap/overview designs).
- **Breadcrumbs / hierarchy tree:** show "where am I" and allow jumping to parent/sibling scopes. Pook et al. propose context+history layers and a hierarchy tree for ZUIs.
  https://doi.org/10.1145/345513.345323
- **Overview+detail / landmarks:** overviews help orientation, but add effort; semantic landmarks/anchors can reduce desert fog. Overviews are not a substitute for good local cues.
  Cockburn, Karlson & Bederson review: https://www.microsoft.com/en-us/research/wp-content/uploads/2008/01/cockburn-ComputingSurveys09.pdf
  Hornbaek et al., overview vs no-overview: http://www.kasperhornbaek.dk/papers/TOCHI2002_ZUI.pdf
- **Anchor-based zoom / landmarks across scale:** LostInZoom proposes highlighting salient anchors during zoom transitions to mitigate disorientation.
  Touya et al., 2021: https://doi.org/10.5194/ica-proc-4-107-2021
  Disorientation model in pan-scalar maps: https://www.mdpi.com/2220-9964/12/2/62

### Practical safeguards for Hippocompass

- Always provide a recovery command path: `zoom to fit content`, `zoom to selection`, `jump to parent/frame`, `reset/home`.
- Keep a small frame/scale breadcrumb when inside nested frames (frame name + zoom percent), opt-in/non-intrusive.
- Preserve visible landmarks at far zoom-out (semantic summary/proxy already planned by LOD) so empty space is distinguishable from "content exists but is below detail threshold".
- Avoid destructive zoom constraints that trap users, but clamp/pivot around meaningful extents and expose current scale.
- Make zoom-at-cursor/pinch-anchor stable across rebase boundaries (no visual jump).

## 4. Suggested implementation slices (if/when approved)

1. **Pose model:** extend persisted view state from `{center, zoom}` to anchor-capable pose (`anchor_node_id` optional, local center/zoom, fallback to world frame). Add migration.
2. **Rebase math:** pure functions to convert camera pose between parent/child frames while preserving screen anchor point; bounded `local_zoom` with hysteresis.
3. **Frame selection:** define which scene nodes can be coordinate frames (initially none except world root; later containers/groups).
4. **Navigation commands:** zoom-to-fit, jump-to-parent/root, optional breadcrumb overlay.
5. **Tests:** rebasing round-trip, anchor preservation, hysteresis (no oscillation), deep zoom in/out, persistence migration/restore.

## Sources

- Bederson, Meyer. *Implementing a Zooming User Interface: Experience Building Pad++*. https://www.cs.umd.edu/projects/hcil/jazz/learn/papers/spe-98-padimplementation.pdf
- Bederson, Meyer, Good. *Jazz: An Extensible Zoomable User Interface Graphics Toolkit in Java*. https://www.cs.umd.edu/hcil/trs/2003-01/2003-01.pdf
- Piccolo2D patterns / coordinate systems / cameras. https://piccolo2d.org/learn/patterns.html
- Jazz `ZCamera` API. https://piccolo2d.github.io/doc/jazz/release-0.6/apidocs/edu/umd/cs/jazz/ZCamera.html
- ExplainerKit deep zoom / frame rebasing. https://explainerkit.github.io/docs/modules/deep-zoom.html
- LiquidInfinity Labyrinth-canvas (telescoping frames). https://github.com/LiquidInfinity/Labyrinth-canvas
- Khoraz SpatialGraph (local coordinates/rebasing). https://github.com/pynshai-nongsiej/khoraz-infinite-spatial-workspace
- Jul, Furnas. *Critical Zones in Desert Fog*. https://dl.acm.org/doi/10.1145/288392.288578
- Pook, Lecolinet, Vaysseix, Barillot. *Context and interaction in Zoomable User Interfaces*. https://doi.org/10.1145/345513.345323
- Cockburn, Karlson, Bederson. *A Review of Overview+Detail, Zooming, and Focus+Context Interfaces*. https://www.microsoft.com/en-us/research/wp-content/uploads/2008/01/cockburn-ComputingSurveys09.pdf
- Hornbaek, Bederson, Plaisant. *Navigation Patterns and Usability of Zoomable User Interfaces With and Without an Overview*. http://www.kasperhornbaek.dk/papers/TOCHI2002_ZUI.pdf
- Touya et al. *Please, Help Me! I Am Lost in Zoom*. https://doi.org/10.5194/ica-proc-4-107-2021
- Mackaness et al. *Where Am I Now? Modelling Disorientation in Pan-Scalar Maps*. https://www.mdpi.com/2220-9964/12/2/62
- JP Casabianca. *Infinite Canvas UX Without Losing Place*. https://jpcasabianca.com/journal/infinite-canvas-ux-orientation/
- `packages/overlay/src/canvas/space.ts` (frame/world/screen coordinate model example). https://github.com/0xnyn/airship/blob/50bbb2ce/packages/overlay/src/canvas/space.ts
