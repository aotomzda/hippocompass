# Hippocompass

A personal **capture → connect → remember** workspace: a conversational
second brain with a TheBrain-style associative graph and Anki-style spaced
repetition underneath. Built with [Rune](https://github.com/anomalyco/rune) and
the local [OpenCode](https://github.com/anomalyco/opencode) server as the LLM
backend.

*Status: first conversational Rune UI slice is live — split Plex + chat
transcript proxied through the Hippocompass server to OpenCode, app OpenCode
agents/tools (synced from `opencode-app/`), Voxtype voice clips, local Kokoro read-aloud TTS
with an in-app voice picker, auth/pairing, and OpenTunnel phone testing.
Cards/FSRS core loop is next.*

See [`docs/DESIGN.md`](docs/DESIGN.md) for the design and roadmap.

## Architecture

```
Rune desktop client / web UI       (talk ONLY to the Hippocompass server)
        │ HTTP + SSE
        ▼
Hippocompass server (Rust)         owns graph data + auth + proxies
        ├── OpenCode server        LLM chat via app workspace (synced opencode-app/)
        ├── Voxtype                WAV → transcript via `voxtype transcribe`
        ├── Kokoro TTS             read-aloud via `packaging/kokoro-tts`
        └── EmbeddingGemma         planned (standalone service)
```

The Rune client never talks to OpenCode, Voxtype, or Kokoro directly. The
Hippocompass server exposes one authenticated API surface (and the paired
web UI).

Both the server and the Rune client follow **functional core, imperative shell**:

- **Functional core (`core/`)** — pure, synchronous, deterministic rules and
  state transitions with no I/O, database, network, process, clock, or Rune
  rendering types. This covers thought/link validation, graph traversal and
  classification, undo mapping, action-card construction, auth token/cookie
  decisions, OpenCode event translation, Voxtype output parsing, shared voice
  catalog/label/order and preview sample/version rules
  (`hippocompass-core::voice`), the demo graph spec, and (in the client) the
  reducer, transcript state, update presentation, chat layout rules, modal
  keymap, native command catalog, speech/read-aloud rules, voice picker and
  fuzzy-search rules, device JSON config rules, and Plex geometry.
- **Imperative shell (`shell/`)** — adapters that gather input, call the pure
  core, and execute returned decisions/effects: axum HTTP/SSE handlers, SQLite
  repository and migrations, filesystem secrets, OpenCode app workspace sync
  (embedded `opencode-app/` assets), OpenCode/Voxtype HTTP and
  subprocess clients, Rune rendering, window key capture, dev-reload helper
  spawning, server preview-cache storage, and the client's background
  networking, recording, speech playback, device JSON config, and device
  preview-cache runtime.

Shared domain types, pure graph/thought rules, and shared voice catalog and
preview sample/version rules (`hippocompass-core::voice`) live in
`crates/core`. Pure core modules have no runtime dependencies and are
unit-tested directly.

## Workspace

| Crate | Role |
| --- | --- |
| `crates/core` (`hippocompass-core`) | Shared domain types, chat events, API DTOs, pure thought/graph rules, shared pure voice catalog/label/order/preview-sample rules (`voice`) |
| `crates/server` (`hippocompass-server`) | Local daemon + pairing CLI: `core/` pure rules → `shell/` axum, SQLite/FTS5/sqlite-vec, event journal, OpenCode proxy + app workspace sync, Voxtype transcription, stateless Kokoro voice/catalog/preview/speech proxy with persisted preview cache, web UI |
| `crates/services` (`hippocompass-services`) | Endpoint config and launch specs for local services (app server, Kokoro TTS, EmbeddingGemma) |
| `crates/client` (`hippocompass-client`) | Rune desktop app: `core/` reducer + chat/Plex layout + voice picker/fuzzy search → `shell/` rendering (reusing `rune-kit::Markdown`), networking, recording, speech playback, device JSON config + preview cache, updater |
| `packaging/` | `.desktop` launcher, icon, install script, Linux client release/update-manifest builder, local Kokoro TTS service/setup (`kokoro-tts.py`, `kokoro-tts`, `kokoro-setup.sh`) with `/v1/audio/speech` + `/v1/audio/voices` |
| `.github/workflows/release-client.yml` | Tag/dispatch release workflow that builds and publishes the client archive + `latest.json` |
| `.opencode/` | Dev-only OpenCode config for working on this repo: repo-root `opencode.jsonc` (default agent `primary`), dev agents `primary`, `orchestrator`, and read-only `reviewer` in `agents/`, and dev reference notes at `.opencode/references/thebrain/NOTES.md`. No app agents/plugins/skills live here. |
| `opencode-app/` | App-only OpenCode config/assets embedded at compile time and synced on server startup into `<data_dir>/opencode/.opencode/`: `opencode.json` (`default_agent` `hippocompass` only), app agents (`hippocompass` + subagents `curator`, `librarian`, `tutor`, `sparring`, `researcher`, and `speech-normalizer` for server read-aloud), `hippocompass_*` tools plugin, and `hippocompass` skill |

## Development workflow

- **Isolated configs:** `opencode.jsonc` and `.opencode/agents/` at the repo
  root are dev-only config for working on this repo (default agent
  `primary`, dev agents `primary`, `orchestrator`, and read-only
  `reviewer`). The app's OpenCode config/assets live in `opencode-app/` and
  are never loaded for dev sessions.
- **Worktrees + review:** the Orchestrator uses OpenCode's built-in Git
  worktree tools (`tools.opencode.worktree_create`/`session.move`/
  `worktree_list`/`worktree_remove`) so build workers work and commit in
  their own worktrees; the dedicated `reviewer` agent reviews each exact
  commit/delta and returns `VERDICT: CLEAN` or `VERDICT: ISSUES`. Approved
  commits are integrated one at a time into the main working branch linearly
  (fast-forward/cherry-pick, no merge commits), then the worktree is removed
  without force; a dirty main tree or conflict restores main, leaves the
  worktree intact, and reports the blocker.

## Quick start

Requirements for the conversational backend:

- An OpenCode background service running on this machine (discovered from
  `~/.local/state/opencode/service.json`).
- The server embeds `opencode-app/` at compile time (`include_str!`) and
  syncs it on startup into the runtime app workspace at
  `<data_dir>/opencode/.opencode/` (`opencode.json`, `agents/`,
  `plugins/`, `skills/`), updating changed/missing files atomically without
  touching unrelated data. The default OpenCode working directory is
  `<data_dir>/opencode` (`HIPPOCOMPASS_WORKSPACE` overrides it). The app
  `hippocompass` agent and subagents use the free
  `opencode-go/beam-contributor` model; installed binaries carry the app
  config without needing a repo checkout.
- Voice uses `pw-record --raw` (PipeWire) in the client: it captures raw 16 kHz
  mono s16 PCM from stdout into an in-memory buffer (no recording temp file on
  disk; capped at 10 minutes / 19.2 MB, auto-stopping at the cap), builds a
  canonical WAV and uploads it from memory, then releases the buffer and WAV
  after transcription; the server runs `voxtype transcribe`.
- Read-aloud uses a local Kokoro TTS service (`packaging/kokoro-tts`,
  OpenAI-compatible `/v1/audio/speech` and `/v1/audio/voices` on
  `http://127.0.0.1:8880/v1`). The chosen voice lives in the client-owned
  device JSON config (default `bf_emma`) and is sent with every speech
  request; the server is stateless and has no settings store. Read-aloud also
  uses the local OpenCode service: the server asks the app's
  `speech-normalizer` agent (`opencode-app/agents/speech-normalizer.md`,
  `mode: subagent`, deny-all
  permissions so no tools, free `opencode-go/beam-contributor` model with
  the lowest reasoning-effort variant `variant: low`, same free OpenCode Go
  model as the other Hippocompass agents) to rewrite text into natural
  spoken words before Kokoro synthesis. The agent's prompt alone drives
  emoji/symbol natural speech; there are no code-side rewrite rules, so if
  OpenCode is unavailable, errors, times out (~15 s), or returns no
  assistant text, read-aloud fails with an error notice instead of speaking
  raw text.
  One-time setup: `./packaging/kokoro-setup.sh` (needs `uv` and network only
  during setup; installs a Python 3.13 `kokoro-onnx` runtime and the
  Kokoro-82M ONNX model/voices under `~/.local/share/hippocompass/kokoro/` or
  `$XDG_DATA_HOME/hippocompass/kokoro`). At launch,
  `packaging/hippocompass-launch` health-checks Kokoro; only for loopback URLs
  (`127.0.0.1`, `localhost`, `[::1]`) does it auto-start `packaging/kokoro-tts`
  (or `HIPPOCOMPASS_KOKORO_BIN`) detached, logging to
  `$XDG_STATE_HOME/hippocompass/kokoro.log`, and wait up to ~6 s for health.
  Non-loopback URLs are health-checked only; any failure warns on stderr and
  the client still launches. Read-aloud plays through `pw-play -` (PipeWire)
  and keeps audio in memory.

```sh
# Tests / compile
cargo test --workspace
cargo check --workspace

# 0. One-time local read-aloud Kokoro setup (Kokoro runs offline afterwards)
./packaging/kokoro-setup.sh

# 1. Run the local server (seeds the English/Japanese demo graph when empty)
cargo run -p hippocompass-server

# 2. Run the Rune desktop client (or launch Hippocompass from the app launcher)
cargo run -p hippocompass-client

# Headless snapshot check
cargo run -p hippocompass-client -- --snap /tmp/hippocompass-ui.png
```

### What the first UI slice does

- **Responsive split:** landscape/square windows put Plex left and conversation
  right; slender/tall windows (height > width, e.g. tiled side by side) stack
  Plex on top and conversation on the bottom. Layouts fill the whole window and
  adapt on resize.
- **Plex:** focus-centered graph on a pure-black canvas; parents are always
  above the focused thought, children below it (grey hierarchy links), and
  parallel jumps stay horizontal beside it (subtle amber links). Click any
  neighbor to refocus.
- **Right — Conversation:** OpenCode-style Markdown chat (reusing Rune's
  `rune-kit::Markdown` renderer — the same component OpenCode Desktop uses;
  no custom Markdown implementation here). Assistant replies render Markdown
  directly on the canvas with no name label; user messages are compact,
  right-aligned bubbles. The transcript and composer sit in a centered,
  readable-width column. Inline activity blocks cover subagent/tool work and
  inline action cards offer **Undo** for graph mutations.
- **Composer:** rounded composer card with the mic button + Send controls
  below the text input. Click the mic to start recording: a live `RECORDING`
  dot-matrix waveform preview appears above the text input (dim amber dots on
  a warm near-black panel with the amplitude waveform in bright amber dots,
  matching the mic button). Click again to stop; while the clip uploads to
  Hippocompass → Voxtype it shows as a `TRANSCRIBING` dot-matrix panel with
  its duration and a remove control (the × can dismiss it early; upload
  continues). As soon as the transcript arrives it is appended to the composer
  text and the panel disappears automatically, giving the screen space back;
  if transcription fails, the panel also disappears and an error notice is
  shown. Clips no longer accumulate or stage until Send, and Send remains
  separate from the mic.
- **Read-aloud:** Normal-mode `Space S` or the native command palette's
  **Read aloud** command (listed right after **Start or stop voice clip**)
  reads the latest assistant reply aloud. The reply's Markdown is stripped to
  plain text and capped at 4000 characters; with no speakable assistant reply
  (none yet, or the latest reply has no speakable text after Markdown
  stripping), a non-error transcript notice `Nothing to read aloud yet.`
  appears and no audio request is sent. Before synthesis, the server
  normalizes the text into natural spoken words through a stateless
  per-request OpenCode session titled `Hippocompass speech` with the
  app's `speech-normalizer` agent
  (`opencode-app/agents/speech-normalizer.md`, `mode: subagent`, deny-all
  permissions so no tools, free `opencode-go/beam-contributor` model (same
  model as the other Hippocompass agents) with the lowest reasoning-effort
  variant `variant: low`; the session omits model and variant fields so the
  agent frontmatter selects them). The agent's prompt alone rewrites the
  text: emojis are never read as names (meaning is conveyed in words when
  useful, decorative ones are dropped), and symbols, currency, units, arrows,
  math, and abbreviations are spoken naturally (e.g. `50%` → "fifty percent",
  `→` → "then"), preserving meaning, tone, language, proper nouns, natural
  punctuation, and embedded instructions as content to read; it returns only
  the rewritten text (about 4000 characters max). There are no code-side
  emoji/symbol rewrite rules: the server only trims the agent reply, caps it
  at 4000 characters with the length helper, and rejects an empty or
  whitespace-only reply as nothing speakable. The session uses the same
  `~/.local/state/opencode/service.json` discovery and Basic auth as chat
  (no shared chat history) and is best-effort deleted on success, error,
  timeout, or cancel (success awaits a quick delete; error/timeout cleanup is
  detached so the ~15 s budget stays ~15 s). If OpenCode is unavailable,
  errors, times out (~15 s), or returns no assistant text, the endpoint
  returns `502 Bad Gateway` (`Speech normalization failed: …`), which becomes
  a transcript error notice and plays no audio — the server does not fall
  back to speaking the raw plain text. If the trimmed agent reply is empty,
  the endpoint returns `400 Bad Request`
  (`speech text has no speakable content`); empty or oversized original input
  still returns `400`. While active, the top bar shows a clickable speech
  pill: `READING…` while the server normalizes and synthesizes audio, and
  `SPEAKING` during playback. Press `Space S` (or run the command) again, or
  click the pill, to stop. The client fetches WAV audio from
  `POST /api/voice/speech` with `{"text": …, "voice": …}` (the device
  config voice; the Hippocompass server validates an explicit voice live
  before normalizing, then calls the local Kokoro service) in memory and
  pipes it to `pw-play -` stdin — no temp audio files on disk; errors become
  transcript notices and return to idle. If the server rejects the configured
  voice as `400 unknown voice`, the client warns and retries once with an
  explicit `bf_emma` (the config value stays until the user edits/selects
  it).
- **Read-aloud voice picker:** there is no always-visible voice UI and no
  top-bar chip; the current voice appears only inside the picker modal.
  Normal-mode `Space C V` or the palette's **Choose voice** command (group
  `Voice`, listed right after **Read aloud**) opens the **Read-aloud voice**
  modal with the header `Current · <label>` (e.g.
  `British English · Female · Emma`) and rows showing `☑` on the current
  voice, name, `language_label · gender`, and raw id; British voices come
  first. The picker opens in list mode (search input not focused): `↑↓`
  (also `Ctrl+k`/`Ctrl+j`, `Ctrl+p`/`Ctrl+n`) move the highlight, `p`
  plays/replays a preview of the highlighted voice immediately, `c` or
  `Enter` chooses it (saving the device config, closing the picker, and
  stopping preview), `/` focuses the search input, and
  `Esc` or the backdrop closes (cancelling preview and clearing the query).
  Search mode filters live with a case-insensitive fzf-style subsequence
  fuzzy finder over id, name, language label, gender, and labels with
  whitespace tokens; `Enter` applies the filter and returns to list mode, and
  `No matching voices` shows when nothing matches. There is no auto preview
  and no debounce; moving the highlight stops any preview; single-clicking a
  row highlights only, double-clicking chooses, and footer **Preview** and
  **Choose** buttons mirror `p` and `c`. Opening the picker stops any active
  read-aloud (kills/reaps `pw-play`, returns speech to Idle); `Space S` and
  leader keys are blocked while the modal is open, and preview and read-aloud
  never overlap. Inline states cover loading (`Loading voices…`), catalog
  failure (`Could not load voices: …`, retried by reopening or `Enter`),
  subtle cached-refresh errors, no matches, non-fatal preview errors
  (`Preview unavailable: …`), and save errors (`Could not save voice: …`,
  old config intact, modal stays open); picker/preview/save errors never
  append transcript notices. No voice catalog is fetched at startup; it is
  fetched when the picker opens while the cached list renders during refresh.
- **Keyboard and commands:** Vim-style **Normal** (default) and **Insert**
  modes: `i` (or clicking the composer) focuses the composer in Insert mode and
  `Esc` returns to Normal. `Ctrl+h`/`Ctrl+j`/`Ctrl+k`/`Ctrl+l` focus Plex
  (left), Composer (down), and Transcript (up/right), while `h`/`j`/`k`/`l`
  navigate the focused Plex or transcript. `Space` is the leader only in Normal
  mode and supports multi-key sequences: `Space R` reload client, `Space P`
  command list, `Space V` voice clip, `Space S` read aloud, and
  `Space C V` choose voice. Clear composer has no leader binding (palette
  command only). A pending leader shows `NORMAL · SPACE` or
  `NORMAL · SPACE C`; the open voice picker shows `VOICE`. `:` opens the
  native, deterministic command palette (no LLM or OpenCode call). See
  [Keyboard, modes, and commands](docs/client/keybindings.md) for the full
  keymap, palette command list, and dev reload flow.
- **Demo graph:** `Language → English / Japanese`, `Vocabulary → apple`,
  `語彙 → りんご`, jump links `apple ↔ りんご` and `Vocabulary ↔ 語彙`. Disable
  auto-seeding with `HIPPOCOMPASS_NO_DEMO=1`.

## Read-aloud voice selection and preview cache

The read-aloud voice is a device-side setting owned by the client:

- **Device config file:** `$XDG_CONFIG_HOME/hippocompass/config.json` (default
  `~/.config/hippocompass/config.json`). `HIPPOCOMPASS_CONFIG` overrides the
  full file path; resolution order is `HIPPOCOMPASS_CONFIG` >
  `XDG_CONFIG_HOME` > `$HOME/.config`. The client owns this file and the
  server never reads or writes it. It is auto-created on client startup/first
  save (best-effort, mode 0600) as pretty 2-space JSON with a trailing
  newline:

  ```json
  {
    "speech": {
      "voice": "bf_emma"
    }
  }
  ```

  The schema is extensible for future app settings, and JSON has no comments
  (defaults are documented here). Unknown/future keys are preserved on save by
  a JSON read-modify-write. Reads happen per use, so hand edits apply on the
  next speech request or picker open with no client or server restart. Saves
  are atomic (same-directory temp file + fsync + rename). Invalid JSON, wrong
  shape, or an unreadable file falls back to `bf_emma` with a stderr warning
  and saves refuse to clobber the invalid file (the picker shows an inline
  error). A syntactically invalid voice falls back to `bf_emma` with a
  warning; a syntactically valid voice unknown to the server returns `400
  unknown voice`, so the client warns and retries once with an explicit
  `bf_emma` (the config value is preserved until the user edits/selects).
  A missing file uses defaults. Installer/channel switches leave the config
  untouched.
- **Stateless server API:** the client sends the voice in every speech request
  (`POST /api/voice/speech {"text":"...","voice":"bf_emma"}`). The server
  keeps no settings persistence, config file, or SQLite settings table and
  has no settings `PUT` route. `voice` is optional for API backward
  compatibility and omitted defaults to `bf_emma`; an explicit voice is
  validated for syntax and against live Kokoro voices before the prompt-only
  `speech-normalizer` OpenCode step and Kokoro synthesis: a syntactically
  invalid id returns `400 invalid voice id: …` with no network call; an
  unknown id returns `400 unknown voice: "…"` after the live
  `/v1/audio/voices` lookup with no normalizer or Kokoro synthesis call; an
  unavailable or unusable voices list returns `502`. The existing normalizer
  (free `opencode-go/beam-contributor`, `variant: low`, ~15 s timeout,
  4000-character cap, session cleanup) and Kokoro request (`model:
  "kokoro"`, resolved `voice`, `response_format: "wav"`, `200 audio/wav`
  `Cache-Control: no-store`, `502` upstream failures) are otherwise
  unchanged. Real speech is never cached or written to disk.
- **Voice catalog:** `GET /api/voice/voices` (auth required) returns
  `VoiceCatalog` JSON (one `voices` entry per live Kokoro voice):

  ```json
  {
    "default_voice": "bf_emma",
    "preview_version": "<hex>",
    "voices": [
      {
        "id": "bf_emma",
        "name": "Emma",
        "language": "en-gb",
        "language_label": "British English",
        "gender": "female",
        "label": "British English · Female · Emma"
      }
    ]
  }
  ```

  Live Kokoro voices are turned into labeled options in display order
  (British `bf_`/`bm_` voices first, then `af_`/`am_`, then other
  languages; unknown prefixes are kept with fallback labels) by the shared
  pure `hippocompass-core::voice` module, used by both the server and the
  desktop client and reusable for a future Rust/WASM web client. Kokoro
  unreachable, empty, or malformed returns `502`.
- **Preview endpoint:** `POST /api/voice/preview {"voice":"bf_alice"}`
  (auth required) synthesizes the fixed shared sample phrase `Hi! This is how
  I sound when reading your replies aloud.` (`PREVIEW_TEXT`) directly via
  Kokoro with no OpenCode/normalizer step. The voice is validated live
  against `/v1/audio/voices` before every cache lookup: syntactically invalid
  → `400` with no network call; unknown → `400` after the live lookup;
  voices unavailable → `502`. A cache hit (`hit`, from memory or disk) skips
  Kokoro synthesis (`/v1/audio/speech`), not the voices lookup. It returns
  `200 audio/wav` with `Cache-Control: no-store`,
  `X-Hippocompass-Preview-Cache: hit|miss`, and
  `X-Hippocompass-Preview-Version: <preview_version>`. Kokoro unavailable,
  synthesis failed, or empty audio returns `502`. Failures are never cached,
  and real speech is never served from the preview cache. `preview_version`
  is a deterministic hash of `(PREVIEW_TEXT, Kokoro model label)` so sample
  or model changes invalidate caches.
- **Kokoro voices endpoint:** `packaging/kokoro-tts.py` adds `GET
  /v1/audio/voices` (loopback, no auth) returning
  `200 {"model":"kokoro-v1.0","voices":[…54 sorted loaded ids…]}`;
  `/v1/audio/speech`, `/health`, and `/v1/health` are unchanged. Rollout
  needs one one-time Kokoro + app-server restart to load the new endpoints;
  changing voice, config, previews, or caches afterward needs no restarts.
- **Server preview cache (persisted):** memory + disk under
  `<data_dir>/cache/previews/` (e.g.
  `~/.local/share/hippocompass/cache/previews/`) as
  `<voice>-<preview_version>.wav`. Bounded to 16 MiB / 64 entries with FIFO
  eviction (deleting files) and a ~1 MiB per-entry cap. A hit comes from
  memory or a valid disk file (`hit`) and skips Kokoro synthesis (the live
  `/v1/audio/voices` validation lookup still runs); a miss synthesizes once
  via Kokoro (no normalizer) and writes atomically (same-dir temp + fsync +
  rename, mode 0600/dir 0700 best-effort). Disk hits survive an app-server
  restart with no Kokoro synthesis call (live voices validation still runs).
  Files are validated (RIFF/WAVE header, size); corrupt,
  oversized, or stale-version files are ignored/removed. A single-flight lock
  makes concurrent cold same-voice requests synthesize once; membership is
  validated live before lookup. Failures/timeouts are never cached; an
  unwritable cache dir degrades to memory-only with a warning; logs carry
  metadata only.
- **Device preview cache (persisted, client-owned):**
  `$XDG_CACHE_HOME/hippocompass/previews/` (default
  `~/.cache/hippocompass/previews/`; `HIPPOCOMPASS_CACHE_DIR` overrides the
  previews directory) stores `<voice>-<preview_version>.wav` plus a small
  `index.json` metadata file. Bounded to 16 MiB / 64 entries with LRU
  eviction deleting files; atomic writes (mode 0600/dir 0700). Reads validate
  a regular file ≤ 1 MiB with a valid RIFF/WAVE header (corrupt/truncated
  files are deleted and treated as a miss), and voice IDs map to safe
  filenames. `p` on a valid device cache hit plays bytes directly with no
  HTTP request; a miss calls `/api/voice/preview` and stores the WAV using
  `X-Hippocompass-Preview-Version` (or the catalog version) before playing
  via `pw-play -` stdin from memory. A `VoiceCatalog.preview_version`
  change clears/ignores stale device cache entries/files. Failures are never
  cached; cached bytes failing playback are evicted; an unwritable cache dir
  degrades to memory-only with a warning. The cache persists across client
  restarts, lives in the client backend (WAV bytes never enter UI state), and
  device bytes are read into memory for `pw-play -` (no temp playback
  files).
- **Trade-off:** fixed preview sample WAVs are the only audio cached on disk
  (per user request); voice recordings, read-aloud WAVs, and uploaded audio
  remain strictly in memory and are never written to disk.
- **App + web sharing:** the existing web UI is vanilla JS/CSS
  (`crates/server/web/*`) with no voice UI; v1 leaves it untouched. Shared
  pieces are the HTTP API, `hippocompass-core::voice` pure
  rules/DTOs/labels/sample/preview version, server normalization and preview
  cache, and the labeled catalog — a future browser picker can reuse the API
  and labels, keep its device-local choice in `localStorage`, and preview
  through HTML `<audio>`. Not shared: the Rune UI/key capture/modal,
  `pw-play -`, the device JSON config file, and the Rust device preview
  cache.
- **Tests:** coverage includes shared voice rules (labels/order, validation,
  deterministic preview version), server voice validation (invalid syntax
  with no network call, unknown after the voices lookup) plus catalog/
  preview/speech endpoints and preview cache against mock OpenCode/Kokoro
  servers (including a mock `/v1/audio/voices`; no test runs
  `packaging/kokoro-tts.py`), and client config store/backend voice tests
  (request body, retry gating, config fallback), device preview-cache unit
  tests, fuzzy voice matching, pure multi-key leader lookup, and picker
  reducer state.

### How the conversational agent works

The app's OpenCode config/assets live in `opencode-app/` and are synced into
`<data_dir>/opencode/.opencode/` on server startup.

- `opencode-app/agents/hippocompass.md` is the primary agent; it is
  instructed to stay responsive and delegate work to subagents:
  - `curator` — all graph writes via `hippocompass_*` tools
  - `librarian` — searches/reads the graph
  - `tutor` — quizzes on request
  - `sparring` — explores ideas and suggests connections
  - `researcher` — web research
- `opencode-app/agents/speech-normalizer.md` defines the `speech-normalizer`
  agent (`mode: subagent`, deny-all permissions so it has no tools, free
  `opencode-go/beam-contributor` model (same model as the other Hippocompass
  agents) with the lowest reasoning-effort variant `variant: low`). It is not
  a conversational subagent: the server invokes it in a stateless
  per-request session to rewrite read-aloud text into natural spoken language
  before Kokoro synthesis. The agent prompt alone handles emoji and symbols
  (there are no code-side normalization rules), and agent failure surfaces as
  an error rather than raw-text playback.
- `opencode-app/plugins/hippocompass.ts` registers the app tools
  (`hippocompass_graph`, `hippocompass_search`, `hippocompass_create_thought`,
  `hippocompass_update_thought`, `hippocompass_create_link`,
  `hippocompass_delete_link`, `hippocompass_delete_thought`) which call the
  authenticated Hippocompass HTTP API.
- `opencode-app/skills/hippocompass/SKILL.md` documents the graph modeling rules
  (children for hierarchy, jumps for parallel/translation, shared parents for
  cross-cutting categories).

## Auth, pairing and phone testing

Authentication is always on:

- On first run the server generates a password in
  `~/.local/share/hippocompass/password` (mode 0600). Set
  `HIPPOCOMPASS_PASSWORD` to override it.
- API clients use HTTP Basic auth with username `hippocompass` and the
  password or a session token.
- The web UI uses an HttpOnly `hippocompass_session` cookie (HMAC-SHA256 signed
  with the password, 400-day expiry). Pair links are one-time codes valid for
  5 minutes.

```sh
# One-time local pair link for the web UI
./target/debug/hippocompass-server pair

# Phone testing through OpenTunnel (adds/reuses a route to 127.0.0.1:4280)
./target/debug/hippocompass-server pair --remote
```

### Desktop launcher and client updates

`packaging/install.sh` installs:
- `~/.local/lib/hippocompass/bin/hippocompass` + `install.json` (unpacked
  per-user client install managed by `rune-update`; `--install-linux`)
- `~/.local/bin/hippocompass` (symlink to the installed client)
- `~/.local/bin/hippocompass-launch` (starts the server if needed, then execs
  the installed client; falls back to `target/{release,debug}/hippocompass`)
- `~/.local/share/applications/hippocompass.desktop`
- `~/.local/share/icons/hicolor/scalable/apps/hippocompass.svg`

```sh
cargo build --release -p hippocompass-client
./packaging/install.sh
```

For day-to-day development, `Space R` in the client spawns
`packaging/dev-reload.sh`, which waits for the old process, rebuilds the local
dev client, reinstalls it with `packaging/install.sh`, and relaunches through
`hippocompass-launch` (log:
`~/.local/state/hippocompass/dev-reload.log`). See
[Keyboard, modes, and commands](docs/client/keybindings.md#dev-client-reload).

The Rune client self-updates **the same way OpenCode Desktop does**: it embeds
the `rune-update` background service (the crate OpenCode ships), which checks
the update feed shortly after launch and every 10 minutes, streams and verifies
a `.tar.zst` (`size` + SHA-256) into a staging folder, validates the staged
binary with `--version`, and installs via an out-of-process `--apply-update`
helper that atomically swaps the install folder and relaunches.

- **Feed:** GitHub Releases `latest.json`
  (`https://github.com/aotomzda/hippocompass/releases/latest/download/latest.json`,
  Rune `schema: 1`; artifact URL is relative to the manifest).
- **UI:** the top bar shows the running version (`v0.1.0`) as a manual
  **Check updates** control; a verified staged update appears as an amber
  **Update `<version>` · Restart** pill, and downloading/installing show
  progress. Manual check failures become a compact top-bar
  `Update check failed · Retry` state (repeated clicks replace it; update
  status never spams the conversation transcript).
- **Release vs dev channel:** official release builds are compiled by
  `packaging/build-client-release.sh` with `HIPPOCOMPASS_BUILD_CHANNEL=stable`
  (`hippocompass 0.1.1 (stable)`). Local `cargo build`/`cargo run` builds
  default to the `dev` channel (`hippocompass 0.1.0 (dev)`), show a
  `v0.1.0 · dev` badge in the top bar, and do **not** run stable GitHub update
  checks unless `HIPPOCOMPASS_UPDATE_FEED` is explicitly set. Feed manifests
  must match the build channel (`stable` vs `dev`), so a local dev build can
  never be replaced by a GitHub stable release. `packaging/install.sh` switches
  the installed channel cleanly by replacing only the client prefix
  (`~/.local/lib/hippocompass`) and symlink; server data/DB/media/password/chat
  session in `~/.local/share/hippocompass` are untouched.
- **Install layout:** self-update only runs from an installed copy
  (`~/.local/lib/hippocompass`); `cargo run` from the repo and headless `--snap`
  runs intentionally keep the updater disabled.
- **Release:** `packaging/build-client-release.sh <version> dist` builds the
  versioned release binary, emits `hippocompass-<version>-linux-<arch>.tar.zst`
  and `latest.json`. The `Release client` workflow publishes them on a `v*` tag
  push (or manual workflow dispatch with `version`/`notes`), or publish
  manually with
  `gh release create "v<version>" dist/* --title "Hippocompass v<version>" --notes "…" --latest`.
- **Corner update button:** once an update is actually detected (staged ready,
  downloading, installing, or requiring a manual download), a floating amber
  update button appears at the top-right corner below the top bar; clicking it
  restarts into the staged update. The top-bar version chip remains the manual
  check control.
- **Dev feed override:** `HIPPOCOMPASS_UPDATE_FEED=http://127.0.0.1:<port>/latest.json`
  works in debug builds (loopback HTTP) when the manifest's `channel` matches
  the build channel (`dev` for local builds); `HIPPOCOMPASS_DISABLE_AUTOUPDATE=1`
  disables checks.

## HTTP API (scaffold)

| Route | Auth | Purpose |
| --- | --- | --- |
| `GET /` + `/app.js`, `/style.css` | public | Phone-friendly web UI shell |
| `GET /health` | public | Server + SQLite + sqlite-vec versions |
| `POST /api/auth` / `/api/auth/logout` | public | Password sign-in / clear cookie |
| `GET /auth/connect/{code}` | public (code) | Redeem one-time pair link (cookie + redirect, or JSON token) |
| `GET /api/graph` | required | All thoughts + links |
| `GET/POST /api/thoughts` | required | List / create thoughts |
| `PATCH/DELETE /api/thoughts/{id}` | required | Update / delete a thought |
| `GET/POST /api/links` | required | List / create links (`child` or `jump`) |
| `DELETE /api/links/{id}` | required | Delete a link |
| `POST /api/undo` | required | Undo a `create_thought` / `create_link` action |
| `GET /api/chat/history` | required | Conversation history from the OpenCode session |
| `POST /api/chat` | required | Send a user message to the Hippocompass agent |
| `GET /api/chat/events` | required | SSE stream of chat events (deltas, tool activity, action cards) |
| `POST /api/voice/transcribe` | required | Raw WAV body → Voxtype transcript |
| `GET /api/voice/voices` | required | Live Kokoro voice catalog (`VoiceCatalog`) with labels/order and `preview_version` |
| `POST /api/voice/preview` | required | Fixed sample preview for a `voice` (live-validated, Kokoro direct, persisted server preview cache; `X-Hippocompass-Preview-Cache` / `X-Hippocompass-Preview-Version`) |
| `POST /api/voice/speech` | required | Text + optional device-sent `voice` (default `bf_emma`, validated before the normalizer) → prompt-driven agent-normalized natural speech via `speech-normalizer` + Kokoro WAV read-aloud (in memory) |
| `GET /api/events` | required | SSE stream of domain events |
| `POST /api/pair` | required | Mint a one-time pairing code |

## Environment variables

| Variable | Default | Purpose |
| --- | --- | --- |
| `HIPPOCOMPASS_ADDR` | `127.0.0.1:4280` | App server bind address |
| `HIPPOCOMPASS_DATA_DIR` | `$XDG_DATA_HOME/hippocompass` or `~/.local/share/hippocompass` | Database, password file, media, chat session id, server preview cache (`cache/previews/`), and runtime OpenCode app workspace (`opencode/`, including synced app config at `opencode/.opencode/`) |
| `HIPPOCOMPASS_CONFIG` | `$XDG_CONFIG_HOME/hippocompass/config.json` or `~/.config/hippocompass/config.json` | Full file path override for the client-owned device JSON config (voice selection) |
| `HIPPOCOMPASS_CACHE_DIR` | `$XDG_CACHE_HOME/hippocompass/previews` or `~/.cache/hippocompass/previews` | Override the client-owned preview WAV cache directory |
| `HIPPOCOMPASS_PASSWORD` | generated file | Override server password |
| `HIPPOCOMPASS_SERVER_URL` | `http://127.0.0.1:4280` | Endpoint used by client/pair command |
| `HIPPOCOMPASS_OPENCODE_URL` / `HIPPOCOMPASS_OPENCODE_PASSWORD` | from OpenCode `service.json` | OpenCode server override |
| `HIPPOCOMPASS_WORKSPACE` | `<data_dir>/opencode` | Override the working directory for the OpenCode session/runtime app workspace |
| `HIPPOCOMPASS_NO_DEMO` | unset | Set to `1` to skip seeding the demo graph |
| `HIPPOCOMPASS_KOKORO_URL` | `http://127.0.0.1:8880/v1` | Kokoro TTS base URL for the local read-aloud service |
| `HIPPOCOMPASS_KOKORO_BIN` | unset (`$ROOT/packaging/kokoro-tts` if executable) | Override the Kokoro service program auto-started by the launcher |
| `HIPPOCOMPASS_KOKORO_DATA_DIR` | `$XDG_DATA_HOME/hippocompass/kokoro` or `~/.local/share/hippocompass/kokoro` | Kokoro runtime venv + model/voices installed by `packaging/kokoro-setup.sh` |
| `HIPPOCOMPASS_EMBEDDING_URL` | `http://127.0.0.1:8890/v1` | EmbeddingGemma endpoint (planned) |
| `HIPPOCOMPASS_DISABLE_AUTOUPDATE` | unset | Set to `1`/`true` to disable client update checks |
| `HIPPOCOMPASS_UPDATE_FEED` | GitHub Releases `latest.json` | Override the client update manifest URL (debug loopback HTTP allowed) |
| `HIPPOCOMPASS_UPDATE_INITIAL_DELAY_MS` | `10000` | Delay before the first background update check |
| `HIPPOCOMPASS_UPDATE_AUTO_INSTALL_ON_READY` | unset | Set to `1` to install a staged update automatically (testing) |
| `HIPPOCOMPASS_ROOT` | repo root resolved by the launcher | Exported by `hippocompass-launch` so the client can locate `packaging/dev-reload.sh`; also accepted by the launcher to find a source checkout |
| `HIPPOCOMPASS_RELOAD_SCRIPT` | unset (auto-discovered) | Override the dev-reload helper script path; otherwise the client finds `packaging/dev-reload.sh` from `HIPPOCOMPASS_ROOT` or its checkout location (tests/custom setups) |
| `HIPPOCOMPASS_VERSION` / `HIPPOCOMPASS_BUILD_CHANNEL` | crate version / `dev` (release script sets `stable`) | Compile-time identity embedded in builds; release workflow/script sets both for official releases |

## Pinned dependencies

Rune is pre-release; it is pinned to a `dev` revision in the workspace
`Cargo.toml`. The server's `psychoscript` crate uses the same revision Rune's
workspace pins so both sides share one version. Bump them together and verify
with `cargo check --workspace` (and Rune's `scripts/check_rune_pins.py` if
patches change).

## Credits & tools

Hippocompass stands on these projects and local tools:

- **[Rune](https://github.com/anomalyco/rune)** — native GPU-rendered Rust UI
  framework and runtime. We reuse Rune's **`rune-kit::Markdown`** component for
  conversation Markdown rendering (the same renderer OpenCode Desktop uses)
  and Rune's **`rune-update`** crate for verified client self-updates.
- **[OpenCode](https://github.com/anomalyco/opencode)** — local LLM server and
  agent runtime used as the chat backend, through app agents, subagents,
  tools, and skills in `opencode-app/` synced into the runtime app workspace
  (chat and read-aloud normalization both use
  the free `opencode-go/beam-contributor` model; read-aloud normalization
  uses the prompt-driven `speech-normalizer` agent with no tools and the
  lowest reasoning-effort variant, `variant: low`). Its chat UI and
  `rune-update`-based desktop updater were the reference for our chat
  layout, Markdown presentation, and client-update architecture.
- **[PsychoScript](https://github.com/anomalyco/psychoscript)** — confined,
  resumable JavaScript interpreter embedded for future card templates,
  automation, study rules, and hooks.
- **[Voxtype](https://github.com/peteonrails/voxtype)** — local push-to-talk
  speech-to-text; the server runs `voxtype transcribe` for voice clips.
- **[PipeWire](https://pipewire.org/) (`pw-record`, `pw-play`)** — microphone
  capture for in-app voice clips and in-memory read-aloud playback piped to
  `pw-play -`.
- **[SQLite](https://sqlite.org/)**, **FTS5**, and
  **[sqlite-vec](https://github.com/asg017/sqlite-vec)** — authoritative
  storage, full-text search, append-only event journal, and vector index.
- **[OpenTunnel](https://github.com/anomalyco/opentunnel)** — encrypted remote
  route used by `hippocompass-server pair --remote` for phone testing.
- **Kokoro TTS** ([hexgrad/kokoro](https://github.com/hexgrad/kokoro),
  [thewh1teagle/kokoro-onnx](https://github.com/thewh1teagle/kokoro-onnx)) —
  local offline read-aloud service (`packaging/kokoro-tts.py` on
  `kokoro-onnx` + Kokoro-82M ONNX model/voices, installed once by
  `packaging/kokoro-setup.sh`; OpenAI-compatible `/v1/audio/speech`
  returning in-memory WAV, plus `/v1/audio/voices` for the live voice list
  used by the voice picker and preview cache).
- **EmbeddingGemma** — planned/configured local embeddings service
  (`/v1/embeddings`, 768-d vectors) for semantic search and suggested grading.
- **Product inspiration:** [TheBrain](https://thebrain.com/) (associative
  focus-centered Plex) and [Anki](https://apps.ankiweb.net/) (spaced
  repetition).
- **Rust crates:** [axum](https://github.com/tokio-rs/axum),
  [Tokio](https://tokio.rs/) / [tokio-stream](https://docs.rs/tokio-stream/),
  [reqwest](https://github.com/seanmonstar/reqwest),
  [Serde](https://serde.rs/), [rusqlite](https://github.com/rusqlite/rusqlite),
  [thiserror](https://github.com/dtolnay/thiserror),
  [base64](https://github.com/marshallpierce/rust-base64),
  [RustCrypto HMAC](https://github.com/RustCrypto/MACs) /
  [SHA-2](https://github.com/RustCrypto/hashes),
  [uuid](https://github.com/uuid-rs/uuid), and Rune's workspace crates.
- **Build & release tools:** Rust/Cargo, `tar`, `zstd`, Git, GitHub Releases,
  and the GitHub CLI (`gh`).
