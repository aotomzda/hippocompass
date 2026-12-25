# Hippocompass

Hippocompass is a **thin, generic native Rune host** for a 2D world-space workspace with optional mounted **PsychoScript content** and optional **direct input hooks** (Milestones 1–2 implemented). The host owns the default `RootScene` with native `Camera`, `Background`, and `Grid` nodes, the camera/grid/background services, the native default wheel policy, the host input/tool layer and hold-left menu, narrow script capabilities, and content reload safety.

With no tool or hooks root selected, the workspace is native-only: the default `RootScene` has no `Content`, `Controller`, or `Element` nodes, no scripted tools, no content VM, and no hook VM or hook directory scan. The rendered view tree is exactly `editor.viewport` containing `editor.background` and `editor.grid`. Mounting is explicit via `--tool`/`HIPPOCOMPASS_TOOL` and `--hooks`/`HIPPOCOMPASS_HOOKS`.

Only `scripts/proof` provides proof content. The host and CLI never load a tool implicitly. (The opt-in dev desktop launcher `packaging/hippocompass-dev-launch` defaults to `--tool scripts/proof` when that entry exists; see [Launch from the desktop (dev)](#launch-from-the-desktop-dev).) Run commands from the repository root so relative paths such as `scripts/proof` resolve; default config/state paths are rooted at the repository root.

Current facts and contracts live in [Architecture](docs/architecture.md) and [Scripting](docs/scripting.md); decisions, rationale, and alternatives live in `.agents/notes/implemented/`. See [Documentation](#documentation).

## Quick start

### Empty workspace

```bash
cargo run -p hippocompass-host
```

The default `RootScene` exists with its native `Camera`, `Background`, and `Grid` nodes. No tool or hooks root is configured by default (`Paths.tool == None`, `Paths.hooks == None`), so no script VM exists and no hook directory is scanned. The host tool layer still provides built-in native tools: native wheel input drives the camera through the native default policy and mouse middle-button hold-drag pans natively. See [Architecture: Empty workspace invariant](docs/architecture.md#empty-workspace-invariant).

### Mount the proof content unit

```bash
cargo run -p hippocompass-host -- --tool scripts/proof
# or
HIPPOCOMPASS_TOOL=scripts/proof cargo run -p hippocompass-host
```

`--tool DIR` and `--tool=DIR` are accepted; explicit CLI wins over `HIPPOCOMPASS_TOOL`, and empty env values are ignored. The proof mounts as a `Content` node under `RootScene` after the default native nodes. Its visual is a scene tree of sixteen content-owned `Element` nodes under the `Content` node: `enter()` instances a script-level `cardScene` descriptor via `attachCard` twice as scripted card root Elements (stored export `renderCard`, `script: "card.js"`) for the original card and the identical copy below it (offset `184`), and each card root's own node VM attaches seven plain child Elements (`renderSpinner`, `renderPress`, `renderLabel`, `renderStopwatch`, `renderBackgroundToggle`, `renderSync`, `renderStop`) under itself and renders them. The content `render(view)` stays an empty `@rune/ui` root; `card.js` preserves the original `proof.*`/`proof.copy.*` keys, world pins, roles, labels, native spin loops, and independent counters, with taller `420 x 164` cards and a bottom control row. All sixteen Elements carry content-supplied bounds and `proof-cards` plus per-card groups; each card root defaults to `pause: { mode: "full", timeoutMs: 0 }`, so an off-screen card's subtree is culled and its node VM/timer stopped until it becomes visible again, while its background-logic toggle switches that card root to `render` (`timeoutMs: 0`: still culled off-screen, logic/timer keep running). Content `init.js` declares `time-sync` and `time-stop` on both card roots and connects cross-card `onTimeSync`/`onTimeStop` handlers through `@app/signals`; manual and group ops remain available in `@app/nodes` without extra UI.

Each proof card has a **Press proof** button that increments only its own counter and label through its card node VM, a native spinning accent tile, a label configured by `config.json`, a 100 ms tick-accumulated **stopwatch** (`M:SS.t`, frozen while the card node VM is logic-paused), a **Background logic** toggle (`BG logic ON`/`BG logic OFF`, switching that card root between `full` and `render` pause; default OFF = `full`), a **Sync** button that starts a cross-card `time-sync` request/reply exchange through `@app/signals` so both cards adopt the larger elapsed time without losing progress, and a **Stop**/**Start** toggle button (`proof.stop`/`proof.copy.stop`) that stops both 100 ms timer intervals through the separate cross-card `time-stop` signal on first press and resumes both from their frozen elapsed values on the next press from either card. The stopwatch freezes when its card is off-screen under full pause (creating lag), keeps running under render mode, and both cards converge on Sync without changing stopped/running state; toggling background logic never restarts a stopped timer or stops a running one. A stationary primary-mouse hold (350 ms, at most 6 pt movement) anywhere in the workspace, including over the button, opens the host-owned placeholder menu (`editor.menu`); releasing keeps it open and suppresses the held proof press. Item clicks log `tool:menu:item1`/`tool:menu:item2` and close the menu; an outside primary press closes it passively. The proof renders no `proof.surface` or `proof.menu`.

Input follows the native host rules: plain vertical wheel zooms at the cursor, trackpad/touch/precise scroll, Shift/Alt-modified wheel, or horizontal-dominant scroll pans, trackpad magnify zooms at the pointer, and mouse middle-button hold-drag pans (cancel/Escape restores the start center; middle click without movement is a no-op). Primary drag is reserved for content/interaction; right/secondary/other buttons and touch/stylus/pen drags do not pan. With a hooks root mounted, active scripted tools run first; hooks run before the native default, which applies once only while `navigation` is active and no hook consumes the event. Full rules: [Scripting](docs/scripting.md) and [Architecture](docs/architecture.md).

### Hot reload

#### Mounted content (`scripts/proof`)

Edit `scripts/proof/init.js` or `scripts/proof/card.js` while the host is running. The host scans the tool source directory on the 200 ms watch cadence (`content::WATCH_INTERVAL`, at most once per interval of host frame-clock time, shared with config and hook source scans) and reloads when its source snapshot changes (script files and `.json` files under the directory, excluding `.d.ts`). Intervening frames do not read files; a real window wakes periodically through `Tx::wake_after`, and headless frame time advancement drives the scans.

- The mounted content is a real `Content` node; `ContentUnit::load` does not auto-run `enter`/`ready`. Node lifecycle drives script `enter`/`ready` on attach and `exit` on unmount/detach (never on reload). Unmount/detach removes the content-owned Elements and disposes the card node VMs before content `exit`. `RootScene`, default nodes, and the `Content` node keep their ids across reloads.
- The new VM runs top-level code, then `loadHotState(saved)` if the old VM exported `saveHotState`. A successful reload commits the new generation (removing old-generation controllers, elements, node VMs, scripted tools, and stale queued controller/element events, then rerunning `enter`/`ready`). `exit` is not called on reload. The proof's two card root Elements, their fourteen child Elements, the two card node VMs (whose `exit` clears timers), and `time-sync`/`time-stop` declarations/connections are removed with the old generation; the next `enter()` attaches new-generation card roots/children and fresh signal declarations/connections with the carried press counts, stopwatch elapsed times, background-logic flags, and stopped flags (new node ids/keys), and the new node VMs initialize local counts/elapsed/modes/stopped from the root props. `saveHotState()` reads the current counts from the old card root props and stopwatch `elapsedMs`/toggle `enabled`/stop `stopped` from the card subtree props and returns `{ presses, copyPresses, stopwatchMs, copyStopwatchMs, backgroundLogic, copyBackgroundLogic, stopped, copyStopped }`; hot state and camera state survive successful reloads, while legacy/missing fields (for example a `{ presses }` hot state or missing `stopped`/`copyStopped`) preserve present fields and default the absent ones to 0/false. Restored stopped cards attach without a running interval.
- Failed reloads and failed error-card candidates roll back candidate controllers/elements/node VMs/tools/events, `Background`/`Grid` state, editor session, and candidate camera pose without persisting; when a last-good generation exists it stays live (including its Elements and card node VMs). Failed initial starts attach the `Content` node in error-card state with `script_live = false` (`enter`/`ready` do not run, no Elements or card node VMs exist); a fixed source reload recovers. Bad snapshots are not retried until a distinct source edit.
- Syntax/compile errors log `content reload failed` and keep the old VM/content live. Error cards render in screen space; the card's **Reload** button reconciles through the same commit/rollback accounting. Optional lifecycle/hot-state exports are quiet no-ops when absent.

Full reload and generation transaction rules: [Scripting: Reload generation transactions](docs/scripting.md#reload-generation-transactions).

#### Native wheel default and retired controller

Wheel policy is native Rust in `crates/host/src/input.rs` (`apply_wheel_default`, `wheel_zoom_factor`); the dispatch path and formula are documented in [Scripting: Native wheel default](docs/scripting.md#native-wheel-default). There is no disk-loaded controller, no `--workspace`/`HIPPOCOMPASS_WORKSPACE`, no controller VM, and no duplicate native fallback. The retired controller is archived non-live at [`scripts/archive/workspace-controller/`](scripts/archive/workspace-controller/README.md) (source snapshot + provenance) and is never loaded, mounted, embedded, polled, watched, or used as a fallback by the host, build, tests, launchers, or runtime paths. See [Promotion](docs/promotion.md).

#### Optional direct input hooks (`--hooks` / `HIPPOCOMPASS_HOOKS`)

Input hooks are opt-in. Select a hooks root with `--hooks DIR`/`--hooks=DIR` or `HIPPOCOMPASS_HOOKS=DIR` (explicit CLI wins; empty env ignored). With no hooks root (`Paths.hooks == None`, the default), there are zero hook VMs and no hook directory scan.

A hooks root has one immediate subdirectory per hook unit, each with `hook.json` and script sources (same recursive snapshot rules as content: `.js`/`.jsx`/`.ts`/`.tsx` excluding `.d.ts`, plus `.json`, including `hook.json`; keep live config outside hook unit directories):

```json
{"schema_version": 1, "id": "wheel-shake", "priority": 0, "points": ["wheel"]}
```

`schema_version` must be numeric `1`, `id` non-empty, `priority` a signed integer, and `points` a non-empty unique array of supported point names (currently only `"wheel"`). Each unit is one invisible PsychoScript VM (`with_ui(false)`, separate from `RootScene`/rendered layers, no render/lifecycle/hot-state contract or error card) with only `@app/camera` and `@app/config`. It exports `handleInput(event)`:

```js
const camera = require("@app/camera");

module.exports = {
  handleInput(event) {
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
```

On wheel input, active scripted tools run first, then active hooks in ascending `priority` and lexicographic `id`; the first handled result consumes and skips the native default, falsy results pass through to the native default once when `navigation` is active, and errors/invalid results consume without native default or later hooks with rate-limited diagnostics. Successful source reloads swap VM/manifest live; failed reloads keep the last-good VM/manifest/state and are not retried until a distinct edit. When `navigation` is inactive, hooks still run with no native fallback. Full manifest, envelope, result, error, and reload contract: [Scripting: Direct input hooks](docs/scripting.md#direct-input-hooks).

### Live config changes

Edit `config.json` at the repository root (outside the script directory) while running. The host treats it as generic JSON and scans it live on the 200 ms watch cadence (shared with content and hook source scans); proof-specific keys are read only by `scripts/proof/init.js`:

- `proof.label`: non-empty string (truncated to 80 characters), default `"Hippocompass"`;
- `proof.accent`: `#RRGGBB` or `#RRGGBBAA`, default `"#4ade80"`;
- `proof.spinSeconds`: positive finite number clamped to `0.25..=60`, default `4`.

A valid change updates both card root Elements and their seven child Elements through content `@app/nodes.setElement` from snapshot props (root `label`/`accent`/`spinSeconds`, spinner `accent`/`spinSeconds`, press `accent`, label `label`, background-toggle `accent`, sync `accent`, stop `accent`; the stopwatch props/elapsed are untouched) immediately without reloading the script; both press counts, stopwatch elapsed times, toggle states, and stopped states are preserved and updates apply even while a card node VM is logic-paused/off-screen (rendering stays culled until visible). Invalid or unreadable JSON keeps the last good config and logs once per distinct bad text; a missing/invalid file at startup warns and starts from `{}`. Override with `HIPPOCOMPASS_CONFIG`. Valid changes also fire `config.changed` into content, awake (non-logic-paused) node VMs, and hook listeners (no listener means no VM entry). See [Scripting: `@app/config` capability](docs/scripting.md#appconfig-capability).

### Persisted workspace view state

Default: `state/workspace-view.json` at the repo root (gitignored), schema version `1` with only `center` and `zoom`; viewport size is runtime-only and never persisted. Override with `HIPPOCOMPASS_STATE`. Discrete camera commands persist immediately; continuous input coalesces writes and flushes at frame/gesture end (wheel/magnify `Ended`, pan/tool-drag Up). Candidate VM boots defer and suppress persistence; failed candidates restore the baseline without writing, successful commits flush when the last scope ends. Writes use a sibling temp file and rename; missing state falls back silently to center `(0,0)`/zoom `1`, unreadable/invalid falls back with a stderr notice. Details: [Architecture: Persistence](docs/architecture.md#persistence).

### Drawing performance diagnostics (opt-in)

`HIPPOCOMPASS_DRAW_LOG` enables an observational host-side drawing monitor; it is off by default and changes no drawing, geometry, redraw, input, config, or persistence behavior. It never writes to `state/`, `State::logs()`, or a default log file:

- unset, empty, or `0`: disabled (zero timing/allocation/I/O work in the host hooks);
- `1` or `stderr`: print diagnostic lines to stderr (flushed per line);
- any other non-empty value: append to that file path, creating it if absent (paths are used as given; parent directories are not created and there is no rotation). A file open/write failure prints one bounded warning to stderr and disables monitoring.

```bash
# Terminal: watch per-stroke and ~1 s rolling summaries on stderr
HIPPOCOMPASS_DRAW_LOG=stderr cargo run -p hippocompass-host

# Capture to a file, e.g. for a desktop launcher with no terminal
HIPPOCOMPASS_DRAW_LOG=/tmp/hippocompass-draw.log cargo run -p hippocompass-host -- --tool scripts/proof
HIPPOCOMPASS_DRAW_LOG=/tmp/hippocompass-draw.log ~/.local/bin/hippocompass-dev-launch
```

Each stroke emits one `hippocompass-host: draw-monitor: stroke ...` line: a `commit` line on the next ink build that renders the finished stroke (so final raw/filtered/segment/flattened counts are accurate, with enabled-only final geometry computed if the new stroke is culled/off-build), or a `cancel` line immediately at cancellation (final geometry counts for the canceled stroke are computed at cancellation on the enabled monitoring path rather than reported stale/zero). Fields report the stroke id, outcome, duration, delivered pointer/drag events, accepted and ignored samples (duplicates/non-finite), final geometric point counts, pointer rate, and the build count plus smoothing/flatten+stroke/total-ink timings observed for that stroke. Build point counts describe the ink content actually rendered in that view (visible strokes; cached layers reuse stored count metadata on hits rather than reporting zero), while timings measure only work actually performed on that build (cache hits add zero smoothing/flatten work). Roughly once per second, only on a later ink build after the window elapses (no extra timer or wake), a `rolling` line summarizes build cadence (interval avg/max, builds/sec), active vs idle builds, stage/view timing averages and maxima, peak/summed stroke and point counts, redraw-cause counts (`drag-input`, `poll-drawing-revision`, both, and `other`) to expose one-vs-two redraws per pointer move, and ink-layer cache counts (`completed_hits`/`completed_misses`, `active_hits`/`active_misses`). Output is diagnostic and not a stable API.

The monitor measures host-side work only (smoothing, path mapping/flattening/stroking, ink/view build time); it cannot attribute Rune GPU/paint time. If host timings stay small while drawing still feels laggy, downstream paint/input is the remaining suspect. Full metrics, format examples, and hook points: [Architecture: Drawing performance diagnostics](docs/architecture.md#drawing-performance-diagnostics).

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

The in-process suite currently has 239 tests: integration tests across `camera`, `content`, `extensions`, `extensions_tools`, `extensions_generation`, `input_default`, `input_gestures`, `input_hooks`, `nodes`, `tools`, and `workspace`, plus the camera unit test.

Rune's headless tooling flags work with the host; combine them with `--tool scripts/proof` (or `HIPPOCOMPASS_TOOL`) for proof content:

```bash
# Element tree JSON, rendered headlessly
cargo run -p hippocompass-host -- --tool scripts/proof --tree /tmp/hippocompass-tree.json

# Offscreen PNG (optional --at SECONDS, --scale N)
cargo run -p hippocompass-host -- --tool scripts/proof --snap /tmp/hippocompass.png

# Replay timestamped input events headlessly; can be paired with --tree/--snap
cargo run -p hippocompass-host -- --tool scripts/proof --script /tmp/hippocompass-events.json --tree /tmp/hippocompass-after.json

# Empty workspace check: view emits viewport/background/grid; default RootScene has Camera/Background/Grid nodes; no Content/Controller/Element nodes or script VM
cargo run -p hippocompass-host -- --tree /tmp/empty-tree.json

# Optional hooks root (each immediate subdirectory has hook.json + script sources)
cargo run -p hippocompass-host -- --hooks /tmp/hippocompass-hooks --tree /tmp/hooks-tree.json
```

Notes:

- `--tree OUT.json` writes the element tree with animated values as JSON; `--snap OUT.png` renders offscreen to a PNG; `--script FILE.json` replays Rune's timestamped input-event script without opening a window. These are Rune tooling flags, not host-defined flags.
- `--tool DIR`/`--tool=DIR` and `--hooks DIR`/`--hooks=DIR` are passed through as host extra args and can appear alongside Rune flags; CLI `--tool`/`--hooks` take precedence over `HIPPOCOMPASS_TOOL`/`HIPPOCOMPASS_HOOKS`. Run `cargo run -p hippocompass-host -- --help` for Rune's flag list.
- Default config/state paths resolve from the repository root (via the crate manifest location); relative `--tool scripts/proof` and `--hooks` paths resolve from your current working directory, so run from the repo root as shown.

### Fast content, native-input, host-menu, node/tool, and hook checks (prebuilt host)

After building the host once (`cargo build -p hippocompass-host`), run the isolated checks without invoking Cargo again:

```bash
python3 scripts/dev/fast-content-check.py              # all 15 scenarios
python3 scripts/dev/fast-content-check.py --list       # names/descriptions, no binary needed
python3 scripts/dev/fast-content-check.py baseline press
python3 scripts/dev/fast-content-check.py native-wheel-zoom native-middle-drag-pan node-controller scripted-tool hold-left-menu hook-handles hook-reload
```

The stdlib-only Python 3 harness runs these 15 scenarios in fresh temporary workspaces (copied proof content, temp `config.json` and `HIPPOCOMPASS_STATE`, and a per-scenario temp hooks root via `HIPPOCOMPASS_HOOKS` for hook scenarios; it never touches repository or user config/state and clears inherited `HIPPOCOMPASS_TOOL`/`HIPPOCOMPASS_HOOKS`): `baseline`, `press`, `config-reload`, `source-reload`, `native-wheel-zoom`, `native-wheel-cancel`, `native-middle-drag-pan`, `node-controller`, `scripted-tool`, `hold-left-menu`, `hook-pass-through`, `hook-handles`, `hook-stateful`, `hook-error-consumes`, and `hook-reload`. It never invokes Cargo or builds Rust. It resolves the prebuilt binary from non-empty `HIPPOCOMPASS_HOST_BIN` (relative paths from the invocation directory), else `$CARGO_TARGET_DIR/debug/hippocompass-host` (relative `CARGO_TARGET_DIR` resolves from the repository root), else `<repo-root>/target/debug/hippocompass-host`; custom target triples need `HIPPOCOMPASS_HOST_BIN`. Pass scenario names to run a subset.

Content scenarios mount no hooks and cover baseline rendering of both 16-Element proof cards (all keys/paths, bounds/rects including card width 420 and height 164 and copy offset 184, labels, buttons, stopwatch `0:00.0`, `BG logic OFF` toggle, `Sync` button, `Stop timer` button with `Stop` text), independent original/copy press taps, live config edits for both cards including toggle/sync/stop accents, and live source reload of the card node-VM script (`card.js`) with press labels/counts and controls preserved. Native scenarios mount no tool or hooks and cover plain-wheel zoom-at-cursor with persisted state, equal opposite wheel cancellation with no drift, and mouse middle-button hold-drag panning with persisted state while primary drag, middle click without movement, and post-release no-button moves do not pan. `node-controller` and `scripted-tool` replace the temp copy's `init.js` with source exercising `@app/nodes` controller commands (background fill override and hidden grid) and a scripted `@app/tools` handler that consumes wheel input without moving the camera. `hold-left-menu` mounts proof content and drives a timed mouse hold/release/item tap to verify the host-owned menu, held-press suppression, and menu-item closing. Hook scenarios mount a temp hook unit and cover pass-through to the native default, handled direct camera zoom skipping the default, stateful pass-then-handle dispatch, error-after-mutation consuming the event without default double-application, and editing the temp hook source live (with proof content mounted) to prove hook source reload and changed wheel handling without rebuilding the host.

Design rationale and evidence for the harness are recorded in the [isolated prebuilt-host headless harness note](.agents/notes/implemented/testing/2026-12-22-isolated-prebuilt-headless-harness.md).

## Bootstrap a project's OpenCode workflow (contributors)

Contributors can install the portable OpenCode workflow assets into another project checkout with:

```bash
scripts/bootstrap-project.sh <target-dir>
scripts/bootstrap-project.sh --no-gitignore <target-dir>  # keep generated live files trackable
```

The script requires one explicit existing target directory (it never defaults to the current directory). Its source is the dormant `templates/project/` tree, whose mapped source names are never auto-loaded while developing hippocompass. It maps `AGENTS.src.md` to `<target>/AGENTS.md` (a generic project-instructions skeleton), installs `.opencode/opencode.jsonc` (portable `default_agent: "primary"`, sudo-deny/pkexec-allow permissions, and Code Mode/subagent flags only; no providers, model pins, MCP/LSP paths, warming, or plugins), and merges `.opencode/agents/` (`primary`, `planner`, `executor`, `builder`, `reviewer` with role workflows, modes, colors, and permissions preserved and no `model` pins, so agents inherit the contributor's model) plus `.opencode/skills/agent-notes/` and `.opencode/skills/repo-checks/` (with bundled scripts/templates; repo-checks examples use repo-relative paths). No `hex` skill, command files, `/adopt-principles` command, or fabricated notes are shipped; the script replaces that command's role. The script creates `<target>/.agents/notes/` if missing but does not create status/category placeholder directories or starter notes.

After copying mapped files, the script appends only missing `/.opencode/` and `/AGENTS.md` patterns under a marked block in `<target>/.gitignore` (creating it if absent, preserving existing entries/comments, and separating a missing trailing newline) so generated live `.opencode/` and root `AGENTS.md` are ignored by default; `.agents/notes/` is not ignored. Pass `--no-gitignore` to skip modifying `.gitignore` and keep generated live files trackable; the completion output reports the skip.

Before overwriting `AGENTS.md`, `.opencode/opencode.jsonc`, or matching agent/skill files, the script backs up every existing mapped item it replaces to sibling `<target>.backup-<timestamp>/` preserving relative paths (created only when something is replaced; collision-safe suffix); an existing `.gitignore` that will be modified is included in that backup. Existing symlinks anywhere under the mapped `.opencode/agents/` or `.opencode/skills/` destination trees are rejected before writing so installation never follows links outside the target. Unrelated target files, unrelated skills/agents, and existing target notes are preserved. The script performs no git operations and writes only inside the target and its sibling backup.

OpenCode combines global and project `AGENTS.md` instructions rather than overriding the global file, so the generated project `AGENTS.md` states that project rules take precedence on conflict as guidance only, not as a technical override of a contributor's global instructions. Project `.opencode` configuration and same-ID skills use project precedence where OpenCode defines it.

## Documentation

- [Documentation map](docs/index.md)
- [Architecture](docs/architecture.md)
- [Scripting boundary, capabilities, hooks, tools, and reload](docs/scripting.md)
- [Roadmap, deferred items, and open rationale questions](docs/roadmap.md)
- [History (completed Milestones 1–2)](docs/history.md)
- [Changelog](docs/changelog.md)
- [Promotion process and current status](docs/promotion.md)
- [Wheel zoom fix audit (historical report)](docs/reports/wheel-zoom-fix-audit.html)
- [Archived workspace controller (non-live)](scripts/archive/workspace-controller/README.md)
- [Agent guide](AGENTS.md)
- [Docs editing rules](docs/AGENTS.md)
- Decision notes: `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md` (no global index; frontmatter `scope` is the index).

## Credits

### Dependencies and tools

- [Rune](https://github.com/anomalyco/rune): GPU-rendered native Rust UI framework with a retained element tree, layout, animation, and headless tooling. `rune` and `rune-psychoscript` are pinned in lockstep to the temporary fork [aotomzda/rune](https://github.com/aotomzda/rune) at rev `e245bf978c86a4fd49fdd334ac92cc0a690d16c1` (`fix/node-vm-frame-clock`); see the [Rune fork lockstep note](.agents/notes/implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md).
- [PsychoScript](https://github.com/anomalyco/psychoscript): pure-Rust JavaScript/TypeScript runtime and sandboxed bytecode VM, used through the `rune-psychoscript` crate from the same Rune fork pin.
- [serde_json](https://github.com/serde-rs/json): JSON parsing and serialization for host config/state, node snapshots, and script payloads.
- [Rust](https://www.rust-lang.org/) and [Cargo](https://doc.rust-lang.org/cargo/): host language and build/test toolchain.
- [Python 3](https://www.python.org/) standard library: the isolated prebuilt-host check harness (`scripts/dev/fast-content-check.py`).

### References

Design and agent-workflow references (project references in `.opencode/opencode.jsonc`); none are runtime dependencies.

- [Godot Engine documentation](https://github.com/godotengine/godot-docs): node/scene-tree, instancing, tag-style groups, and subtree pause semantics behind the Element scene model; see [host-managed node runtime](.agents/notes/implemented/architecture/2026-12-24-host-managed-node-runtime.md) and [proof card element scene](.agents/notes/implemented/architecture/2026-12-24-proof-card-element-scene.md).
- [Excalidraw](https://github.com/excalidraw/excalidraw): freehand stroke data model (raw samples and pressures, style, atomic stroke commit) behind host drawing; see [host draw operations](.agents/notes/implemented/architecture/2026-12-25-host-draw-operations.md).
- [Hex](https://github.com/anomalyco/hex): screen annotation and freehand drawing reference (Rune-implemented ink smoothing/annotation).
- [Code Mode](https://anoma.ly/notes/codemode): agent tool-execution reference (local copy at [`.opencode/references/codemode/README.md`](.opencode/references/codemode/README.md)).

## License

Hippocompass is licensed under the MIT License. See [LICENSE](LICENSE).
