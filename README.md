# Hippocompass (Milestone 1 thin Rune host)

Hippocompass M1 is a **thin, generic native Rune host** for a 2D world-space workspace with an optional mounted **PsychoScript content unit**. It proves:

- an empty workspace keeps `World` empty (no content VM) and renders only native infrastructure, while one default invisible, disk-loaded workspace-controller PsychoScript VM (source-polled and hot-reloaded live, separate from `World`) owns workspace wheel input policy;
- a native camera service drives pan/zoom-at-cursor/fit/focus/reset, with view state persisted in a plain local JSON file;
- a screen-space background and adaptive world-aligned grid work without content scripts;
- a default disk-loaded workspace controller (`scripts/workspace/init.js`, source dir overridable via `HIPPOCOMPASS_WORKSPACE`/`--workspace` and hot-reloaded live) owns wheel policy (plain vertical wheel zooms at the cursor with a symmetric exponential factor, so equal opposite deltas cancel; trackpad/touch scroll, Shift/Alt, or horizontal-dominant scroll pans) with a minimal native fallback if the controller cannot handle input (initial missing/unreadable/compile failure, no listener, or a listener throw before changing the camera); a failed live reload keeps the last-good controller live;
- explicit content mounting, native UI rendering under the camera transform, hot reload with in-memory hot state, syntax-error retention/recovery, and framework error-card reload reconciliation;
- generic live config reload and narrow host capabilities (`@app/camera`, `@app/config` for content; controller-only `@app/input`).

Only `scripts/proof` provides proof content. The host and CLI never load a tool implicitly; mounting is always explicit via `--tool`/`HIPPOCOMPASS_TOOL`. (The opt-in dev launcher `packaging/hippocompass-dev-launch` is the one exception: it defaults to `--tool scripts/proof` when that entry exists; see [Launch from the desktop (dev)](#launch-from-the-desktop-dev).) Run commands from the repository root so relative paths such as `scripts/proof` resolve; default config/state paths are rooted at the repository root.

## Quick start

### Empty workspace

```bash
cargo run -p hippocompass-host
```

The tree is exactly `editor.viewport` containing `editor.background` and `editor.grid`; `World` is empty and there is no content VM, content layer, panel, toolbar, HUD, or overlay. One default invisible workspace-controller VM owns wheel input policy and never renders. Its source directory is `scripts/workspace` (`scripts/workspace/init.js`) by default: the host loads it from disk at startup and polls it live for source changes (override with `HIPPOCOMPASS_WORKSPACE` or `--workspace DIR`/`--workspace=DIR`; explicit CLI wins over env).

### Mount the proof content unit

```bash
cargo run -p hippocompass-host -- --tool scripts/proof
# or
HIPPOCOMPASS_TOOL=scripts/proof cargo run -p hippocompass-host
```

`--tool DIR` and `--tool=DIR` are accepted (explicit CLI wins over `HIPPOCOMPASS_TOOL=`; empty env values are ignored). Host/CLI mounting is always explicit; only the opt-in dev desktop wrapper below defaults to proof content when present. Plain vertical wheel zooms at the cursor (negative `dy` zooms out, positive zooms in); trackpad/touch or precise scroll, Shift/Alt-modified wheel, and horizontal-dominant wheel pan; Ctrl/Cmd plain vertical wheel still zooms at the pointer; trackpad magnify/pinch zooms at the pointer; primary drag pans. If the workspace controller cannot handle input (initial missing/unreadable directory, compile failure, no listener, or a listener error before changing the camera), a minimal native fallback applies the same default wheel policy so the workspace stays usable; a listener that already changed the camera before throwing is not double-applied. The proof card has a **Press proof** button that increments its counter, a native spinning accent tile, and a label configured by `config.json`.

### Hot reload

#### Mounted content (`scripts/proof`)

Edit `scripts/proof/init.js` while the host is running. The host polls the tool source directory on each frame (with a 200 ms periodic wake in a real window) and reloads when its source snapshot changes (script files and `.json` files under the tool directory, excluding `.d.ts`).

- The new VM runs top-level code, then `loadHotState(saved)` if the old VM exported `saveHotState`; the host then reruns optional `enter` and `ready` in order. `exit` is not called on reload.
- Hot state (in the proof, `{ presses }`) and the camera are preserved across successful reloads.
- A syntax/compile error or failed swap keeps the old VM, rendered content, and state running and logs the failure. The bad snapshot is recorded, so idle frames do not retry or log repeatedly; the next distinct source edit reloads and recovers.
- An initial compile failure shows Rune's error card; fix the source to recover. The error card's **Reload** button is also reconciled into the same lifecycle/reload accounting. Error cards render in screen space, not under the camera transform.
- Optional lifecycle exports (`enter`, `ready`, `exit`, `saveHotState`, `loadHotState`) that are absent are quiet no-ops.

#### Default workspace controller (`scripts/workspace`)

The host loads the default controller from disk at startup from `scripts/workspace` (`scripts/workspace/init.js`) and polls its source directory on each frame (same 200 ms periodic wake in a real window) for live source changes. Override the source directory with `HIPPOCOMPASS_WORKSPACE=DIR` or `--workspace DIR`/`--workspace=DIR` (explicit CLI wins over the environment; empty env values are ignored).

- A successful reload compiles the changed snapshot and swaps the controller VM and top-level listener live (same recursive snapshot rules: `.js`/`.jsx`/`.ts`/`.tsx` excluding `.d.ts`, plus `.json`; keep live config files outside the controller directory). Camera pose, persisted view state, and the native view are preserved; the controller has no render or lifecycle/hot-state exports and no error card, and stays invisible (`with_ui(false)`, separate from `World`).
- A compile or swap failure logs `workspace controller reload failed for <dir>: ...` and keeps the last-good VM, listener, and wheel policy live; the failed snapshot is recorded and not retried until a distinct source edit can recover live.
- An unreadable controller directory logs once per distinct error and keeps the old VM live. An initial missing/unreadable directory or compile/start failure logs the directory error when applicable plus `workspace controller failed to start: ...`, leaves the controller not live, and lets the minimal native wheel fallback keep input usable; a later readable valid source can recover live. Idle polls with unchanged sources do not enter the controller VM.
- Listener exceptions are logged and never trigger a duplicate fallback after the listener has already changed the camera; the view stays exactly three native layers with no tool mounted.

### Live config changes

Edit `config.json` at the repository root (outside the script directory) while running. The host treats it as generic JSON and watches it live. The proof script reads:

- `proof.label`: non-empty string (truncated to 80 characters), default `"Hippocompass"`;
- `proof.accent`: `#RRGGBB` or `#RRGGBBAA`, default `"#4ade80"`;
- `proof.spinSeconds`: positive finite number clamped to `0.25..=60`, default `4`.

A valid change updates the label, accent color, and native spin loop immediately without reloading the script (press count and lifecycle state are preserved). Invalid or unreadable JSON keeps the last good config and logs once per distinct bad file text; a later valid edit recovers. A missing or invalid file at startup logs a warning and starts from `{}`. Override the config path with `HIPPOCOMPASS_CONFIG`. The default workspace controller also has `@app/config` available but registers no `config-changed` listener, so valid config changes do not enter its VM.

### Persisted workspace view state

Default location: `state/workspace-view.json` at the repository root (gitignored). It stores only the schema version, camera center, and zoom (`{"schema_version":1,"center":[x,y],"zoom":z}`); viewport size is runtime-only and never persisted. Override with `HIPPOCOMPASS_STATE`.

Discrete camera commands persist immediately; continuous input (wheel through the controller or native fallback, magnify, drag) coalesces writes and flushes at frame/gesture end (drag Up and wheel Ended flush). Camera commands issued through `@app/camera` during wheel input dispatch are coalesced as continuous input; direct `@app/camera` commands outside input persist immediately. Writes go through a sibling temp file and rename. A missing state file falls back silently to center `(0, 0)`, zoom `1`; unreadable or invalid state falls back to the same defaults with a stderr notice.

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

# Empty workspace check: only the three native layers (invisible controller, no content VM)
cargo run -p hippocompass-host -- --tree /tmp/empty-tree.json

# Explicit controller source directory (same as default; loaded from disk and hot-reloaded live)
cargo run -p hippocompass-host -- --workspace scripts/workspace --tree /tmp/controller-tree.json
```

Notes:

- `--tree OUT.json` writes the element tree with animated values as JSON; `--snap OUT.png` renders offscreen to a PNG; `--script FILE.json` replays Rune's timestamped input-event script without opening a window. These are Rune tooling flags, not host-defined flags.
- `--tool DIR`/`--tool=DIR` and `--workspace DIR`/`--workspace=DIR` are passed through as host extra args and can appear alongside Rune flags; CLI `--tool`/`--workspace` take precedence over `HIPPOCOMPASS_TOOL`/`HIPPOCOMPASS_WORKSPACE`. Run `cargo run -p hippocompass-host -- --help` for Rune's flag list.
- Default config/state/workspace-controller paths resolve from the repository root (via the crate manifest location); the relative `--tool scripts/proof` and `--workspace scripts/workspace` paths resolve from your current working directory, so run from the repo root as shown.

### Fast content and workspace-controller checks (prebuilt host)

After building the host once (`cargo build -p hippocompass-host`), run the isolated checks without invoking Cargo again:

```bash
python3 scripts/dev/fast-content-check.py              # all 7 scenarios
python3 scripts/dev/fast-content-check.py --list       # names/descriptions, no binary needed
python3 scripts/dev/fast-content-check.py baseline press
python3 scripts/dev/fast-content-check.py controller-wheel-zoom controller-reload
```

The stdlib-only Python 3 harness runs `baseline`, `press`, `config-reload`, `source-reload`, `controller-wheel-zoom`, `controller-wheel-cancel`, and `controller-reload` in fresh temporary workspaces (copied proof content and workspace controller, temp `config.json`, and `HIPPOCOMPASS_STATE`; controller runs load the temp controller copy via `HIPPOCOMPASS_WORKSPACE`; it never touches repository or user config/state). It never invokes Cargo or builds Rust. It resolves the prebuilt binary from non-empty `HIPPOCOMPASS_HOST_BIN` (relative paths from the invocation directory), else `$CARGO_TARGET_DIR/debug/hippocompass-host` (relative `CARGO_TARGET_DIR` resolves from the repository root), else `<repo-root>/target/debug/hippocompass-host`; custom target triples need `HIPPOCOMPASS_HOST_BIN`. Pass scenario names to run a subset. Content scenarios cover baseline rendering, press taps, live config reload, and live source reload; controller scenarios run against an empty workspace and cover plain-wheel zoom-at-cursor with persisted state, equal opposite wheel cancellation with no drift, and editing the temp controller source (`WHEEL_POINTS_PER_ZOOM_UNIT` 200 to 100) to prove live reload and the new wheel policy without rebuilding the host.

## Documentation

- [Documentation map](docs/index.md)
- [Architecture](docs/architecture.md)
- [Scripting boundary and proof contract](docs/scripting.md)
- [Roadmap and deferred ideas](docs/roadmap.md)
- [Agent guide](AGENTS.md)
