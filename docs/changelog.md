# Changelog

Forward-going changelog for Hippocompass. Entries record landed changes; completed milestone detail lives in [History](history.md) and rationale/alternatives live in `.agents/notes/`. Existing entries below are backfilled from actual git commits and dates in this repository.

## 2026-12-25

- **Rendering pipeline flowchart current-fact sync** (docs): updated [docs/reports/render-pipeline.html](reports/render-pipeline.html) to the landed node runtime, `@app/signals`, and proof card scene — 8 Elements under Content (2 scripted `card.js` node-VM roots with `renderCard` + 6 plain children), empty `render(view)`, per-VM Element export memo/errors, bounds/pause/groups/culling and signal drain/wake; removed pause/resume from deferred and added the proof card scene, node runtime, and node signals notes; no behavior change.

## 2026-12-24

- **Host-managed node signals, Stage 2** (host + tests + docs): added `@app/signals` for mounted content VMs and scripted-Element node VMs (never input hooks; hooks keep only `@app/camera`/`@app/config`) with plain-JSON runtime-only generation-tagged `declareSignal`, `connect`, `disconnect`, `emit`, and read-only `ports`/`connections`; scoped validation (content VM across owned visible Elements; node VM limited to its own Element subtree), destination rendering-VM handler resolution, and host-mediated FIFO queued delivery with bounded queue/per-boundary drain revalidated at host boundaries outside VM call frames (never during `render`/`view`). Signal delivery applies the uniform wake rule (foreground when visible and not manually held, background otherwise, manual holds and render-only pause preserved, render-culled Elements never invoke render), counts pending deliveries as node-VM work for background auto re-quiesce, and removes/drops declarations/connections/queued deliveries on Element removal and reload commit/rollback/unmount (removed Elements/content, old or candidate generations), with cleanup itself never emitting signals or waking paused nodes; Element/`NodeStateSnapshot` schemas, existing host signals (`config-changed`, `node-event`), `@rune/signal`, and groups-as-tags remain unchanged. Added host tests; proof/card-scene content is unchanged, the script-only signals helper stays dropped, and group VMs/connections remain deferred. Updated architecture, scripting, roadmap, `AGENTS.md`, and changelog docs. See [host-managed node signals](../.agents/notes/implemented/architecture/2026-12-24-host-managed-node-signals.md).
- **Fast harness aligned with proof card scene** (harness/docs): `scripts/dev/fast-content-check.py` now requires the `proof.copy.*` keys, validates both scripted card roots' wrapper/export paths and pre-order (8 `editor.node.*` wrappers with `js:node:<rootId>:element-<itemId>` export roots, or the original card's 4 when zoom culls the copy), checks both labels, card/spinner/press accent styles, and centered press text children, and drives independent original/copy press counts through press taps, live config reload, and live `card.js` node-VM source reload; reports 15/15 scenarios passed against the current host. Updated README fast-checks notes accordingly. See [proof card as Element-node scene tree](../.agents/notes/implemented/architecture/2026-12-24-proof-card-element-scene.md).
- **Proof card as an Element-node scene tree** (proof/docs): `scripts/proof/init.js` is now the main proof scene with a reusable `cardScene` descriptor and `attachCard` factory instancing two scripted card root `Element` nodes under `Content` (stored export `renderCard`, `script: "card.js"`) with content-supplied bounds, `proof-cards` plus per-card groups, card-root `pause: { mode: "full", timeoutMs: 0 }` for off-screen culling/freezing and visible auto-resume, per-root prop counts mirrored for hot state, and snapshot-based config sync; new `scripts/proof/card.js` is the card root node script that attaches its three plain child Elements (`renderSpinner`, `renderPress`, `renderLabel`), renders the root `render` plus the three child exports with the preserved `proof.*`/`proof.copy.*` keys, world pins, styling, roles, labels, and native spin loops, and keeps press→label plus root-count mirroring inside each card VM through node-scoped `@app/nodes.setElement`. Eight Elements and two node VMs total; independent counters, legacy missing-`copyPresses` hot state, live config propagation across logic-paused cards, and reload/error/unmount cleanup are preserved; no pause/sync UI is added and Stage 2 `@app/signals` remains unwired. No `crates/host/**`, host test, or fast-harness changes; stale proof assertions remain reported gaps. See [proof card as Element-node scene tree](../.agents/notes/implemented/architecture/2026-12-24-proof-card-element-scene.md).
- **Compose middle-button pan with wheel zoom and pan** (host + tests + docs): middle-button pan drag now tracks the previous cumulative pointer delta and applies only the incremental delta through the current zoom and camera center, so wheel zoom/pan during a held middle button composes instead of snapping or undoing the wheel change; the stored delta resets on begin/end/cancel and invalid deltas are ignored without corrupting it. Wheel `GesturePhase::Ended` persistence now uses the drag-aware frame flush, keeping `state/workspace-view.json` deferred until drag Up/cancellation flushes the final composed state. Added camera and input-gesture regression coverage for off-center wheel zoom during a held drag, drag+wheel+continued pan composition, wheel pan branches during a drag, and wheel-`Ended` persistence deferral; updated architecture, scripting, and changelog docs.
- **Host-managed node runtime, Stage 1** (host + docs): added per-scripted-Element host-managed PsychoScript node VMs (own heap/timers/signals/module state; `render(view, props)` plus optional `enter`/`ready`/`exit`; node-scoped `@app/camera`/`@app/config`/`@app/nodes`), Element state extensions through `@app/nodes` (`bounds`, `pause`, `groups`, and attach-only `script`, plus read-only derived `runtime` status), owner-scoped `pauseElement`/`resumeElement`/`wakeElement` and `pauseGroup`/`resumeGroup`/`wakeGroup`/`nodesInGroup`, host visibility/pause resolution with subtree inheritance, auto timeout/manual/group pause, render culling, frozen node-VM timers via virtual clock offsets, uniform wake/background re-quiesce, and generation-tagged node-VM reload/rollback/unmount cleanup; added host tests. Stage 2 host-managed `@app/signals` and signal-driven wake remain deferred; the card-scene proposal remains deferred and the script-only signals helper stays dropped; proof content is unchanged. Updated architecture, scripting, roadmap, and `AGENTS.md`.
- **Rendering pipeline flowchart refresh** (docs): replaced the verbose visual-note layout of [docs/reports/render-pipeline.html](reports/render-pipeline.html) with one complete end-to-end dark SVG flowchart (host / scripts / Rune lanes covering input, poll, reload transactions, view build, and Rune retained pipeline) plus compact quick-reference cards; cut prose; no behavior change.
- **Rendering pipeline explainer refresh** (docs): restyled [docs/reports/render-pipeline.html](reports/render-pipeline.html) as a dark visual-note walkthrough with expanded plain-language side explanations, corrected the proof-contract example to the Element-based proof (one content-owned Element under Content, empty healthy render(view)), and added the proof Element note to the source map; no behavior change.
- **Host tests drop proof-content assertions** (tests/docs): removed the two proof-content-only host tests (`content.rs::proof_visual_is_single_content_owned_element_node` and `tools.rs::proof_mount_has_host_and_proof_keys_without_script_menu_workaround`), re-pointed proof-dependent host-behavior tests to test-owned synthetic `probe.*` fixtures under `crates/host/tests/fixtures/` loaded with `include_str!`, and renamed synthetic config fixture keys from `proof` to `probe`; `scripts/proof/**`, `scripts/dev/fast-content-check.py`, and `crates/host/src/**` are unchanged; README host test count updated to 121.
- **Duplicate proof card with independent press count** (proof/docs): `scripts/proof/init.js` now renders a second identically styled card below the original inside `proof.world` with distinct `proof.copy.*` keys, props `{label, accent, spinSeconds, presses, copyPresses}`, independent press counters that both survive hot reload (a legacy `{ presses }` state preserves the original count and starts the copy at 0), and config changes that update both cards without reload; updated scripting docs and README. See [duplicate proof card](../.agents/notes/implemented/feature/2026-12-24-duplicate-proof-card.md).
- **Rendering pipeline explainer** (docs): added a static, JS-free single-page HTML walkthrough of the implemented host/Rune rendering pipeline at [docs/reports/render-pipeline.html](reports/render-pipeline.html), linked from [docs/index.md](index.md); no behavior change.
- **Proof visual as content-owned Element node** (proof/tests/docs): `scripts/proof/init.js` now requires `@app/nodes` and attaches one content-owned `Element` under the `Content` node in `enter()` with export `renderProof(view, props)` and props `{label, accent, spinSeconds, presses}`; `render(view)` returns an empty healthy `@rune/ui` root, press/config updates go through `setElement`, and `proof.*` keys/geometry/roles/labels/native spin loop are preserved; updated content/tools tests, the fast harness, scripting docs, and README. See [proof visual as content-owned Element node](../.agents/notes/implemented/architecture/2026-12-24-proof-visual-element-node.md).
- **Generic Element scene node** (host + docs): added one generic content-owned `Element` node kind (seventh `NodeKind`, state `{ownerContent, export, props}`, no host inspection of Rune `El`), content-only `@app/nodes` `attachElement`/`setElement`/`removeElement` ops, tree-order world-space memoized export rendering, `node-event` lifecycle, and generation-tagged reload/rollback/unmount cleanup; updated architecture, scripting, roadmap, `AGENTS.md`, and README. See [generic Element scene node](../.agents/notes/implemented/architecture/2026-12-24-generic-element-node.md).
- **Repository knowledge structure migration** (docs/knowledge only): concise root `AGENTS.md`, `docs/AGENTS.md` current-fact rules, folded/removed target-design docs, trimmed README/promotion/roadmap, completed checklists moved to [History](history.md), forward [Changelog](changelog.md) created, and implemented decision notes added under `.agents/notes/implemented/` including [knowledge structure](../.agents/notes/implemented/process/2026-12-24-knowledge-structure.md).

## Backfilled history (from git commits)

### 2026-12-23

- `2311af3` — tools: add host input/tool layer, native tools, and hold-left menu
- `66ab2ea` — tools: keep menu presses local and arm hold-menu only while active
- `37ab60b` — 2B: add scripted node/tool capabilities and controller event dispatch
- `3f6ca00` — 2B: add generation transactions for reload safety
- `c824537` — docs: update project documentation for Milestone 2
- `aa23b0a` — docs: fix M2 documentation review findings

### 2026-12-22

- `a6b9ff7` — Build minimal Rune host shell with camera, background, and grid
- `b762b0f` — Fix wheel modifier classification and coalesce camera persistence
- `2b425e2` — Add mounted proof content, hot reload, config, and lifecycle
- `0407118` — Fix error card placement, idle config wake, and reload lifecycle
- `f314973` — Use render_fn status for error cards and reconcile reloads first
- `c5e7410` — Document M1 thin Rune host architecture and contracts
- `17b63af` — Clarify silent fallback for missing view state
- `78b3033` — Add per-user dev desktop launcher and installer
- `6144258` — Fix dev launcher Exec escaping and proof-default docs
- `a725603` — Refactor viewport and camera boundaries
- `63acf9f` — Add default invisible workspace controller for wheel input
- `66861e3` — Fix workspace wheel fallback double application
- `80bec97` — Use symmetric exponential wheel zoom factor
- `8e9d822` — Add trace-driven wheel zoom fix audit report
- `67fd14a` — Correct audit report for background Cargo jobs and test failure
- `086f45e` — Clarify audit report trace reconciliation and rounding
- `319c279` — docs: add implementation promotion model and trim workflow duplication
- `6420458` — scripts: add isolated fast content check harness
- `55bccc0` — host: load workspace controller from disk with live reload
- `dc5adb1` — scripts: add controller fast checks and document disk controller reload
- `2d81cd4` — Promote native wheel policy and retire workspace controller
- `65a68be` — host: add direct input hooks before native wheel default
- `5c42e03` — host: fix hook id ownership on failed reload and extend wheel envelope
- `c15f753` — docs+harness: update fast checks and docs for native wheel and input hooks
- `8176fbf` — host: pan only on middle mouse button drag
- `4503784` — docs+harness: cover native middle-button pan drag
- `d8e5001` — proof: add workspace left-button hold placeholder menu
- `76f2ea4` — proof: center hold surface, preserve button click slop, clear stale suppression
- `e8dd1fd` — docs: add RootScene/node tree and input/tool target design
- `bba5487` — docs: trim trailing blank line in design index
- `027b997` — scene: add RootScene node tree and content node migration

### 2026-12-21

- `ed5cec6` — Initial commit
