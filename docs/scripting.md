# Scripting and host boundary (Milestone 1)

## Host/script boundary

- The native host owns the runtime viewport surface geometry (`Viewport`), the camera service/controller and native input, background, adaptive grid, view-state persistence, generic config loading/watching, source polling, logging, the default invisible workspace-controller runtime, and the mounted content runtime. The viewport owns surface size; the view/world own layers and content; the camera service contributes only the canonical `ViewTransform` (world<->viewport and exact inverse) and editor commands. The host is thin and generic: it does not interpret config keys or hardcode proof content; wheel policy lives in the default controller script (plus a minimal native fallback).
- Mounted content is one PsychoScript VM in `World` that owns its rendered world-space UI and app behavior, using `@rune/ui` plus the host modules granted to it. It exposes `render(view)`; the host renders that surface inside the clipped viewport in the host-owned `editor.content` layer above the grid, placed with the canonical view layer transform.
- The default workspace controller is a separate invisible PsychoScript VM (`State::workspace`, never in `World`). It is loaded from disk at startup from `scripts/workspace` (default `scripts/workspace/init.js`) and source-polled/hot-reloaded live; override with `HIPPOCOMPASS_WORKSPACE=DIR` or `--workspace DIR`/`--workspace=DIR` (CLI wins over env; empty env values ignored). It runs with `ScriptOptions::with_ui(false)`, has no render/lifecycle/hot-state exports or error card, and never adds a layer or element to the view. It owns default wheel input policy through `@app/input` and `@app/camera` (and has `@app/config` available).
- Host/CLI mounting is always explicit: `--tool DIR` or `--tool=DIR` selects a tool directory; `HIPPOCOMPASS_TOOL=DIR` is the environment alternative. An explicit CLI value takes precedence over the environment; empty env values are ignored. The host loads no tool by default. (The opt-in developer desktop wrapper `packaging/hippocompass-dev-launch` is the exception: it adds `--tool <repo>/scripts/proof` when that entry exists unless a `--tool` argument or non-empty `HIPPOCOMPASS_TOOL` is provided; see README.) Host helpers `State::mount_content(dir)`, `unmount_content()`, and `shutdown()` provide the same lifecycle programmatically.
- A tool directory's entry is `init.js` (with Rune's `init.ts`, `init.tsx`, `init.jsx` fallbacks). The host loads a source snapshot recursively from the directory: `.js`, `.jsx`, `.ts`, `.tsx` (excluding `.d.ts`), and `.json` files. Local `require` of snapshot modules/JSON works. Keep live config files outside the tool directory so config edits do not also change the script source snapshot. The default workspace controller source directory uses the same recursive snapshot rules and is loaded unconditionally even when no tool is mounted.
- Scripts get Rune's built-in UI/timer/console environment and only the host-provided modules currently registered. Mounted content units get `@app/camera` and `@app/config` (never `@app/input`). The default workspace controller gets `@app/camera`, `@app/config`, and controller-only `@app/input`, with UI nodes disabled. No filesystem, network, process, or OpenCode host capability is granted in M1.

Script-owned behavior uses PsychoScript as the default live implementation tier; deliberate promotion to native Rust and retirement of the replaced script are described in [promotion.md](promotion.md). That model is **not yet applied**: the disk-loaded, hot-reloaded workspace controller policy (`scripts/workspace/init.js`) and the minimal native wheel fallback still coexist.

## Default workspace controller (`scripts/workspace/init.js`)

- Source and path: the default source directory is `paths.workspace`, defaulting to `scripts/workspace` under the repository root and containing `scripts/workspace/init.js`. Override with `HIPPOCOMPASS_WORKSPACE=DIR` or `--workspace DIR`/`--workspace=DIR` (explicit CLI wins over env; empty env values ignored). `State::with_paths_and_viewport` calls `WorkspaceController::load(paths.workspace, camera, config, logs)` unconditionally, even with no tool mounted and `World` empty. The host scans a recursive source snapshot from that directory using the same rules as content (`.js`/`.jsx`/`.ts`/`.tsx` excluding `.d.ts`, plus `.json`); keep live config files outside the controller source directory. Tests can inject an explicit in-memory source snapshot with `WorkspaceController::from_sources(camera, config, logs, sources)` (the `State::workspace` field is public) to exercise failure paths; in-memory controllers do not poll or reload from disk.
- Runtime: `Script::with_options("workspace", sources, options)` with `ScriptOptions::new().with_ui(false)` and setup registering `@app/camera`, `@app/config`, and controller-only `@app/input` (`capabilities::register_workspace`). The controller is invisible and non-rendering: no `render`, lifecycle exports (`enter`/`ready`/`exit`), `saveHotState`/`loadHotState`, hot state, or error card; it is separate from `World` and never adds a layer or element to the view.
- Top-level code connects one listener: `const input = require("@app/input"); input.events.Connect(onInput);`.
- Default wheel policy (all policy lives in this script):
  - Ignore non-wheel events, `cancelled` events, and zero-delta events.
  - Pan via `camera.panBy(dx, dy)` when the event is touch/precise scroll (`touch || precise`), when Shift or Alt is held, or when horizontal motion dominates (`|dx| > |dy|`).
  - Otherwise zoom at the cursor via `camera.zoomAt(x, y, factor)` (plain vertical notched wheel; Ctrl/Cmd plain vertical wheel follows the same branch) with `factor = clamp(exp(dy / 200), 0.05, 20)`, skipping `factor === 1`. Positive `dy` zooms in, negative `dy` zooms out, and the symmetric exponential mapping makes equal opposite deltas cancel instead of drifting. The Rust camera service still clamps zoom to `0.1..=8.0` and owns anchor/state/persistence.
- Polling, source reload, and config: `State::poll` calls `WorkspaceController::poll(now, tx)` (delegating to `Script::poll`) on every frame in both empty-workspace and mounted-content branches; an idle controller with no due tasks/timers does not enter the VM. It also polls `poll_sources()` once per frame. An unreadable source directory logs `hippocompass-host: could not read workspace controller directory <dir>: <error>` once per distinct message and keeps any old VM live; when readable, a distinct source snapshot is compiled and swapped live through `Script::reload` (old VM/top-level listener disposed, new top-level code/listener installed), preserving camera pose, persisted view state, and view. The controller has no lifecycle/hot-state calls on reload (no `saveHotState`/`loadHotState`/`enter`/`ready`/`exit`) and no error card. A reload compile/swap failure logs `hippocompass-host: workspace controller reload failed for <dir>: <summary>`, keeps the last-good VM/listener/policy live, and records the attempted snapshot so idle polls do not retry or log repeatedly; a later distinct source edit can recover live. An initial missing/unreadable source directory logs the directory error once plus the startup failure below, leaves the controller not live, and a later readable valid directory can recover live during source polling. A valid config change calls `fire_config_changed` (`Script::fire` on `config-changed`); the default controller connects no config listener, so this does not enter its VM. A custom controller that connects `config.changed` receives the snapshot normally.
- Failure and native fallback: on initial missing/unreadable source directory (directory error above plus `hippocompass-host: workspace controller failed to start: <summary>`) or compile/start failure (`hippocompass-host: workspace controller failed to start: <summary>`), `is_live()` is false and there is no error card or panic; a later readable valid source can recover live. Script logs and runtime errors (including listener exceptions) are forwarded to the shared host log buffer through `on_log`. `@app/input`'s `Connect`/`Once` wrappers observe synchronous listener exceptions while Rune logs them via `on_log`. `dispatch_input` returns true when a listener ran and returned normally (even if it logged `console.error(...)`), false when not live, unlistened, or a listener threw. `view.rs` runs its minimal native fallback with the same default wheel policy using direct camera commands (`pan_by_screen_delta` / `zoom_at_screen` with `input::wheel_zoom_factor`) inside a continuous-input scope only when dispatch returned false **and** the camera pose is still unchanged; a listener that already changed the camera before throwing is not double-applied. The view stays exactly the three native layers and `World` stays empty. Listener exceptions are caught/reported by Rune's task bridge, not pushed as a host error card.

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

The default workspace controller uses the same construct/top-level and per-frame `Script::poll` path with `Script::with_options("workspace", sources, options)` and `with_ui(false)`. It is loaded from disk at startup and source-polled/hot-reloaded live: a successful reload swaps the VM/top-level listener live while preserving camera pose, persisted view state, and view; a failed reload keeps the last-good VM live without retrying until a distinct edit. It has **no** `render`, `enter`/`ready`/`exit`, `saveHotState`/`loadHotState`, hot state, or error card. Its VM drops normally with `State`; `State::shutdown` does not invoke controller lifecycle hooks. The numbered lifecycle rules below apply to mounted content units.

1. **Construct/top-level:** the entry module is compiled and its top-level code runs.
   - On success, the host synchronously invokes optional zero-argument `enter` then `ready` via `Script::query`, in that order.
   - On compile/start failure, the unit still exists in an error state and renders Rune's error card; `enter`/`ready` do not run. Fixing the source later triggers a reload that recovers.
   - Missing optional hook: `ErrorKind::Missing` is a quiet no-op (not recorded as a host or script error). Other hook errors are logged in the host log buffer without panicking.
2. **Hot reload (host source polling):** instead of `Script::watch`, the host polls `Sources::from_dir(source_dir)` on each `State::poll` and compares the full snapshot with the last attempted snapshot. A real window also receives a 200 ms periodic wake (`content::WATCH_INTERVAL` via `Tx::wake_after`); headless runs drive frames directly.
   - On a distinct changed snapshot, `Script::reload` attempts compile + VM swap. Rune calls the old VM's optional `saveHotState()`, loads the new module top-level, restores via optional `loadHotState(saved)`, then disposes the old VM.
   - After a successful reload, the host reruns optional `enter` then `ready`. `exit` is **not** called on reload. Camera/view state is untouched.
   - A failed reload (syntax/compile error or a swap failure such as new top-level or `loadHotState` throwing) logs `content reload failed` and keeps the old VM, rendered content, and state live. The attempted snapshot is recorded before reloading, so idle frames do not retry or spam logs; the next distinct source change retries and can recover, carrying hot state from the still-live old VM.
   - Unreadable source directories are logged once per distinct message and do not reload.
   - The disk-loaded workspace controller uses the same source polling/reload mechanism, without hot-state/lifecycle calls or error cards; see the default workspace controller section above.
3. **Error-card Reload reconciliation:** Rune's built-in error card can invoke `Script::reload_from_card` directly. The host compares `Script::metrics().reloads` with its observed count and runs the same successful-reload transition: increment host `reload_count`, mark live, and invoke optional `enter` then `ready`. Reconciliation runs in `ContentUnit::poll_script` before `Script::poll` (and in source polling), so reloaded-VM `enter`/`ready` run before timers scheduled during the new top-level evaluation. Host `reload_count` excludes initial load and includes both host-triggered and error-card reloads.
4. **Poll/tick:** each frame `State::poll` polls the workspace controller (`WorkspaceController::poll` -> `Script::poll`), then for mounted content calls `ContentUnit::poll_script(now, tx)`, which reconciles external reloads and then calls `Script::poll(now, tx)` for due promises, timers, deferred tasks, and scroll events. There is no separate user `tick` export in M1; idle polls do not enter either VM.
5. **Exit on unmount/shutdown:** optional zero-argument `exit` is invoked via `Script::query` once on explicit `State::unmount_content()`, shutdown, replacement by `mount_content`, or drop of the content unit. It is never called on reload. A missing `exit` is a quiet no-op; other errors are logged.

**Deferred (not implemented):** pause/resume, fixed-step ticking, multiple tools/children worlds, parent/child readiness, `Script::watch` watchers, and VM snapshot/pause. Do not rely on these in M1.

## Hot state rules and limits

Hot state hooks apply only to mounted content units; the workspace controller is hot-reloaded live but has no `saveHotState`/`loadHotState` or hot state.

- `saveHotState` and `loadHotState` are optional exports. Hot state is carried **in memory** only from the old VM to the new VM during a successful reload; it is not written to disk, and is lost on unmount/shutdown/process restart.
- `saveHotState()` is called on the old VM during `Script::reload` after the new sources compile, before the old VM is disposed. Its return value is converted to Rune's plain `Data`:
  - supported values: `Nil` (null/undefined), `Bool`, `Integer`, `Number`, `String`, `Bytes` (byte arrays), `List` (arrays), and `Map` (plain objects with string keys);
  - functions and `undefined` object fields are omitted; unsupported values become `Nil`; no functions, live UI handles, or VM references transfer;
  - conversion is bounded: nesting beyond 64 levels collapses to `Nil` (and restores as `null`), and at most 65,536 values are visited per conversion, so oversized or cyclic/DAG graphs are truncated.
- If `saveHotState` is absent, no state is saved and `loadHotState` is not called. If `saveHotState` throws (or hits the execution limit), Rune logs a `saveHotState: ...` warning and the reload proceeds without saved state.
- `loadHotState(saved)` is called on the new VM after its top-level code and before the host calls `enter`/`ready`, and only when the old VM provided saved state. If `loadHotState` is absent it is a no-op; if it throws, the swap fails, the old VM stays live, and the host logs a failed reload. Initial mount does not call `loadHotState`.

## `@app/input` capability

Module name: `@app/input`. Registered only for the default workspace controller (`capabilities::register_workspace`); mounted content units never receive it.

- `events`: a host signal (`Host::signal`, host signal name `workspace-input`) with Rune's signal API (`Connect(fn)`, `Once(fn)`, `Wait()`). The default controller uses `Connect((event) => ...)`. `Script::fire` skips VM entry and `Data` conversion when the signal has no listener, returning false.
- `Connect`/`Once` wrap listener callbacks so a synchronous listener exception is reported to `WorkspaceController::dispatch_input` as actual dispatch failure while still rethrowing so Rune logs it via `on_log`; a listener that calls `console.error(...)` and returns normally still counts as handled (no fallback).
- Payload: the native view sends one raw wheel event payload per wheel input:
  - `kind`: `"wheel"`;
  - `x`, `y`: viewport-local cursor coordinates; `dx`, `dy`: wheel deltas;
  - `mods`: `{ shift, alt, ctrl, cmd, logo }` booleans;
  - `touch`, `precise`, `notch`, `cancelled`, `momentum` booleans;
  - `phase`: `"began" | "moved" | "ended"`.
  - Numeric fields are sanitized to finite JSON numbers before firing.
- The controller can also require `@app/config` and `@app/camera` via the same registration; `@app/input` is controller-only.

## `@app/config` capability

Module name: `@app/config`. It is a read-only view of the host's generic JSON config.

- `get()`: returns the current config snapshot as plain `Data` (JSON-compatible values).
- `changed`: a host signal on the module object, fired on valid config changes with the new snapshot as its argument. The proof connects with `config.changed.Connect((next) => { ... })`. The host signal name is `config-changed`.
- No setters are exposed; scripts cannot write config through the host.

Config file behavior:

- Default path: `config.json` at the repository root; override with `HIPPOCOMPASS_CONFIG`. The host does not interpret keys. Keep this file outside the script source directory (a `.json` file inside the tool directory is part of the source snapshot and would trigger a script reload).
- Startup: missing/unreadable/invalid config logs a warning and starts from `{}`; a valid file becomes the initial snapshot.
- Live scan: `State::poll` scans the file each poll (and arms the 200 ms periodic wake even with no content mounted). Unchanged text is a no-op. A new valid JSON document replaces the snapshot, fires `changed` into the workspace controller (only if it connected a listener; the default controller does not, so `Script::fire` returns false without VM entry) and into mounted content, and rerenders; the proof updates label/accent/spin loop with **no script reload** and preserves presses. Invalid JSON or an unreadable/deleted file keeps the last good value, logs once per distinct bad text, and fires nothing; the next valid edit recovers. Even with no content mounted, the config snapshot stays current while the workspace stays empty.

## `@app/camera` capability

Module name: `@app/camera`. The JS API and field names below are unchanged. `get()` reports current values from the canonical `ViewTransform` over the shared runtime viewport and camera pose, and every command delegates to the host camera service/controller policy command (using that same transform/inverse for pan, zoom-at-cursor, fit, focus, and reset). All commands update the shared native camera immediately and return a boolean indicating whether the camera changed. Outside input dispatch they persist discrete changes immediately; while the view is dispatching wheel input (controller or native fallback) it wraps commands in a continuous-input scope, so `panBy`/`zoomAt` called from the controller defer into coalesced pending persistence until frame/gesture-end flush. Direct `@app/camera` commands outside input remain immediate. Invalid, missing, or non-finite arguments are safe no-ops returning `false` (or sanitized defaults where noted). Viewport geometry is runtime-only and never persisted.

- `panBy(dx, dy)` and `zoomAt(screenX, screenY, factor)` are the two commands used by the default workspace controller's wheel policy and the minimal native fallback.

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

- `State::logs()` exposes the shared host log buffer (oldest first): host warnings/errors, workspace-controller startup/runtime errors and `console` output, content lifecycle/reload errors, config warnings, and content script `console` output. `ContentUnit::log()` exposes the content script's own retained log lines, with internal missing-optional-hook diagnostics filtered out; `ContentUnit::error()` reports current content compile/start errors. `WorkspaceController` exposes `is_live()`, `is_error()`, `error()`, `log()`, `logs()`, and metrics.
- Workspace controller failures never panic and never show an error card: an initial missing/unreadable directory logs `hippocompass-host: could not read workspace controller directory <dir>: ...` once when applicable plus `hippocompass-host: workspace controller failed to start: ...`, and an initial compile/start failure logs the start failure (plus Rune's error log line); both mark the controller not live and a later readable valid source can recover live. A live reload compile/swap failure logs `hippocompass-host: workspace controller reload failed for <dir>: ...` and keeps the last-good VM/listener/policy live without retrying the bad snapshot until a distinct edit; an unreadable directory during polling logs once and keeps the old VM. A runtime listener exception is logged via `on_log` and makes `dispatch_input` return false via the `@app/input` listener wrapper. The minimal native wheel fallback runs only when dispatch failed and the camera pose is still unchanged, so a listener error log alone (or a listener that changed the camera before throwing) never causes a duplicate wheel action. The view stays three native layers and `World` stays empty.
- Content startup compile errors and render-time throws/missing `render` show Rune's built-in error card; the card's Reload button is reconciled as described above. Error cards render without the camera transform in screen space so they fit at any pan/zoom. A healthy render that merely logs an error stays world-space content; classification uses the `Script::render_fn` result and recorded surface status, not log heuristics.
- Failed content source reloads keep the old VM/state and log `content reload failed`; bad snapshots are not retried until the next distinct source change. Config failures keep the last good config and log once per distinct bad text. Script/lifecycle/controller errors are logged and do not panic the host.

## Sandbox, limits, and non-features

- No ambient OS, filesystem, network, or process host APIs are exposed. Mounted content units receive only `@app/camera` and `@app/config` (alongside Rune's built-in `@rune/ui` and JS/timer/console environment); the default workspace controller receives `@app/camera`, `@app/config`, and controller-only `@app/input`, with UI nodes disabled (`with_ui(false)`), so it cannot render UI. Local content source/config files and the workspace controller source are read by the host from the explicitly configured paths (`paths.workspace` defaults to `scripts/workspace`; override via `HIPPOCOMPASS_WORKSPACE`/`--workspace`), not via a script filesystem API.
- Rune's default script limits apply and are not overridden by the host: **250 ms per-entry CPU/watchdog slice** and **64 MiB reachable heap limit** (plus Rune's default per-poll work budget).
- No VM snapshot, pause/resume, fixed-step control, children, parent readiness, or `Script::watch` file watchers are implemented.
- Not exposed or relied on in the M1 host/script contract: `onWheel` script props, `paintOrder`, portals, live transforms, and 3D. The proof stays within plain `@rune/ui` world-space primitives, `@app/camera`, and `@app/config`; the workspace controller stays within `@app/input`, `@app/camera`, and (optionally) `@app/config`.
