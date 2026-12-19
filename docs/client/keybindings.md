# Keyboard, modes, and commands

Hippocompass uses Vim-style modal keybindings in the Rune client. Pure rules
live in `crates/client/src/core/keymap.rs` (modes, panels, Normal-mode key
mapping, Plex/transcript step helpers, status labels) and
`crates/client/src/core/commands.rs` (native command catalog, multi-key
leader lookup/state, palette filtering/selection, 1500 ms leader timeout).
Read-aloud state transitions and voice-picker reducer rules live in the client
reducer with pure plain-text helpers in `crates/client/src/core/speech.rs`,
shared `hippocompass-core::voice` catalog/label/order/preview-sample rules,
and device JSON config rules (`crates/client/src/core/config.rs`). The
imperative shell (`shell/app.rs`, `shell/reload.rs`, `shell/view.rs`,
`shell/config.rs`, `shell/preview_cache.rs`, and the speech/backend runtime)
captures window keys (including picker list/search-mode focus and routing),
spawns the dev-reload helper, renders the palette, mode indicator, picker
modal, and focus/selection outlines, and owns the device config file and
device preview cache.

Related: [Desktop installation and launcher](packaging/installation.md) ·
[Update UI behavior](updates/update-ui.md) · [Design](../DESIGN.md).

## Modes

- **Normal** (default) — navigation and native commands.
- **Insert** (input) — typing into the composer. In Normal mode, `i` focuses
  the composer and enters Insert mode; clicking the composer also enters Insert
  mode.
- **Escape** returns to Normal mode from Insert mode, blurs the composer, and
  closes or cancels an open palette, voice picker modal, or pending leader.
- **Space** is only the leader key in Normal mode. In Insert mode it types a
  literal space; it is not a mode-exit key. The Normal-mode leader supports
  multi-key sequences such as `Space C V`.

## Normal-mode keys

| Key | Action |
| --- | --- |
| `i` | Focus the composer and enter Insert mode. |
| `:` | Open the native command palette. |
| `Esc` | Close/cancel the palette or leader, return to Normal mode, and blur the composer. |
| `Space` | Start the leader key (1500 ms timeout; multi-key sequences). |
| `h` / `j` / `k` / `l` | Navigate the focused panel (see below). |
| `Ctrl+h` | Focus the Plex panel (left). |
| `Ctrl+j` | Focus the Composer panel (down). |
| `Ctrl+k` | Focus the Transcript panel (up). |
| `Ctrl+l` | Focus the Transcript panel (right/chat). |

### Panel navigation (`h`/`j`/`k`/`l`)

- **Plex:** `k` refocuses the parent above, `j` the child below, and `h`/`l`
  move to the previous/next parallel jump (wrapping at the ends). When the
  focused thought has no jumps, `h`/`l` cycle all neighbors instead.
- **Transcript:** `h`/`k` select the previous item and `l`/`j` the next item
  (clamped at the ends, no wrapping). Focusing the Transcript panel initializes
  an unselected transcript to the latest item; the selected item is outlined and
  revealed in the scroll view as you navigate.
- **Composer:** no Normal-mode item navigation; press `i` to type.

## Space leader

`Space` starts the leader only in Normal mode, with a 1500 ms timeout. The
leader supports multi-key sequences: after a prefix key it waits for the next
key (still within the timeout). Pressing `Escape` cancels it. A key that is
not a valid leader continuation cancels the leader and falls through to that
key's plain Normal-mode action (`Space C x` does not clear; `Space C i`
enters Insert). Key repeats are swallowed while a prefix is pending, and a
`Space C` prefix with no second key times out with no action. Leader keys
match ASCII case-insensitively. Pending state shows `NORMAL · SPACE` at the
leader root and `NORMAL · SPACE C` while waiting on the second key; an open
voice picker shows `VOICE`.

| Keys | Command | Action |
| --- | --- | --- |
| `Space R` | Reload client | Rebuild, reinstall, and relaunch the latest dev client. |
| `Space P` | Show command list | Open the command palette (same as `:`). |
| `Space V` | Start or stop voice clip | Start or stop recording a voice clip into the composer. |
| `Space S` | Read aloud | Speak the latest assistant reply aloud (or stop reading). |
| `Space C V` | Choose voice | Open the **Read-aloud voice** picker modal. |

**Clear composer** has no leader keybinding any more; its palette command
remains available. `Space C` alone is only a prefix and times out with no
action.

## Command palette

In Normal mode, `:` or `Space P` opens the searchable command palette. Commands
are native and deterministic: they run in the client itself and never call
OpenCode or a model/flash model.

- **Dialog:** titled **Commands**, with a **Search commands** input and the
  matching commands grouped/listed with title, description, group, and key
  hints.
- **Selection:** `Up`/`Down` arrows (also `Ctrl+k`/`Ctrl+j` or
  `Ctrl+p`/`Ctrl+n`) move the selection; `Enter` runs the selected command;
  `Escape` or clicking outside closes the palette; clicking a row runs it.
- **Filtering:** case-insensitive matching over title, description, group, id,
  and keys, plus fuzzy title subsequence matching. Results rank title prefix
  first, then title contains, then other fields, then fuzzy title subsequence,
  preserving catalog order within each rank. An empty query lists every palette
  command in catalog order. Editing the query resets the selection to the first
  match.

### Palette commands

Listed in catalog order (also the order shown for an empty search):

| Command | Keys | Group | Description |
| --- | --- | --- | --- |
| **Reload client** | `Space R` | System | Rebuild, reinstall, and relaunch the latest dev client |
| **Start or stop voice clip** | `Space V` | Voice | Record a voice clip into the composer |
| **Read aloud** | `Space S` | Voice | Speak the latest assistant reply (or stop reading) |
| **Choose voice** | `Space C V` | Voice | Pick the voice used to read replies aloud |
| **Clear composer** | — | Composer | Clear the draft and dismiss any voice clip |
| **Start input** | `i` | Composer | Focus the composer and enter input mode |

**Clear composer** has no leader binding and therefore no key hint; run it
from the palette. **Show command list** (`: / Space P`) opens the palette and
is intentionally not listed inside the palette itself, matching OpenCode's
command list behavior.

## Read-aloud

Normal-mode `Space S` or the palette command **Read aloud** (id `voice.read`,
group `Voice`, listed right after **Start or stop voice clip** and before
**Choose voice**) toggles speaking the latest assistant reply in the
transcript.

- **Text:** the latest assistant reply is converted from Markdown to plain
  text and capped at 4000 characters before the request. If there is no
  speakable assistant reply (none yet, or the latest reply has no speakable
  text after Markdown stripping), an informational (non-error) transcript
  notice `Nothing to read aloud yet.` appears and no audio request is sent.
- **Server normalization:** the server keeps no settings (no config file,
  SQLite settings table, or settings `PUT` route). The client sends the
  configured voice in every request (`{"text": text, "voice": voice}`); an
  omitted `voice` is accepted for API backward compatibility and defaults to
  `bf_emma`. An explicit voice is validated for syntax and against live
  Kokoro voices *before* normalization: syntactically invalid → `400 invalid
  voice id: …` with no network call; unknown → live voices lookup then
  `400 unknown voice: "…"` with no normalizer or Kokoro synthesis call;
  voices unavailable → `502`. Then, before Kokoro synthesis, the
  Hippocompass server rewrites the text into natural spoken language with
  the app's `speech-normalizer` OpenCode agent
  (`opencode-app/agents/speech-normalizer.md`; stateless
  per-request session titled
  `Hippocompass speech`, `mode: subagent`, deny-all permissions so no tools,
  free `opencode-go/beam-contributor` model with the lowest reasoning-effort
  variant `variant: low`, session body omits model and variant fields so
  the agent frontmatter selects them, ~15 s overall timeout, session
  best-effort deleted on success/error/timeout/cancel): the agent prompt
  alone handles emoji and symbols (emojis are never read as names; symbols,
  currency, units, arrows,
  math, and abbreviations are verbalized naturally); there are no code-side
  rewrite rules. The server only trims the agent reply, caps it
  at 4000 characters with the length helper, and rejects an empty/whitespace
  reply. If OpenCode normalization is unavailable, errors, times out, or
  returns no assistant text, the server returns `502 Bad Gateway`
  (`Speech normalization failed: …`), which surfaces as an error notice in
  the transcript with no audio played — it does not fall back to speaking raw
  plain text. If the agent reply is empty, the server returns `400 Bad
  Request` (`speech text has no speakable content`), also shown as an error
  notice; empty/oversized original input still returns `400`.
- **Playback:** while active, the top bar shows a clickable speech pill:
  `READING…` while the client waits for audio (`SpeechState::Preparing`;
  covers server-side normalization plus Kokoro synthesis latency) and
  `SPEAKING` during playback (`SpeechState::Speaking`). The pill disappears
  when idle. Press `Space S` again, run the command again, or click the pill
  to stop.
- **Audio path:** the client backend reads the voice from the device config
  per use and POSTs `{"text": text, "voice": voice}` to the Hippocompass
  server `POST /api/voice/speech` (Basic auth), where the server validates
  the original text and explicit voice, normalizes the text with the
  prompt-driven `speech-normalizer` agent, and synthesizes it with Kokoro
  using the resolved voice (`model: "kokoro"`, `response_format: "wav"`).
  The client receives WAV bytes in memory (`200 audio/wav`,
  `Cache-Control: no-store`) and pipes them to `pw-play -` stdin (PipeWire
  playback). No temp audio files are written to disk; real speech is never
  cached or persisted; audio buffers are dropped after playback. Stopping,
  cancelling, or failing kills and reaps the `pw-play` child/request. Errors
  (including normalization failure `502`, no-speakable `400`, and invalid
  voice `400`) become error notices in the transcript and return to idle;
  stale backend events are ignored via a generation counter. If the server
  rejects the configured voice as syntactically valid but unknown
  (`400 unknown voice: "…"`), the client warns and retries once with an
  explicit `bf_emma`; the config value is preserved until the user edits or
  selects a voice.

### Read-aloud voice

The current read-aloud voice is shown only inside the **Read-aloud voice**
picker modal; there is no always-visible voice UI or top-bar chip.

- **Device config:** the client owns
  `$XDG_CONFIG_HOME/hippocompass/config.json` (default
  `~/.config/hippocompass/config.json`). `HIPPOCOMPASS_CONFIG` overrides the
  full file path; resolution order is `HIPPOCOMPASS_CONFIG` >
  `XDG_CONFIG_HOME` > `$HOME/.config`. The server never reads or writes this
  file. The client auto-creates it on startup/first save (best-effort, mode
  0600) as pretty 2-space JSON with a trailing newline:

  ```json
  {
    "speech": {
      "voice": "bf_emma"
    }
  }
  ```

  The schema is extensible; JSON has no comments (defaults are documented
  here). Unknown/future keys are preserved on save with a JSON
  read-modify-write, and writes are atomic (same-directory temp file + fsync
  + rename). The file is read per use, so hand edits apply on the next speech
  request or picker open with no client or server restart. Installer/channel
  switches leave it untouched.
- **Fallbacks:** a missing file uses defaults (`bf_emma`). Invalid JSON, the
  wrong shape, or an unreadable file falls back to effective `bf_emma` with a
  stderr warning, and saves refuse to clobber the invalid file (inline
  picker error `Could not save voice: …`, old file intact). A syntactically
  invalid voice falls back to `bf_emma` with a warning. A syntactically valid
  voice unknown to the server returns `400 unknown voice`; the client warns
  and retries the request once with explicit `bf_emma`, preserving the config
  value until the user edits or selects a voice.
- **Opening the picker:** Normal-mode `Space C V` or the palette's **Choose
  voice** command (id `voice.choose`, group `Voice`, description `Pick the
  voice used to read replies aloud`, listed right after **Read aloud**)
  opens the modal. It is titled **Read-aloud voice**, with header
  `Current · <label>` (e.g. `British English · Female · Emma`). British
  voices come first (catalog order: British `bf_`/`bm_`, then
  `af_`/`am_`, then other languages, unknown prefixes kept with fallback
  labels). Rows show `☑` on the active/current voice, the name,
  `language_label · gender`, and the raw id, highlighted in palette style.
  Opening the picker stops any active read-aloud (kills/reaps
  `pw-play`, returning speech state to Idle); `Space S` and leader keys are
  blocked while the modal is open, and preview and read-aloud never overlap.
- **Modes and keys:** the picker opens in **list mode** with the search input
  not focused. `/` or clicking the search box switches to **search mode**;
  there, typing filters live (including `p`/`c` letters), `Enter` applies
  the filter and returns to list mode keeping the query/highlight, and `Esc`
  closes the picker. List mode and mouse behavior:

  | Context | Key / action | Behavior |
  | --- | --- | --- |
  | List mode | `↑`/`↓` (also `Ctrl+k`/`Ctrl+j`, `Ctrl+p`/`Ctrl+n`) | Move the highlight; stops any preview; no auto preview. |
  | List mode | `p` | Play or replay the highlighted voice's preview immediately (cancels/replaces the previous one; device cache hit sends no HTTP). |
  | List mode | `c` | Choose the highlighted voice: writes the device config atomically, closes the picker, stops preview. |
  | List mode | `Enter` | Choose the highlighted voice (same as `c`). |
  | List mode | `/` | Focus the search input (search mode). |
  | List mode | `Esc` or backdrop click | Close the picker (cancels/stops preview, clears query). |
  | Search mode | typing | Filter live, including `p` and `c` letters. |
  | Search mode | `Enter` | Apply the filter and return to list mode keeping query/highlight. |
  | Search mode | `Esc` | Close the picker. |
  | Mouse | single-click a row | Highlight only (no preview, no close); focus returns to list. |
  | Mouse | double-click a row | Choose the voice. |
  | Mouse | footer **Preview** / **Choose** | Mirror `p` / `c`. |
  | Mouse | click the search box | Focus the search input. |

- **Fuzzy finder:** case-insensitive fzf-style subsequence matching with
  scoring/ranking over id, name, language label, gender, and labels.
  Whitespace tokens each must match; an empty query shows catalog order; no
  match shows `No matching voices`.
- **Preview behavior:** no auto preview and no debounce. `p` (or the footer
  **Preview** button) plays or replays the highlighted voice immediately,
  cancelling/replacing any previous preview request or playback; moving the
  highlight stops any preview. A valid device cache hit plays stored bytes
  directly with no HTTP request. A miss calls
  `POST /api/voice/preview {"voice": id}` (auth required); the server
  validates the voice live via `/v1/audio/voices` before its cache lookup
  (cache hits still run that lookup and skip only synthesis), then
  synthesizes the fixed sample phrase `Hi! This is how I sound when reading
  your replies aloud.` (`PREVIEW_TEXT`) via Kokoro directly — no
  OpenCode/normalizer — with a persisted server preview cache under
  `<data_dir>/cache/previews/` (`Cache-Control: no-store`,
  `X-Hippocompass-Preview-Cache: hit|miss`,
  `X-Hippocompass-Preview-Version`). The client stores the WAV in its device
  cache using the version header (or the catalog `preview_version`), then
  plays from memory via `pw-play -` stdin (no temp playback files). Errors
  show inline `Preview unavailable: …` (non-fatal, cleared on the next `p`
  or selection); failures are never cached, cached bytes that fail playback
  are evicted, and preview errors never append transcript notices.
- **Device preview cache:** `$XDG_CACHE_HOME/hippocompass/previews/` (default
  `~/.cache/hippocompass/previews/`; `HIPPOCOMPASS_CACHE_DIR` overrides the
  previews directory, not the parent app cache dir) stores
  `<voice>-<preview_version>.wav` plus a small `index.json` metadata file.
  Bounded to 16 MiB / 64 entries with LRU eviction that deletes files;
  atomic writes (mode 0600, dir 0700); reads validate a regular file ≤ 1 MiB
  with a valid RIFF/WAVE header, deleting corrupt/truncated files and
  treating them as misses; voice ids map to safe filenames. A
  `VoiceCatalog.preview_version` change clears/ignores stale entries/files.
  The cache persists across client restarts, lives in the client backend
  (WAV bytes never enter UI state), and an unwritable cache dir degrades to
  memory-only with a warning. Only fixed preview samples are cached:
  recordings, read-aloud WAVs, and uploaded audio stay in memory.
- **Catalog and states:** no voice catalog is fetched at startup. The catalog
  (`GET /api/voice/voices`, auth required) is fetched when the picker opens;
  a cached list renders while refreshing. States are `Loading voices…`,
  `Could not load voices: …` (reopening or `Enter` retries), a subtle inline
  error if a cached refresh fails, `No matching voices`, inline preview error
  `Preview unavailable: …`, and inline save error
  `Could not save voice: …` (modal stays open, old config intact).
  Picker/preview/save errors never append transcript notices.

The voice-clip dictation flow (`Space V`) is unchanged.

## Mode indicator and focus

The top-bar mode indicator shows:

- `NORMAL · PLEX` — Normal mode with the Plex focused (default).
- `INSERT · COMPOSER` — Insert mode with the composer focused.
- `NORMAL · SPACE` — Normal mode with the Space leader pending at the root.
- `NORMAL · SPACE C` — Normal mode waiting on the second key of the
  `Space C V` leader sequence.
- `VOICE` — the **Read-aloud voice** picker modal is open.
- `COMMAND` — the command palette is open.

Priority is voice picker open (`VOICE`), then palette open (`COMMAND`), then
pending leader (`NORMAL · SPACE` / `NORMAL · SPACE C`), then `MODE · PANEL`
(`NORMAL`/`INSERT` and `PLEX`/`TRANSCRIPT`/`COMPOSER`). The focused
panel's border is highlighted, and the selected transcript item gets a subtle
outline. The same top bar shows the clickable read-aloud speech pill while
reading (`READING…` / `SPEAKING`); it disappears when idle. No top-bar voice
chip exists.

## Dev client reload

Press `Space R` (or run **Reload client** from the command palette) to rebuild,
reinstall, and relaunch the local dev client without leaving the app.

### Why it is needed

The running desktop client is the installed copy
`~/.local/lib/hippocompass/bin/hippocompass`, launched by
`~/.local/bin/hippocompass-launch`. Source changes only build into
`target/debug` and never reach the installed copy or the running process; the
dev-channel updater is intentionally disabled, and there was no
watch/rebuild/relaunch flow. `Space R` provides that explicit reload path.

### Flow

1. The client spawns `packaging/dev-reload.sh <old_pid>` detached and quits.
2. The helper appends its output to
   `$XDG_STATE_HOME/hippocompass/dev-reload.log` (normally
   `~/.local/state/hippocompass/dev-reload.log`).
3. It waits for the old client process to exit (up to ~5 seconds, then
   terminates it).
4. It runs `cargo build -p hippocompass-client`, then `./packaging/install.sh`
   with `HIPPOCOMPASS_CLIENT_BIN` pinned to `target/debug/hippocompass`, so the
   fresh debug dev build is installed even when `target/release` exists.
5. It relaunches the client detached through `~/.local/bin/hippocompass-launch`
   (falling back to the repo launcher if needed).
6. If the build, install, or launcher lookup fails, it sends a desktop
   notification via `notify-send` when available and exits without launching.

The helper prepends `$HOME/.cargo/bin` to `PATH` for desktop-launched sessions
and, when `flock` is available, skips overlapping reloads. Note that
`packaging/install.sh` still prefers `target/release/hippocompass` before
`target/debug/hippocompass` when `HIPPOCOMPASS_CLIENT_BIN` is unset; dev reload
pins the debug binary explicitly.

`packaging/hippocompass-launch` exports `HIPPOCOMPASS_ROOT="$ROOT"` before
executing the client so the client can locate the repo's
`packaging/dev-reload.sh`. The client resolves the helper in order:
`HIPPOCOMPASS_RELOAD_SCRIPT` (when it points to an existing file),
`$HIPPOCOMPASS_ROOT/packaging/dev-reload.sh`, ancestors of the running
executable (up to five levels), the repo root behind the
`~/.local/bin/hippocompass-launch` symlink, then the current working directory.
If no helper is found or spawning fails, the client logs the problem to stderr
and falls back to relaunching the current binary instead of quitting.

## Environment overrides

| Variable | Default | Purpose |
| --- | --- | --- |
| `HIPPOCOMPASS_CONFIG` | `$XDG_CONFIG_HOME/hippocompass/config.json` or `~/.config/hippocompass/config.json` | Full file path override for the client-owned device JSON config (read-aloud voice); resolution is override > `XDG_CONFIG_HOME` > `$HOME/.config`. |
| `HIPPOCOMPASS_CACHE_DIR` | `$XDG_CACHE_HOME/hippocompass/previews` or `~/.cache/hippocompass/previews` | Override the client-owned preview WAV cache directory (the directory itself, not the parent cache dir). |
| `HIPPOCOMPASS_ROOT` | repo root exported by `hippocompass-launch` | Repo root used by the client to locate `packaging/dev-reload.sh`. |
| `HIPPOCOMPASS_RELOAD_SCRIPT` | unset (auto-discovered) | Override the dev-reload helper script path; wins over `HIPPOCOMPASS_ROOT` and checkout discovery when it names an existing file (tests/custom setups). |
| `HIPPOCOMPASS_CLIENT_BIN` | installed client path | Force a specific client binary when launching via `hippocompass-launch`. |

## Tests

Pure behavior and reducer state are covered by client unit tests:

- `core::keymap::tests`: mode/panel labels, `Ctrl` panel mapping, Normal-mode
  keys, Plex/transcript stepping and clamping, status labels, and the priority
  `VOICE` > `COMMAND` > `NORMAL · SPACE` / `NORMAL · SPACE C` >
  `MODE · PANEL`.
- `core::commands::tests`: catalog leader uniqueness/order, pure
  `leader_step` lookup (`Space C V`, prefix vs execute vs none,
  case-insensitive keys), palette filtering/ranking/selection, **Read aloud**
  (`voice.read`, `Space S`) and **Choose voice** (`voice.choose`,
  `Space C V`) command/key order, Clear composer with no shortcut, and
  exclusion of the palette command itself. Leader timeout, Esc cancel,
  unknown-key fallthrough, and repeat swallowing are shell key-routing logic
  in `shell/app.rs` with no cargo unit tests.
- `core::speech::tests`: Markdown-to-plain-text conversion, latest assistant
  reply selection, 4000-character truncation, fuzzy voice matching/ranking
  (`filtered_voices`: case-insensitive subsequence scoring over id, name,
  language label, gender, and labels; whitespace tokens; empty-query catalog
  order; no match), `selected_voice` clamping, and effective/current voice
  labels.
- Shared voice rules (`hippocompass-core::voice`, re-exported by
  `crates/core`): catalog labels/display order (British, American, other
  languages; unknown prefixes with fallback labels), voice-id normalization/
  validation, `PREVIEW_TEXT`, and deterministic `preview_version`.
- Voice picker reducer tests (`core::state`, `UiEvent` transitions): opening/
  closing/anchoring, selection and query changes, catalog load errors and
  cached-refresh retry, config load normalization, preview generation/error
  clearing, choose updates config/closes/stops preview, save failure keeps the
  modal open with the old config intact, blocked shortcuts/speech toggle while
  open, and opening the picker cancelling active speech/stale updates.
  List/search-mode key routing, mouse row clicks, and footer Preview/Choose
  callbacks live in `shell/app.rs` and `shell/view.rs` and are not covered
  by cargo unit tests.
- Device config tests: `core::config` JSON schema/defaults, unknown-key
  preservation via read-modify-write, and invalid-shape rejection;
  `shell::config` path-resolution precedence, auto-create without clobbering,
  load/save round-trips, invalid-file save refusal, and syntax validation;
  `shell::backend` tests cover request body carrying `text` + `voice`,
  unknown-voice retry gating (`400` + `unknown voice` + non-default voice),
  and config-voice fallback. The full speech retry loop is not unit-tested.
- Device preview-cache unit tests (`shell::preview_cache`): directory path
  resolution, WAV validation, safe voice/version names, persistence across
  instances with file/dir modes and validation on load, invalid/unsafe puts
  rejected, corrupt/truncated/oversized/symlink files becoming misses and
  deleted, stale index cleanup, LRU entry-bound and byte-bound eviction
  deleting files, direct `evict`, version-change clearing, unwritable-dir
  memory-only fallback, and shared clones. Shell preview HTTP fetch,
  `run_preview`, `play_wav`, and playback-failure eviction are not cargo
  unit tests.
- Speech state-machine tests (`core::state`): read-aloud toggle, stop, error
  recovery, and ignoring stale backend events via the generation counter.

Server tests cover core `voice` rules (input validation, request-body
builders including fixed `PREVIEW_TEXT`, voice-id error messages), explicit
voice validation before the normalizer (syntactically invalid `400` with no
network call, unknown `400` after the live voices lookup with no normalizer/
Kokoro synthesis call, omitted default `bf_emma`, voices-list `502`),
catalog/preview/speech endpoint tests against mock OpenCode and Kokoro servers
(including a mock Kokoro `/v1/audio/voices`; no test runs
`packaging/kokoro-tts.py`), and server preview-cache tests (fixed sample
without normalizer, `hit`/`miss` headers, no-store, FIFO bounds/eviction,
disk persistence across instances, versioning, corrupt/stale removal,
failures not cached, unwritable-dir fallback, single-flight). Existing
OpenCode speech-session body/parse/frontmatter tests cover the free
`opencode-go/beam-contributor` model, `variant: low`, deny-all permissions,
and ~15 s timeout/cleanup mocks.
