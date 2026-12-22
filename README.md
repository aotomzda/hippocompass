# Hippocompass (Milestone 1 thin Rune host)

Hippocompass M1 is a **thin, generic native Rune host** for a 2D world-space workspace with optional mounted **PsychoScript content** and optional **direct input hooks**. It proves:

- an empty workspace keeps `World` empty (no content VM); with no hooks root selected (`Paths.hooks == None`) there is no hook VM and no hook directory scanning either, so by default there is **no script VM at all** and the view renders only native infrastructure;
- a native camera service drives pan/zoom-at-cursor/fit/focus/reset, with view state persisted in a plain local JSON file;
- a screen-space background and adaptive world-aligned grid work without content scripts;
- native default wheel policy is authoritative (plain vertical wheel zooms at the cursor with a symmetric exponential factor, so equal opposite deltas cancel; trackpad/touch/precise scroll, Shift/Alt, or horizontal-dominant scroll pans); the retired workspace-controller script is archived non-live at `scripts/archive/workspace-controller/` and is never loaded;
- optional direct input hook units from an explicit hooks root (`--hooks DIR` or `HIPPOCOMPASS_HOOKS`) intercept raw wheel events before the native default with a manifest, priority/id ordering, direct camera mutation, error consumption, and live source reload; hook units are invisible VMs separate from `World`/`layers`;
- explicit content mounting, native UI rendering under the camera transform, hot reload with in-memory hot state, syntax-error retention/recovery, and framework error-card reload reconciliation;
- generic live config reload and narrow host capabilities (`@app/camera`, `@app/config` for content and hooks; `@app/input` is retired).

Only `scripts/proof` provides proof content. The host and CLI never load a tool implicitly; mounting is always explicit via `--tool`/`HIPPOCOMPASS_TOOL`. (The opt-in dev launcher `packaging/hippocompass-dev-launch` is the one exception: it defaults to `--tool scripts/proof` when that entry exists; see [Launch from the desktop (dev)](#launch-from-the-desktop-dev).) Run commands from the repository root so relative paths such as `scripts/proof` resolve; default config/state paths are rooted at the repository root.

## Quick start

### Empty workspace

```bash
cargo run -p hippocompass-host
```

The tree is exactly `editor.viewport` containing `editor.background` and `editor.grid`; `World` is empty and there is no content VM, hook VM, content layer, panel, toolbar, HUD, or overlay. No tool and no hooks root are configured by default (`Paths.tool == None`, `Paths.hooks == None`), so no script VM exists and no hook directory is scanned. Native wheel input still drives the camera through the native default policy, and mouse middle-button hold-drag pans natively.

### Mount the proof content unit

```bash
cargo run -p hippocompass-host -- --tool scripts/proof
# or
HIPPOCOMPASS_TOOL=scripts/proof cargo run -p hippocompass-host
```

`--tool DIR` and `--tool=DIR` are accepted (explicit CLI wins over `HIPPOCOMPASS_TOOL=`; empty env values are ignored). Host/CLI mounting is always explicit; only the opt-in dev desktop wrapper below defaults to proof content when present. Plain vertical wheel zooms at the cursor (negative `dy` zooms out, positive zooms in); trackpad/touch or precise scroll, Shift/Alt-modified wheel, and horizontal-dominant wheel pan; Ctrl/Cmd plain vertical wheel still zooms at the pointer; trackpad magnify/pinch zooms at the pointer; mouse middle-button press/hold-drag pans (middle click without movement is a no-op; cancel/Escape restores the start center). Primary drag is reserved for content/interaction; right/secondary and other mouse buttons, and touch/stylus/pen drags, do not pan. If an optional hooks root is mounted, hook units run first and the native default applies only when no hook consumes the event. The proof card has a **Press proof** button that increments its counter, a native spinning accent tile, and a label configured by `config.json`.

### Hot reload

#### Mounted content (`scripts/proof`)

Edit `scripts/proof/init.js` while the host is running. The host polls the tool source directory on each frame (with a 200 ms periodic wake in a real window) and reloads when its source snapshot changes (script files and `.json` files under the tool directory, excluding `.d.ts`).

- The new VM runs top-level code, then `loadHotState(saved)` if the old VM exported `saveHotState`; the host then reruns optional `enter` and `ready` in order. `exit` is not called on reload.
- Hot state (in the proof, `{ presses }`) and the camera are preserved across successful reloads.
- A syntax/compile error or failed swap keeps the old VM, rendered content, and state running and logs the failure. The bad snapshot is recorded, so idle frames do not retry or log repeatedly; the next distinct source edit reloads and recovers.
- An initial compile failure shows Rune's error card; fix the source to recover. The error card's **Reload** button is also reconciled into the same lifecycle/reload accounting. Error cards render in screen space, not under the camera transform.
- Optional lifecycle exports (`enter`, `ready`, `exit`, `saveHotState`, `loadHotState`) that are absent are quiet no-ops.

#### Native wheel default and retired controller

Wheel policy is native Rust in `crates/host/src/input.rs` (`apply_wheel_default`, `wheel_zoom_factor`), run by `State::input.dispatch_wheel` in `crates/host/src/input_hooks.rs` (after any mounted hooks) inside `CameraHandle::with_continuous_input`. There is no disk-loaded controller, no `--workspace`/`HIPPOCOMPASS_WORKSPACE` source directory, no controller VM, and no duplicate native fallback.

The former `scripts/workspace/init.js` controller is archived non-live at `scripts/archive/workspace-controller/init.js` with provenance in `scripts/archive/workspace-controller/README.md`. It is reference material only: the host, build scripts, tests, launchers, and any runtime path must never load, mount, embed, poll, watch, or fall back to it. See [docs/promotion.md](docs/promotion.md).

#### Optional direct input hooks (`--hooks` / `HIPPOCOMPASS_HOOKS`)

Input hooks are opt-in. Select a hooks root with `--hooks DIR`/`--hooks=DIR` or `HIPPOCOMPASS_HOOKS=DIR` (explicit CLI wins over env; empty env values ignored). With no hooks root selected (`Paths.hooks == None`, the default), there are zero hook VMs and no hook directory is scanned. A hooks root contains one immediate subdirectory per hook unit, each with a `hook.json` manifest and script source files (same recursive snapshot rules as content: `.js`/`.jsx`/`.ts`/`.tsx` excluding `.d.ts`, plus `.json`; `hook.json` is part of the snapshot, so keep live config files outside hook unit directories).

```json
{"schema_version": 1, "id": "wheel-shake", "priority": 0, "points": ["wheel"]}
```

`schema_version` must be numeric `1`, `id` a non-empty string, `priority` a signed integer, and `points` a non-empty array of unique supported point names (currently only `"wheel"`). Only the `wheel` point is implemented; the dispatch pipeline is generic so future input points can extend cleanly.

Each hook unit is one invisible PsychoScript VM (`with_ui(false)`, separate from `World` and layers, never rendering an element, no render/lifecycle/hot-state contract or error card) with only `@app/camera` and `@app/config`; `@app/input` is retired and never registered, and no UI/fs/net/process capability is exposed. It exports `handleInput(event)`:

```js
const camera = require("@app/camera");

module.exports = {
  handleInput(event) {
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
```

- **Ordering:** active hooks run synchronously for each raw ordered wheel event in ascending numeric `priority`, then lexicographic `id`. Duplicate ids across directories are invalid: already-mounted units keep their current id, new directories claim free ids in lexicographic directory-name order, later duplicates are skipped and logged once; an existing unit's id change is committed only after its reload succeeds (failed reloads/source-read errors keep the old id claimed and the old VM/manifest/state live).
- **Envelope:** `handleInput(event)` receives `schema: 1`, `point: "wheel"`, monotonic `sequence` (starts at 1 and is shared across points/reloads), non-decreasing `time_ms`, raw `event` fields (`kind: "wheel"`, viewport-local `x`/`y`, `dx`/`dy`, `mods: { shift, alt, ctrl, cmd, logo }`, `touch`, `precise`, `notch`, `ticks`, `ticks_x`, `unrouted_dy`, `page`, `phase`, `cancelled`, `momentum`; non-finite numbers sanitized to 0), and an immutable `context` snapshot (`viewport`, `camera`, `visibleWorld`).
- **Results:** the first truthy/handled result stops the chain and skips the native default; `false`, `undefined`/`null`, `0`, empty string, and `{ handled: false }` pass through to the next hook, and if all pass the native default runs once. `{ handled: true }` (and truthy values such as non-zero numbers, non-empty strings, lists, or objects without `handled`) handle; `{ handled: ... }` must be boolean. Invalid results (non-boolean `handled`, non-finite numbers, binary data) count as errors.
- **Camera/config:** direct `@app/camera` mutators are allowed inside `handleInput` (no rollback/transaction). The host wraps hook + native-default dispatch in `camera.with_continuous_input`, coalescing persistence and flushing at frame/wheel `Ended`; mutations made before an error remain and are not double-applied.
- **Errors:** a throw, timeout, or invalid result logs a rate-limited diagnostic (at most once per hook per 1000 ms of event time, with event sequence, reason, `event consumed`, and suppressed count), stops the hook chain, consumes the event, never runs the native default on top, and skips later hooks. The hook remains usable on later events. Manifest errors, missing `handleInput`, and initial compile failures are logged and skip/disable the unit without an error card.
- **Live source reload:** hook root/unit sources are polled each frame (same 200 ms periodic wake in a real window). A successful reload swaps the VM and manifest live and resets module state unless Rune's `saveHotState`/`loadHotState` is used; a failed compile/swap logs `hippocompass-host: input hook <id> reload failed for <dir>: ...`, keeps the last-good VM/manifest/state live, and does not retry the bad snapshot until a distinct edit. A missing `handleInput` after reload marks the unit non-dispatchable until a distinct source change adds it. An unreadable hooks root logs once per distinct error and keeps old units live; removing a unit directory drops it so native default resumes (or earlier hooks run). Idle unchanged polls never enter a hook VM.
- **Config:** hook scripts may subscribe to `config.changed`; valid config edits fire the signal into listeners (no listener means no VM entry).

### Live config changes

Edit `config.json` at the repository root (outside the script directory) while running. The host treats it as generic JSON and watches it live. The proof script reads:

- `proof.label`: non-empty string (truncated to 80 characters), default `"Hippocompass"`;
- `proof.accent`: `#RRGGBB` or `#RRGGBBAA`, default `"#4ade80"`;
- `proof.spinSeconds`: positive finite number clamped to `0.25..=60`, default `4`.

A valid change updates the label, accent color, and native spin loop immediately without reloading the script (press count and lifecycle state are preserved). Invalid or unreadable JSON keeps the last good config and logs once per distinct bad file text; a later valid edit recovers. A missing or invalid file at startup logs a warning and starts from `{}`. Override the config path with `HIPPOCOMPASS_CONFIG`. Valid config changes also fire `config.changed` into mounted content and hook scripts that registered a listener; scripts without a listener cause no VM entry.

### Persisted workspace view state

Default location: `state/workspace-view.json` at the repository root (gitignored). It stores only the schema version, camera center, and zoom (`{"schema_version":1,"center":[x,y],"zoom":z}`); viewport size is runtime-only and never persisted. Override with `HIPPOCOMPASS_STATE`.

Discrete camera commands persist immediately; continuous input (wheel through hooks or the native default, magnify, middle-button pan drag) coalesces writes and flushes at frame/gesture end (middle-button pan drag Up and wheel `Ended` flush; a cancelled/Escape drag restores the start center and flushes it). Camera commands issued through `@app/camera` during wheel input dispatch are wrapped in the continuous-input scope and coalesced; direct `@app/camera` commands outside input persist immediately. Writes go through a sibling temp file and rename. A missing state file falls back silently to center `(0, 0)`, zoom `1`; unreadable or invalid state falls back to the same defaults with a stderr notice.

## Launch from the desktop (dev)

Install a per-user desktop entry and launcher symlink (no sudo or system-wide changes):

```bash
packaging/install-dev-desktop.sh
```

The installer validates the entry, symlinks `~/.local/bin/hippocompass-dev-launch` to `packaging/hippocompass-dev-launch`, writes `${XDG_DATA_HOME:-~/.local/share}/applications/hippocompass-dev.desktop` (menu name **Hippocompass Dev (Thin Host)**), copies the icon to `${XDG_DATA_HOME:-~/.local/share}/icons/hicolor/scalable/apps/hippocompass.svg`, and refreshes desktop/icon caches when available. It replaces a stale `hippocompass-dev.desktop` but leaves the stable `hippocompass.desktop` and `hippocompass-launch` untouched.

`hippocompass-dev-launch` resolves its symlink back to the repo root, `cd`s there, and runs `cargo run --quiet -p hippocompass-host -- <args>` (or an executable `HIPPOCOMPASS_HOST_BIN` / `target/debug/hippocompass-host` when `cargo` is unavailable). When `scripts/proof/init.js` exists it appends `--tool <repo>/scripts/proof` unless a `--tool DIR`/`--tool=DIR` argument or non-empty `HIPPOCOMPASS_TOOL` is already set; all other arguments are forwarded unchanged. Desktop launches have no terminal, so their command and output go to `${XDG_STATE_HOME:-~/.local/state}/hippocompass/dev-launcher.log`; failures also print a diagnostic and send a `notify-send` notification when available.

Headless check from any directory:

```bash
~/.local/bin/hippocompass-dev-launch --tree /tmp/hippocompass-dev-tree.json
packaging/hippocompass-dev-launch --tree /tmp/hippocompass-dev-tree.json
```

Caveats: the wrapper needs a working Cargo/Rust toolchain and expects the checkout to stay at the path used by the installer (re-run the installer if you move it). The installer rejects a launcher path containing `%` (for example a `HOME` with `%`) because GLib-based desktop launchers cannot load `%` in `Exec`, even escaped. It defaults to the proof content whenever `scripts/proof/init.js` exists, so use `--tool`/`HIPPOCOMPASS_TOOL` to select a different tool, or run `cargo run -p hippocompass-host` directly for an empty workspace. Rune's headless flags only verify output; there is no window scripting.

## Test and headless verification

```bash
cargo test -p hippocompass-host
```

Rune's headless tooling flags work with the host; combine them with `--tool scripts/proof` (or `HIPPOCOMPASS_TOOL`) for proof content:

```bash
# Element tree JSON, rendered headlessly
cargo run -p hippocompass-host -- --tool scripts/proof --tree /tmp/hippocompass-tree.json

# Offscreen PNG (optional --at SECONDS, --scale N)
cargo run -p hippocompass-host -- --tool scripts/proof --snap /tmp/hippocompass.png

# Replay timestamped input events headlessly; can be paired with --tree/--snap
cargo run -p hippocompass-host -- --tool scripts/proof --script /tmp/hippocompass-events.json --tree /tmp/hippocompass-after.json

# Empty workspace check: only the three native layers (no tool/hooks: no content or hook VM)
cargo run -p hippocompass-host -- --tree /tmp/empty-tree.json

# Optional hooks root (each immediate subdirectory has hook.json + script sources)
cargo run -p hippocompass-host -- --hooks /tmp/hippocompass-hooks --tree /tmp/hooks-tree.json
```

Notes:

- `--tree OUT.json` writes the element tree with animated values as JSON; `--snap OUT.png` renders offscreen to a PNG; `--script FILE.json` replays Rune's timestamped input-event script without opening a window. These are Rune tooling flags, not host-defined flags.
- `--tool DIR`/`--tool=DIR` and `--hooks DIR`/`--hooks=DIR` are passed through as host extra args and can appear alongside Rune flags; CLI `--tool`/`--hooks` take precedence over `HIPPOCOMPASS_TOOL`/`HIPPOCOMPASS_HOOKS`. Run `cargo run -p hippocompass-host -- --help` for Rune's flag list.
- Default config/state paths resolve from the repository root (via the crate manifest location); relative `--tool scripts/proof` and `--hooks` paths resolve from your current working directory, so run from the repo root as shown.

### Fast content, native-wheel, native-drag, and hook checks (prebuilt host)

After building the host once (`cargo build -p hippocompass-host`), run the isolated checks without invoking Cargo again:

```bash
python3 scripts/dev/fast-content-check.py              # all 12 scenarios
python3 scripts/dev/fast-content-check.py --list       # names/descriptions, no binary needed
python3 scripts/dev/fast-content-check.py baseline press
python3 scripts/dev/fast-content-check.py native-wheel-zoom native-middle-drag-pan hook-handles hook-reload
```

The stdlib-only Python 3 harness runs `baseline`, `press`, `config-reload`, `source-reload`, `native-wheel-zoom`, `native-wheel-cancel`, `native-middle-drag-pan`, `hook-pass-through`, `hook-handles`, `hook-stateful`, `hook-error-consumes`, and `hook-reload` in fresh temporary workspaces (copied proof content, temp `config.json` and `HIPPOCOMPASS_STATE`, and a per-scenario temp hooks root via `HIPPOCOMPASS_HOOKS` for hook scenarios; it never touches repository or user config/state and clears inherited `HIPPOCOMPASS_TOOL`/`HIPPOCOMPASS_HOOKS`). It never invokes Cargo or builds Rust. It resolves the prebuilt binary from non-empty `HIPPOCOMPASS_HOST_BIN` (relative paths from the invocation directory), else `$CARGO_TARGET_DIR/debug/hippocompass-host` (relative `CARGO_TARGET_DIR` resolves from the repository root), else `<repo-root>/target/debug/hippocompass-host`; custom target triples need `HIPPOCOMPASS_HOST_BIN`. Pass scenario names to run a subset. Content scenarios mount no hooks and cover baseline rendering, press taps, live config reload, and live source reload. Native scenarios mount no tool or hooks and cover plain-wheel zoom-at-cursor with persisted state, equal opposite wheel cancellation with no drift, and mouse middle-button hold-drag panning with persisted state while primary drag, middle click without movement, and post-release no-button moves do not pan. Hook scenarios mount one temp hook unit and cover pass-through to the native default, handled direct camera zoom skipping the default, stateful pass-then-handle dispatch, error-after-mutation consuming the event without default double-application, and editing the temp hook source live (with proof content mounted) to prove hook source reload and changed wheel handling without rebuilding the host.

## Documentation

- [Documentation map](docs/index.md)
- [Architecture](docs/architecture.md)
- [Scripting boundary and proof/hook contracts](docs/scripting.md)
- [Roadmap and deferred ideas](docs/roadmap.md)
- [Target design (not implemented): RootScene, nodes, and input/tools](docs/design/index.md)
- [Promotion model](docs/promotion.md)
- [Agent guide](AGENTS.md)
