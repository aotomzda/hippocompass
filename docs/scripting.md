# Scripting and host boundary (Milestone 1)

## Host/script boundary

- The native host owns the runtime viewport surface geometry (`Viewport`), the camera service/controller and native input, background, adaptive grid, view-state persistence, generic config loading/watching, source polling, logging, the native default wheel policy (`input::apply_wheel_default`), the optional direct input hook pipeline, and the optional mounted content runtime. The viewport owns surface size; the view/world own layers and content; the camera service contributes only the canonical `ViewTransform` (world<->viewport and exact inverse) and editor commands. The host is thin and generic: it does not interpret config keys or hardcode proof content; the default wheel policy is native Rust (promoted from the retired controller), not script-owned.
- Mounted content is one PsychoScript VM in `World` that owns its rendered world-space UI and app behavior, using `@rune/ui` plus the host modules granted to it. It exposes `render(view)`; the host renders that surface inside the clipped viewport in the host-owned `editor.content` layer above the grid, placed with the canonical view layer transform.
- Optional direct input hooks are opt-in. `Paths.hooks == None` (the default) mounts no hook units, creates no hook VM, and never scans the filesystem for hooks. With an explicit hooks root, immediate subdirectories are hook units; each unit is a separate invisible PsychoScript VM (`ScriptOptions::with_ui(false)`, never in `World`, never adds a layer/element), gets only `@app/camera` and `@app/config` (`@app/input` retired), has no host render/lifecycle/hot-state contract or error card, and exposes `handleInput(event)` to intercept raw input points before the native default.
- Host/CLI mounting is always explicit for both script kinds: `--tool DIR`/`--tool=DIR` or `HIPPOCOMPASS_TOOL=DIR` selects a content tool directory; `--hooks DIR`/`--hooks=DIR` or `HIPPOCOMPASS_HOOKS=DIR` selects an input hooks root. Explicit CLI values take precedence over the environment; empty env values are ignored. The host loads no tool and no hooks root by default. (The opt-in developer desktop wrapper `packaging/hippocompass-dev-launch` is the exception: it adds `--tool <repo>/scripts/proof` when that entry exists unless a `--tool` argument or non-empty `HIPPOCOMPASS_TOOL` is provided; see README.) Host helpers `State::mount_content(dir)`, `unmount_content()`, and `shutdown()` provide content lifecycle programmatically.
- A tool directory's entry is `init.js` (with Rune's `init.ts`, `init.tsx`, `init.jsx` fallbacks). The host loads a source snapshot recursively from the directory: `.js`, `.jsx`, `.ts`, `.tsx` (excluding `.d.ts`), and `.json` files. Local `require` of snapshot modules/JSON works. Keep live config files outside the tool directory so config edits do not also change the script source snapshot. Hook units use the same recursive snapshot rules under their unit directory, and `hook.json` is part of that snapshot; keep live config files outside hook unit directories too.
- Scripts get Rune's built-in UI/timer/console environment and only the host-provided modules currently registered. Mounted content units get `@app/camera` and `@app/config` and never receive raw input. Hook units get only `@app/camera` and `@app/config`, with UI nodes disabled (`with_ui(false)`), and `@app/input` is retired and never registered. No filesystem, network, process, or OpenCode host capability is granted in M1.

Script-owned behavior uses PsychoScript as the default live implementation tier; deliberate promotion to native Rust and retirement of the replaced script are described in [promotion.md](promotion.md). That model has been **applied to the workspace wheel policy** (2026-12-22): the native default is the single authoritative implementation, the retired controller is archived non-live at `scripts/archive/workspace-controller/` (never loaded, mounted, embedded, polled, watched, or used as a fallback), and no duplicate live implementation or native fallback remains. Optional direct input hooks are explicit opt-in extensions, not a duplicate default policy.

## Native wheel default

Wheel policy is native Rust in `crates/host/src/input.rs`:

- `WHEEL_ZOOM_POINTS_PER_UNIT = 200`, `WHEEL_ZOOM_FACTOR_MIN = 0.05`, `WHEEL_ZOOM_FACTOR_MAX = 20.0`.
- `wheel_zoom_factor(dy)`: `exp(dy / 200)` clamped to `0.05..20`; non-finite or zero deltas produce `1.0` (no change). The symmetric exponential mapping makes equal opposite deltas reciprocal, so repeated scroll up/down cancels instead of drifting.
- `apply_wheel_default(camera, event)`: ignore `cancelled` and zero-delta events; sanitize non-finite numbers to zero; pan via `camera.pan_by_screen_delta(dx, dy)` for touch/precise scroll, Shift/Alt held, or horizontal-dominant deltas (`|dx| > |dy|`); otherwise zoom at the cursor via `camera.zoom_at_screen([x, y], factor)`, skipping `factor == 1`. Positive `dy` zooms in and negative zooms out; Ctrl/Cmd plain vertical wheel follows the same zoom branch. The camera service still clamps zoom to `0.1..=8.0` and owns anchor/state/persistence.
- `InputPipeline::dispatch_wheel` (`input_hooks.rs`) runs active direct hooks first and calls `apply_wheel_default` once when no hook consumes the event, with the whole dispatch wrapped in `camera.with_continuous_input`. `view::on_wheel` calls `state.input.dispatch_wheel(&state.camera, &event)`, requests `tx.instant()` on camera change, and calls `camera.flush()` on `GesturePhase::Ended`.
- No script VM, source directory, disk load, controller lifecycle, or duplicate fallback is involved in the native default.

## Native input gestures

- Native mouse middle-button hold-drag pans the camera: the viewport opts into `PointerButton::Middle`; the handler requires `tx.button() == PointerButton::Middle`, `!drag.touch()`, and `drag.pointer_kind() == PointerKind::Mouse`; press captures the start center, movement pans, and release ends the drag and flushes pending view persistence. Middle click without movement is a no-op; Rune holds pointer capture across leave/cancel, and cancel/Escape restores and persists the start center. Primary drags are reserved for content/interaction; right/secondary and other mouse buttons, and touch/stylus/pen drags, do not pan.
- Pinch magnify (host-side, `1 + delta` at the pointer) and wheel input through the native default or direct hooks are likewise host-side native behaviors, not new script APIs. Scripts only see the existing `@app/camera` commands; mounted content never receives raw input and input hooks receive only wheel `handleInput(event)`.

## Direct input hooks

### Root, units, and manifest

- Opt-in root: `--hooks DIR`/`--hooks=DIR` or `HIPPOCOMPASS_HOOKS=DIR` (explicit CLI wins over env; empty env values ignored). Default `Paths.hooks = None` means zero hook units, zero hook VMs, and no hooks-root directory scan (`poll_sources` is a no-op false). No default hooks directory exists.
- The hooks root's immediate subdirectories are hook units (directories sorted lexicographically by name). A unit directory contains `hook.json` and its script sources (recursive snapshot rules: `.js`/`.jsx`/`.ts`/`.tsx` excluding `.d.ts`, plus `.json`; `hook.json` is included in the snapshot). `hook.json` manifest:
  - `schema_version`: numeric `1` (strings, booleans, and other numeric values rejected);
  - `id`: non-empty string;
  - `priority`: signed integer (booleans, floats, strings, non-numbers rejected);
  - `points`: non-empty array of unique strings currently limited to supported points (`"wheel"` only).
- Invalid/missing manifests are logged once per distinct path/error. New invalid directories are skipped; an already-mounted unit keeps its last-good manifest, VM, and state and remains untouched until its manifest becomes valid again. Duplicate ids across directories are deterministic: an already-mounted unit keeps its current id against newly appearing duplicates; an existing unit whose updated manifest collides keeps its last-good manifest; new directories claim free ids in lexicographic directory-name order; later duplicates are skipped and logged once. An existing unit's id change is committed (releasing the old id and claiming the new one) only after its manifest/reload succeeds; failed reloads or source-read errors keep the old id claimed and the old VM/manifest/state live, preventing a duplicate live id in the same or a later scan.
- An unreadable or missing hooks root logs `hippocompass-host: could not read input hooks directory <root>: <error>` once per distinct message and keeps any old units live; a later readable root rescans. When the root is readable, vanished unit directories are dropped (and their VMs disposed); new valid directories mount. Removing a unit makes wheel input fall through to remaining hooks/native default.

### Runtime and capabilities

- One `Script` per unit named `input-hook:<id>`: `Script::with_options(name, sources, options)` with `ScriptOptions::new().with_ui(false)`. Setup registers only `@app/camera` and `@app/config`; `@app/input` is retired and never registered. Hook units are never in `World`, never render a layer or element, have no host render/lifecycle/hot-state calls or error card, and cannot require UI or ambient OS/fs/net/process APIs.
- Export `handleInput(event)`. A missing export is logged (`hippocompass-host: input hook <id> is missing handleInput export in <dir>`) and the unit is non-dispatchable until a distinct source change adds it. An initial compile/start failure logs `hippocompass-host: input hook <id> failed to start from <dir>: <summary>`, leaves the unit not live, and a later valid source change can recover live. Handler presence is checked without entering the VM; `Script::poll(now, tx)` handles due tasks/timers (frame clock from `State::poll`, 200 ms wake), and idle unchanged polls never enter a hook VM.
- Hook scripts may subscribe to `@app/config.changed`. The host fires valid config changes into hook scripts with a listener; `Script::fire` skips VM entry when nothing listens.

### `handleInput` envelope

Invoked synchronously once per raw ordered input event (currently `wheel`) when the unit is live, dispatchable, and its manifest includes the point. One fresh envelope is built per event when at least one active hook exists; `context` is an immutable snapshot captured before the hook chain runs (later hooks see the same context even if an earlier hook mutated the camera):

- `schema`: `1`;
- `point`: `"wheel"` (current point name);
- `sequence`: monotonic integer shared across points/reloads; starts at 0 and the first raw event emits 1 (assigned even when no hook is active);
- `time_ms`: non-decreasing event time in milliseconds: `event.time * 1000` when finite and non-negative, else the host frame clock in ms; clamped so it never decreases;
- `event`: raw wheel fields:
  - `kind: "wheel"`, viewport-local `x`, `y`, `dx`, `dy` (finite JSON numbers, non-finite sanitized to 0);
  - `mods: { shift, alt, ctrl, cmd, logo }` booleans;
  - `touch`, `precise`, `notch`, `page`, `cancelled`, `momentum` booleans;
  - `ticks`, `ticks_x`, `unrouted_dy`: finite number or `null` (non-finite optional values become `null`);
  - `phase`: `"began" | "moved" | "ended"`;
- `context`: immutable snapshot with `viewport: { width, height }`, `camera: { centerX, centerY, zoom }`, and `visibleWorld: { x, y, w, h }`.

### Ordering, results, and native default handoff

- Active hooks are those that are live, dispatchable, and whose manifest includes the point; they run in ascending numeric `priority`, then lexicographic `id`.
- If no active hook exists, the native default policy runs once.
- Result interpretation of `handleInput(event)`:
  - handled/truthy: `true`, non-zero integer/number (finite), non-empty string, lists (including empty list), and maps/objects with no `handled` field or with `handled: true`; `{ handled: true }` stops the chain and skips the native default;
  - pass-through/falsy: `null`/`undefined` (`Nil`), `false`, `0`/`0.0`, empty string, and `{ handled: false }`; the next hook runs;
  - malformed/invalid result: `{ handled: <non-boolean> }`, a non-finite number, or binary data is treated as an error (event consumed, no native default, no later hooks).
- The first handled result stops the hook chain and skips the native default. When every active hook passes through (including when there are no hooks), the native default runs exactly once. Truthy handled results do not automatically mutate the camera; hooks mutate `@app/camera` directly when desired.
- Host wraps the hook chain plus native default in `camera.with_continuous_input`, so `@app/camera` commands issued inside `handleInput` defer persistence into the coalesced pending flag and flush at frame/wheel `Ended` (or explicit flush). There is no rollback or transaction: camera mutations made before an error remain.

### Error rule and rate limiting

- A hook query throw, timeout (Rune's per-entry CPU/watchdog slice), or invalid result stops the hook chain, consumes the event, never runs the native default on top, and never calls later hooks. The hook remains usable on later events.
- The host logs one diagnostic per hook at most once per 1000 ms of event time: `hippocompass-host: input hook <id> handleInput error on <point> event <sequence>: <reason>; event consumed`, appending any count of suppressed earlier errors. Rune's duplicate per-query error line is suppressed so repeated failures do not flood logs.

### Source polling and live reload

- `State::poll` calls `InputPipeline::poll_sources()` once per frame; with `Paths.hooks == None` it is a no-op false and never touches the filesystem.
- For an existing unit, the host reads the manifest and `Sources::from_dir(dir)`. A distinct source snapshot attempts `Script::reload`: the attempted snapshot is recorded before reloading so a failed snapshot is not retried until a distinct edit. A successful reload swaps the VM, updates the manifest, clears live error/disabled state, refreshes handler presence, and resets module state unless the script uses Rune's `saveHotState`/`loadHotState` exports (the host does not call `enter`/`ready`/`exit` for hook units). A failed compile/swap logs `hippocompass-host: input hook <id> reload failed for <dir>: <summary>` and keeps the last-good VM, manifest, and state live; failed reloads do not commit a pending id change. A distinct fix recovers live. A successful reload whose script lacks `handleInput` marks the unit non-dispatchable and logs the missing-export diagnostic; a later distinct source change can recover.
- Idle unchanged polls never enter a hook VM or log repeatedly; only due hook tasks/timers are polled via `Script::poll`.

### Current limits

- Only the `wheel` input point is implemented (`SUPPORTED_INPUT_POINTS = ["wheel"]`); manifests with other points are rejected. The dispatch pipeline (event stamping, generic point dispatch, envelope/context, priority/id ordering, native-default handoff) is generic so future input points can extend it, but no other input points are wired yet.

## Proof contract (`scripts/proof/init.js`)

The proof content requires `@rune/ui`, `@app/camera`, and `@app/config`, and exports `render`, optional lifecycle hooks `enter`/`ready`/`exit`, hot-state hooks `saveHotState`/`loadHotState`, and test/helper queries `cameraInfo()` (returns `camera.get()`) and `configInfo()` (returns `config.get()`).

World-space rendered keys (all positioned in world coordinates under the host camera transform):

- `proof.world`: `1 x 1` root wrapper.
- `proof.card`: `340 x 132` card at world pin `(-170, -48)`, radius 16, dark fill `#0f172a`, border in the configured accent.
- `proof.spinner`: `56 x 56` accent tile at world pin `(-132, 10)` with Rune's native `loop: "spin:" + spinSeconds` animation (no script timer).
- `proof.press`: `140 x 56` accent button at world pin `(-48, 10)`, role `button`, label `"Press proof"`, centered text `"Press"`. `onPress` increments script-state `presses`.
- `proof.label`: text at world pin `(-132, -30)`, width 280, showing `"${label} · presses ${presses}"`.

Config usage inside the proof:

- Reads `config.get()` and sanitizes with defaults `label = "Hippocompass"`, `accent = "#4ade80"`, `spinSeconds = 4`.
- `proof.label` must be a non-empty string; it is truncated to 80 characters.
- `proof.accent` must be a 7- or 9-character hex color (`#RRGGBB` or `#RRGGBBAA`).
- `proof.spinSeconds` must be a finite positive number; it is clamped to `0.25..=60`.
- Subscribes with `config.changed.Connect((next) => { settings = sanitize(next); })` and also re-reads `config.get()` during `render`. A valid config change updates label, accent (spinner, card border, press button), and spin period without a script reload, preserving the press count.

Lifecycle and hot state in the proof:

- `enter()` logs `proof:enter`, `ready()` logs `proof:ready`, `exit()` logs `proof:exit`.
- `saveHotState()` returns `{ presses }`; `loadHotState(saved)` restores `presses` only when `saved.presses` is a finite number `>= 0` (floored). On reload the press count survives; on fresh mount it starts at 0. Explicit unmount/shutdown logs `proof:exit` once.

## Implemented lifecycle subset

The host uses `Script::with_options("content", sources, options)` for mounted content and does **not** use `ScriptOptions::start`. `ScriptOptions::setup` runs on every VM boot (initial load and every reload) and only registers host modules, signals, and synchronous host functions; it never runs user lifecycle code or schedules timers.

Optional hook units use the same construct/top-level and per-frame `Script::poll` path with `Script::with_options("input-hook:<id>", sources, options)` and `with_ui(false)`, and are source-polled/hot-reloaded live: a successful reload swaps the VM/manifest and resets module state unless Rune `saveHotState`/`loadHotState` is used; a failed reload keeps the last-good VM/manifest/state live without retrying until a distinct edit. They have **no** host render, `enter`/`ready`/`exit`, hot-state contract, or error card; their VMs drop with `State`, and `State::shutdown` does not invoke hook lifecycle hooks. The numbered lifecycle rules below apply to mounted content units.

1. **Construct/top-level:** the entry module is compiled and its top-level code runs.
   - On success, the host synchronously invokes optional zero-argument `enter` then `ready` via `Script::query`, in that order.
   - On compile/start failure, the unit still exists in an error state and renders Rune's error card; `enter`/`ready` do not run. Fixing the source later triggers a reload that recovers.
   - Missing optional hook: `ErrorKind::Missing` is a quiet no-op (not recorded as a host or script error). Other hook errors are logged in the host log buffer without panicking.
2. **Hot reload (host source polling):** instead of `Script::watch`, the host polls `Sources::from_dir(source_dir)` on each `State::poll` and compares the full snapshot with the last attempted snapshot. A real window also receives a 200 ms periodic wake (`content::WATCH_INTERVAL` via `Tx::wake_after`); headless runs drive frames directly.
   - On a distinct changed snapshot, `Script::reload` attempts compile + VM swap. Rune calls the old VM's optional `saveHotState()`, loads the new module top-level, restores via optional `loadHotState(saved)`, then disposes the old VM.
   - After a successful reload, the host reruns optional `enter` then `ready`. `exit` is **not** called on reload. Camera/view state is untouched.
   - A failed reload (syntax/compile error or a swap failure such as new top-level or `loadHotState` throwing) logs `content reload failed` and keeps the old VM, rendered content, and state live. The attempted snapshot is recorded before reloading, so idle frames do not retry or spam logs; the next distinct source change retries and can recover, carrying hot state from the still-live old VM.
   - Unreadable source directories are logged once per distinct message and do not reload.
   - Hook units use the same source polling/reload mechanism with last-good retention, without content lifecycle calls or error cards; see [Source polling and live reload](#source-polling-and-live-reload).
3. **Error-card Reload reconciliation:** Rune's built-in error card can invoke `Script::reload_from_card` directly. The host compares `Script::metrics().reloads` with its observed count and runs the same successful-reload transition: increment host `reload_count`, mark live, and invoke optional `enter` then `ready`. Reconciliation runs in `ContentUnit::poll_script` before `Script::poll` (and in source polling), so reloaded-VM `enter`/`ready` run before timers scheduled during the new top-level evaluation. Host `reload_count` excludes initial load and includes both host-triggered and error-card reloads.
4. **Poll/tick:** each frame `State::poll` polls mounted content (`ContentUnit::poll_script(now, tx)`, reconciling external reloads then `Script::poll(now, tx)` for due promises, timers, deferred tasks, and scroll events), then polls direct input hooks (`InputPipeline::poll(now, tx)` frame clock + due hook tasks/timers), then camera/config/source watchers. There is no separate user `tick` export in M1; idle polls do not enter any VM.
5. **Exit on unmount/shutdown:** optional zero-argument `exit` is invoked via `Script::query` once on explicit `State::unmount_content()`, shutdown, replacement by `mount_content`, or drop of the content unit. It is never called on reload. A missing `exit` is a quiet no-op; other errors are logged. Hook units never receive lifecycle calls.

**Deferred (not implemented):** input hook points beyond `wheel`, pause/resume, fixed-step ticking, multiple tools/children worlds, parent/child readiness, `Script::watch` watchers, and VM snapshot/pause. Do not rely on these in M1.

## Hot state rules and limits

Hot state hooks apply only to mounted content units; hook units have no documented host hot-state contract (their source reload uses Rune's `Script::reload`, so module state resets unless the script exports `saveHotState`/`loadHotState`, which Rune carries automatically but the host does not wire as a hook contract).

- `saveHotState` and `loadHotState` are optional exports. Hot state is carried **in memory** only from the old VM to the new VM during a successful reload; it is not written to disk, and is lost on unmount/shutdown/process restart.
- `saveHotState()` is called on the old VM during `Script::reload` after the new sources compile, before the old VM is disposed. Its return value is converted to Rune's plain `Data`:
  - supported values: `Nil` (null/undefined), `Bool`, `Integer`, `Number`, `String`, `Bytes` (byte arrays), `List` (arrays), and `Map` (plain objects with string keys);
  - functions and `undefined` object fields are omitted; unsupported values become `Nil`; no functions, live UI handles, or VM references transfer;
  - conversion is bounded: nesting beyond 64 levels collapses to `Nil` (and restores as `null`), and at most 65,536 values are visited per conversion, so oversized or cyclic/DAG graphs are truncated.
- If `saveHotState` is absent, no state is saved and `loadHotState` is not called. If `saveHotState` throws (or hits the execution limit), Rune logs a `saveHotState: ...` warning and the reload proceeds without saved state.
- `loadHotState(saved)` is called on the new VM after its top-level code and before the host calls `enter`/`ready`, and only when the old VM provided saved state. If `loadHotState` is absent it is a no-op; if it throws, the swap fails, the old VM stays live, and the host logs a failed reload. Initial mount does not call `loadHotState`.

## `@app/input` capability (retired)

Module name: `@app/input`. It is **retired** and never registered for any VM. There is no `@app/input` module or raw-input signal; mounted content units never receive raw viewport input, and direct input hooks receive raw wheel events through the host-invoked `handleInput(event)` envelope described above. The old disk-loaded workspace-controller script that used `@app/input` is archived non-live at `scripts/archive/workspace-controller/` and is never loaded.

## `@app/config` capability

Module name: `@app/config`. It is a read-only view of the host's generic JSON config, available to mounted content and input hook units.

- `get()`: returns the current config snapshot as plain `Data` (JSON-compatible values).
- `changed`: a host signal on the module object, fired on valid config changes with the new snapshot as its argument. The proof connects with `config.changed.Connect((next) => { ... })`; hook scripts may register a listener the same way. The host signal name is `config-changed`.
- No setters are exposed; scripts cannot write config through the host.

Config file behavior:

- Default path: `config.json` at the repository root; override with `HIPPOCOMPASS_CONFIG`. The host does not interpret keys. Keep this file outside the script source directory (a `.json` file inside the tool directory or a hook unit directory is part of that unit's source snapshot and would trigger a script reload).
- Startup: missing/unreadable/invalid config logs a warning and starts from `{}`; a valid file becomes the initial snapshot.
- Live scan: `State::poll` scans the file each poll (and arms the 200 ms periodic wake even with no content mounted). Unchanged text is a no-op. A new valid JSON document replaces the snapshot, fires `changed` into mounted content and hook scripts that registered a listener (`Script::fire` returns false without VM entry when nothing listens), and rerenders; the proof updates label/accent/spin loop with **no script reload** and preserves presses. Invalid JSON or an unreadable/deleted file keeps the last good value, logs once per distinct bad text, and fires nothing; the next valid edit recovers. Even with no content or hooks mounted, the config snapshot stays current while the workspace stays empty.

## `@app/camera` capability

Module name: `@app/camera`. The JS API and field names below are unchanged. `get()` reports current values from the canonical `ViewTransform` over the shared runtime viewport and camera pose, and every command delegates to the host camera service/controller policy command (using that same transform/inverse for pan, zoom-at-cursor, fit, focus, and reset). All commands update the shared native camera immediately and return a boolean indicating whether the camera changed. Outside input dispatch they persist discrete changes immediately; while the view is dispatching wheel input (hook `handleInput` calls or native default, both wrapped in the continuous-input scope by `InputPipeline::dispatch_wheel`), `panBy`/`zoomAt` called from a hook or default defer into coalesced pending persistence until frame/gesture-end flush. Direct `@app/camera` commands outside input remain immediate. Invalid, missing, or non-finite arguments are safe no-ops returning `false` (or sanitized defaults where noted). Viewport geometry is runtime-only and never persisted.

- `panBy(dx, dy)` and `zoomAt(screenX, screenY, factor)` are the commands used by the native default wheel policy and by hook scripts that handle wheel events.

- `get()`: returns a fresh plain object snapshot with exact fields:
  - `centerX`, `centerY`, `zoom`;
  - `viewportWidth`, `viewportHeight`;
  - `visibleWorld: { x, y, w, h }` (visible world rectangle, unexpanded).
- `panBy(dx, dy)`: pan content by a viewport-point delta; camera center moves opposite `viewport_delta_to_world_delta(dx, dy)` (i.e. `(dx, dy) / zoom`). Missing/non-finite values default to 0.
- `zoomAt(screenX, screenY, factor)`: zoom by `factor` while keeping the world point under viewport-local anchor `(screenX, screenY)` fixed (via the canonical transform inverse). Factor must be finite and positive; zoom is clamped to `0.1..=8.0`. Non-finite anchor falls back to viewport center.
- `focusBounds(x, y, w, h, padding?)`: center the camera on the bounds and fit them in the viewport with optional screen-point `padding` (default 0; negative/non-finite treated as 0). Degenerate bounds are handled safely; invalid bounds are a no-op.
- `focusPoint(x, y, zoom?)`: center on world point `(x, y)`, optionally setting zoom (clamped). Missing/non-finite zoom leaves the current zoom unchanged.
- `reset()`: reset center to `(0, 0)` and zoom to `1.0`.

See [architecture.md](architecture.md) for the Viewport/Camera boundary, canonical `ViewTransform` and inverse use sites, input conventions, clamping, and persistence details.

## Error behavior and logs

- `State::logs()` exposes the shared host log buffer (oldest first): host warnings/errors, input hook diagnostics and hook script `console` output, content lifecycle/reload errors, config warnings, and content script `console` output.
- `ContentUnit::log()` exposes the content script's own retained log lines, with internal missing-optional-hook diagnostics filtered out; `ContentUnit::error()` reports current content compile/start errors.
- `InputPipeline` exposes `hooks_root()`, `hook_count()`, `hook_ids()` (dispatch order), `hooks()`, `hook(id)`, `poll(now, tx)`, `fire_config_changed(value)`, `poll_sources()`, and `dispatch_wheel(...)`. `HookUnit` exposes `source_dir()`, `manifest()`, `id()`, `is_live()`, `is_dispatchable()`, `error()`, `sources()`, `log()`, `metrics()`, `vm_calls()`, `reload_count()`, and `query(name, args)`.
- Input hook failures never panic and never show an error card: manifest/root/source/duplicate-id diagnostics log once per distinct path/error; initial compile/start failures log and leave the unit not live/disabled; missing `handleInput` logs and marks the unit non-dispatchable until fixed; failed reloads log `hippocompass-host: input hook <id> reload failed for <dir>: ...` and keep the last-good VM, manifest, and state live without retrying the bad snapshot until a distinct edit; unreadable hooks roots log once and keep old units. Runtime errors/invalid results follow the error rule: consume the event, stop the chain, skip the native default and later hooks, keep mutations made before the error, and log a per-hook rate-limited diagnostic (1000 ms event-time interval with suppressed count). The view stays three native layers and `World` stays empty when no tool is mounted.
- Content startup compile errors and render-time throws/missing `render` show Rune's built-in error card; the card's Reload button is reconciled as described above. Error cards render without the camera transform in screen space so they fit at any pan/zoom. A healthy render that merely logs an error stays world-space content; classification uses the `Script::render_fn` result and recorded surface status, not log heuristics.
- Failed content source reloads keep the old VM/state and log `content reload failed`; bad snapshots are not retried until the next distinct source change. Config failures keep the last good config and log once per distinct bad text. Script/lifecycle/hook errors are logged and do not panic the host.

## Sandbox, limits, and non-features

- No ambient OS, filesystem, network, or process host APIs are exposed. Mounted content units receive only `@app/camera` and `@app/config` (alongside Rune's built-in `@rune/ui` and JS/timer/console environment); input hook units receive only `@app/camera` and `@app/config` with UI nodes disabled (`with_ui(false)`), so they cannot render UI, and `@app/input` is retired. Local content source/config files, the tool source directory, and the optional hooks root are read by the host from explicitly configured paths (`paths.tool`, `paths.hooks`; no default hooks root; default config/state under the repository root), not via a script filesystem API.
- Rune's default script limits apply and are not overridden by the host: **250 ms per-entry CPU/watchdog slice** and **64 MiB reachable heap limit** (plus Rune's default per-poll work budget).
- No VM snapshot, pause/resume, fixed-step control, children, parent readiness, `Script::watch` file watchers, or input hook points beyond `wheel` are implemented.
- Not exposed or relied on in the M1 host/script contract: `onWheel` script props, `paintOrder`, portals, live transforms, and 3D. The proof stays within plain `@rune/ui` world-space primitives, `@app/camera`, and `@app/config`; hook units stay within `@app/camera` and `@app/config`.
