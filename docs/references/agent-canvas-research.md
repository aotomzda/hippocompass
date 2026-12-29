# Agent canvas research: Hex Annotate, OpenCode v2.6.7, and Godot scene communication

Research notes gathered on 2026-12-29 to ground the `exp/opencode-canvas-studio` experiment (connecting a local OpenCode server with free Go-subscription models to an infinite-canvas PsychoScript mini-app workspace). Design decisions and implementation trade-offs live in [.agents/notes/proposed/architecture/2026-12-29-opencode-canvas-studio.md](../../.agents/notes/implemented/architecture/2026-12-29-opencode-canvas-studio.md).

## 1. Hex Annotate (`anomalyco/hex`)

Hex is Anomaly's local-first native voice dictation, screen capture, and annotation tool written in Rust. Its **Annotate** workflow bridges visual markups and coding agents such as OpenCode:

- **Markup tools:** combines freehand ink with geometric markup primitives (`P` Pen, `A` Arrow, `B` Box/Rect, `T` Text, `R` Redact, `C` Crop).
- **Capture package (`.hexannotation`):** directory package containing media assets (`recording.mp4`, `audio.wav`, `contact-sheet.png`, keyframes) plus `annotation.json` (`formatVersion: 1`) holding normalized vector strokes, geometric mark metadata, transcript segments with word timestamps, and cursor telemetry.
- **Agent handoff:** crops marked regions and bundles time-aligned context to send to a coding agent session.
- **Local OpenCode discovery:** discovers the running local OpenCode service through OpenCode's state file (`service.json`) over loopback rather than embedding model weights.

### Takeaways for Hippocompass

- Extend freehand ink with first-class world-space premade shapes (`Rect` with corner radius & optional `role_hint`, `Ellipse`, `Line`, `Arrow`, `Text`) and region selection.
- Persist shapes alongside strokes in `state/workspace.json` so sketches survive restarts and undo/redo cleanly.
- When turning a sketch into a live mini-app, archive the source strokes/shapes instead of permanently deleting them so the user can always restore the original sketch.

## 2. Local OpenCode v2.6.7 server and free Go-subscription models

Inspected against the running OpenCode `v2.6.7` instance on this machine (`opencode models`, `opencode api GET /openapi.json`, `opencode api GET /api/model`, and `/root/.local/state/opencode/service.json`):

### Service discovery and authentication

- **State file:** `$XDG_STATE_HOME/opencode/service.json` (default `~/.local/state/opencode/service.json`), containing `{ id, version, url, pid, password }`.
- **Loopback URL:** `http://127.0.0.1:<port>` (e.g. verified `http://127.0.0.1:49374`).
- **HTTP authentication:** HTTP Basic auth `Authorization: Basic base64("opencode:" + password)`. Bare requests and `Bearer` auth return `401 Unauthorized`.

### Verified free Go-subscription models (`providerID: "opencode-go"`)

Both models report `cost: { input: 0, output: 0, cache: { read: 0, write: 0 } }`, `status: "active"`, `enabled: true`, `context: 1_048_576`, `output: 131_072`, and `capabilities.tools: true`:

| Full ref | Variants | Input modalities | Output modalities |
| --- | --- | --- | --- |
| `opencode-go/beam-contributor` | `low`, `medium`, `high`, `xhigh`, `max` (`reasoningEffort`) | `["text"]` | `["text"]` |
| `opencode-go/iceman-contributor-free` | none | `["text"]` | `["text"]` |

**Key implication — text-only models:** Neither `beam-contributor` nor `iceman-contributor-free` accepts image inputs. Sending raster screenshots would either be rejected or dropped. Instead, a **text-native semantic sketch bundle** gives these models higher geometric precision than pixels:

- World bounding box of the selected sketch region and current viewport.
- Normalized shape list (`id`, `kind`, `x0/y0/x1/y1`, `label`, `role_hint`, colors).
- Inferred **spatial containment tree** (e.g. `Text("Save")` inside `Rect(role="button")` inside `Rect(role="panel")`).
- Inferred **arrow connections** between shapes and nearby live mini-app bounds (e.g. `app:timer -> shape:4`).
- Simplified freehand stroke polylines / compact SVG `<path>` strings.
- Nearby existing `WorkspaceApp` summaries (`id`, `title`, `bounds`, `groups`).

### Relevant OpenCode v2.6.7 HTTP / SSE / MCP routes

Verified against `GET /openapi.json` (`opencode HttpApi`, 174 paths):

| Purpose | Method & Path | Key details |
| --- | --- | --- |
| Create session | `POST /api/session` | Optional `id`, `title`, `model: { providerID, id, variant? }`, `location`, `permissions`. |
| Set model | `POST /api/session/{sessionID}/model` | `{ model: { providerID, id, variant? } }`. |
| Inject system guide | `PUT /api/experimental/session/{sessionID}/instructions/entries/{key}` | `{ value }` — attaches Hippocompass's `@rune/ui` + `@app/*` + playground workflow instructions. |
| Send prompt | `POST /api/session/{sessionID}/prompt` | `{ text, files?, ... }`. |
| Interrupt turn | `POST /api/session/{sessionID}/interrupt` | Stops active generation cleanly. |
| Permission reply | `POST /api/session/{sessionID}/permission/{requestID}/reply` | `{ decision, message? }`. |
| Live SSE stream | `GET /api/event` | Emits `server.connected`, `session.text.delta`, `session.tool.*`, `session.execution.*`, `permission.asked`, `session.idle`, etc. |
| Register remote MCP | `PUT /api/experimental/mcp/{server}` | `{ config: { type: "remote", url, headers?, codemode: true, protocol: "legacy" | "auto" | "2026-07-28" } }`. |
| Remove remote MCP | `DELETE /api/experimental/mcp/{server}` | Unregisters cleanly on host exit. |

Registering Hippocompass as a loopback remote MCP server (`http://127.0.0.1:<port>/mcp`, bearer-authenticated, `codemode: true`) lets OpenCode agents invoke Hippocompass's canvas and playground APIs natively without direct filesystem access to live app directories.

## 3. Godot inter-scene communication best practices

Synthesized from Godot's official Best Practices / Scene Organization / Singletons / Groups / Resources documentation:

| Pattern | Best used for | Direction / lifetime | Hippocompass analog |
| --- | --- | --- | --- |
| **Call down, signal up** | Parent/child nodes inside one reusable scene | Direct method down; signal up; no bubbling across unrelated ancestors | Within a single mini-app's subtree (`@app/nodes` + `@app/signals`) |
| **Event Bus (Signal Bus autoload)** | Decoupled pub/sub between distant, unrelated scenes | Global topic publish/subscribe; avoid turning the autoload into a state-dumping God Object | `@app/workspace.{publish,subscribe,unsubscribe,topics}` |
| **Shared Resources** | Named data containers shared by reference across independent scenes | Reactive state objects decoupled from the scene tree; easy to save/load | `@app/workspace.{getResource,setResource,watchResource,listResources}` (persisted JSON in `state/workspace.json`) |
| **Groups** | Category-wide broadcasts across arbitrary nodes | Scene-tree tag targeting (`call_group`) | Existing `Element.groups` + `pauseGroup`/`resumeGroup`/`wakeGroup`/`nodesInGroup` |

### Why this combination fits an infinite canvas of hibernating mini-apps

- Because `WorkspaceApp` mini-apps live independently on the infinite canvas and automatically pause or hibernate off-screen, direct cross-app JS references or deep signal bubbling would break whenever a neighbor unloads.
- **Event Bus** topics let producers stay agnostic of consumers, with optional `wakeOnEvent` to rehydrate hibernated subscribers only when relevant events fire.
- **Shared Resources** let unrelated mini-apps share durable JSON state (persisted in `state/workspace.json` under `sharedResources`) without building a monolithic central script or keeping every app awake.
- **Call down, signal up** (`@app/signals`) stays scoped strictly inside each mini-app's own subtree, preserving isolation and clean hot-reload/unmount cleanup.
