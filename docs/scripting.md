# Scripting and host boundary (Milestone 1)

## Host/script boundary

- The native host owns the runtime viewport surface geometry (`Viewport`), the camera service/controller and native input, background, adaptive grid, view-state persistence, generic config loading/watching, source polling, logging, and the mounted content runtime. The viewport owns surface size; the view/world own layers and content; the camera service contributes only the canonical `ViewTransform` (world<->viewport and exact inverse) and editor commands. The host is thin and generic: it does not interpret config keys or hardcode proof content.
- Mounted content is one PsychoScript VM that owns its rendered world-space UI and app behavior, using `@rune/ui` plus the host modules granted to it. It exposes `render(view)`; the host renders that surface inside the clipped viewport in the host-owned `editor.content` layer above the grid, placed with the canonical view layer transform.
- Host/CLI mounting is always explicit: `--tool DIR` or `--tool=DIR` selects a tool directory; `HIPPOCOMPASS_TOOL=DIR` is the environment alternative. An explicit CLI value takes precedence over the environment; empty env values are ignored. The host loads no tool by default. (The opt-in developer desktop wrapper `packaging/hippocompass-dev-launch` is the exception: it adds `--tool <repo>/scripts/proof` when that entry exists unless a `--tool` argument or non-empty `HIPPOCOMPASS_TOOL` is provided; see README.) Host helpers `State::mount_content(dir)`, `unmount_content()`, and `shutdown()` provide the same lifecycle programmatically.
- A tool directory's entry is `init.js` (with Rune's `init.ts`, `init.tsx`, `init.jsx` fallbacks). The host loads a source snapshot recursively from the directory: `.js`, `.jsx`, `.ts`, `.tsx` (excluding `.d.ts`), and `.json` files. Local `require` of snapshot modules/JSON works. Keep live config files outside the tool directory so config edits do not also change the script source snapshot.
- Scripts get Rune's built-in UI/timer/console environment and only the host-provided modules currently registered: `@app/camera` and `@app/config`. No filesystem, network, process, or OpenCode host capability is granted in M1.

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

The host uses `Script::with_options("content", sources, options)` and does **not** use `ScriptOptions::start`. `ScriptOptions::setup` runs on every VM boot (initial load and every reload) and only registers host modules, signals, and synchronous host functions; it never runs user lifecycle code or schedules timers.

1. **Construct/top-level:** the entry module is compiled and its top-level code runs.
   - On success, the host synchronously invokes optional zero-argument `enter` then `ready` via `Script::query`, in that order.
   - On compile/start failure, the unit still exists in an error state and renders Rune's error card; `enter`/`ready` do not run. Fixing the source later triggers a reload that recovers.
   - Missing optional hook: `ErrorKind::Missing` is a quiet no-op (not recorded as a host or script error). Other hook errors are logged in the host log buffer without panicking.
2. **Hot reload (host source polling):** instead of `Script::watch`, the host polls `Sources::from_dir(source_dir)` on each `State::poll` and compares the full snapshot with the last attempted snapshot. A real window also receives a 200 ms periodic wake (`content::WATCH_INTERVAL` via `Tx::wake_after`); headless runs drive frames directly.
   - On a distinct changed snapshot, `Script::reload` attempts compile + VM swap. Rune calls the old VM's optional `saveHotState()`, loads the new module top-level, restores via optional `loadHotState(saved)`, then disposes the old VM.
   - After a successful reload, the host reruns optional `enter` then `ready`. `exit` is **not** called on reload. Camera/view state is untouched.
   - A failed reload (syntax/compile error or a swap failure such as new top-level or `loadHotState` throwing) logs `content reload failed` and keeps the old VM, rendered content, and state live. The attempted snapshot is recorded before reloading, so idle frames do not retry or spam logs; the next distinct source change retries and can recover, carrying hot state from the still-live old VM.
   - Unreadable source directories are logged once per distinct message and do not reload.
3. **Error-card Reload reconciliation:** Rune's built-in error card can invoke `Script::reload_from_card` directly. The host compares `Script::metrics().reloads` with its observed count and runs the same successful-reload transition: increment host `reload_count`, mark live, and invoke optional `enter` then `ready`. Reconciliation runs in `ContentUnit::poll_script` before `Script::poll` (and in source polling), so reloaded-VM `enter`/`ready` run before timers scheduled during the new top-level evaluation. Host `reload_count` excludes initial load and includes both host-triggered and error-card reloads.
4. **Poll/tick:** each frame `State::poll` calls `ContentUnit::poll_script(now, tx)`, which reconciles external reloads and then calls `Script::poll(now, tx)` for due promises, timers, deferred tasks, and scroll events. There is no separate user `tick` export in M1; idle polls do not enter the VM.
5. **Exit on unmount/shutdown:** optional zero-argument `exit` is invoked via `Script::query` once on explicit `State::unmount_content()`, shutdown, replacement by `mount_content`, or drop of the content unit. It is never called on reload. A missing `exit` is a quiet no-op; other errors are logged.

**Deferred (not implemented):** pause/resume, fixed-step ticking, multiple tools/children worlds, parent/child readiness, `Script::watch` watchers, and VM snapshot/pause. Do not rely on these in M1.

## Hot state rules and limits

- `saveHotState` and `loadHotState` are optional exports. Hot state is carried **in memory** only from the old VM to the new VM during a successful reload; it is not written to disk, and is lost on unmount/shutdown/process restart.
- `saveHotState()` is called on the old VM during `Script::reload` after the new sources compile, before the old VM is disposed. Its return value is converted to Rune's plain `Data`:
  - supported values: `Nil` (null/undefined), `Bool`, `Integer`, `Number`, `String`, `Bytes` (byte arrays), `List` (arrays), and `Map` (plain objects with string keys);
  - functions and `undefined` object fields are omitted; unsupported values become `Nil`; no functions, live UI handles, or VM references transfer;
  - conversion is bounded: nesting beyond 64 levels collapses to `Nil` (and restores as `null`), and at most 65,536 values are visited per conversion, so oversized or cyclic/DAG graphs are truncated.
- If `saveHotState` is absent, no state is saved and `loadHotState` is not called. If `saveHotState` throws (or hits the execution limit), Rune logs a `saveHotState: ...` warning and the reload proceeds without saved state.
- `loadHotState(saved)` is called on the new VM after its top-level code and before the host calls `enter`/`ready`, and only when the old VM provided saved state. If `loadHotState` is absent it is a no-op; if it throws, the swap fails, the old VM stays live, and the host logs a failed reload. Initial mount does not call `loadHotState`.

## `@app/config` capability

Module name: `@app/config`. It is a read-only view of the host's generic JSON config.

- `get()`: returns the current config snapshot as plain `Data` (JSON-compatible values).
- `changed`: a host signal on the module object, fired on valid config changes with the new snapshot as its argument. The proof connects with `config.changed.Connect((next) => { ... })`. The host signal name is `config-changed`.
- No setters are exposed; scripts cannot write config through the host.

Config file behavior:

- Default path: `config.json` at the repository root; override with `HIPPOCOMPASS_CONFIG`. The host does not interpret keys. Keep this file outside the script source directory (a `.json` file inside the tool directory is part of the source snapshot and would trigger a script reload).
- Startup: missing/unreadable/invalid config logs a warning and starts from `{}`; a valid file becomes the initial snapshot.
- Live scan: `State::poll` scans the file each poll (and arms the 200 ms periodic wake even with no content mounted). Unchanged text is a no-op. A new valid JSON document replaces the snapshot, fires `changed` into mounted content, and rerenders; the proof updates label/accent/spin loop with **no script reload** and preserves presses. Invalid JSON or an unreadable/deleted file keeps the last good value, logs once per distinct bad text, and fires nothing; the next valid edit recovers. Even with no content mounted, the config snapshot stays current while the workspace stays empty.

## `@app/camera` capability

Module name: `@app/camera`. The JS API and field names below are unchanged. `get()` reports current values from the canonical `ViewTransform` over the shared runtime viewport and camera pose, and every command delegates to the host camera service/controller policy command (using that same transform/inverse for pan, zoom-at-cursor, fit, focus, and reset). All commands update the shared native camera immediately, persist discrete changes immediately, and return a boolean indicating whether the camera changed. Invalid, missing, or non-finite arguments are safe no-ops returning `false` (or sanitized defaults where noted). Viewport geometry is runtime-only and never persisted.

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

- `State::logs()` exposes the shared host log buffer (oldest first): host warnings/errors, content lifecycle/reload errors, config warnings, and script `console` output. `ContentUnit::log()` exposes the script's own retained log lines, with internal missing-optional-hook diagnostics filtered out; `ContentUnit::error()` reports current compile/start errors.
- Startup compile errors and render-time throws/missing `render` show Rune's built-in error card; the card's Reload button is reconciled as described above. Error cards render without the camera transform in screen space so they fit at any pan/zoom. A healthy render that merely logs an error stays world-space content; classification uses the `Script::render_fn` result and recorded surface status, not log heuristics.
- Failed source reloads keep the old VM/state and log `content reload failed`; bad snapshots are not retried until the next distinct source change. Config failures keep the last good config and log once per distinct bad text. Script/lifecycle errors are logged and do not panic the host.

## Sandbox, limits, and non-features

- No ambient OS, filesystem, network, or process host APIs are exposed; only host modules `@app/camera` and `@app/config` are granted in M1 (alongside Rune's built-in `@rune/ui` and JS/timer/console environment). Local source/config files are read by the host from the explicitly configured paths, not via a script filesystem API.
- Rune's default script limits apply and are not overridden by the host: **250 ms per-entry CPU/watchdog slice** and **64 MiB reachable heap limit** (plus Rune's default per-poll work budget).
- No VM snapshot, pause/resume, fixed-step control, children, parent readiness, or `Script::watch` file watchers are implemented.
- Not exposed or relied on in the M1 host/script contract: `onWheel` script props, `paintOrder`, portals, live transforms, and 3D. The proof stays within plain `@rune/ui` world-space primitives, `@app/camera`, and `@app/config`.
