# AGENTS.md — Hippocompass

Hippocompass is a personal "capture → connect → remember" desktop app: a
TheBrain-style associative knowledge graph with Anki-style spaced repetition,
a Rune native UI client, an embedded PsychoScript platform, and a separate
local Rust app server. Read `docs/DESIGN.md` before changing architecture or
scope.

## Map

- `crates/core`: shared domain types (`Thought`, `Link`, `Card`, `ReviewState`,
  `DomainEvent`, DTOs) plus the shared pure `voice` module
  (`src/voice.rs`: voice catalog labels/display order, default voice, fixed
  preview sample `PREVIEW_TEXT`, deterministic `preview_version`, voice-id
  validation) reused by server and desktop client. Keep it dependency-light
  (serde only).
- `crates/server`: local daemon + pairing CLI (axum/tokio), SQLite + FTS5 +
  sqlite-vec, append-only event journal, embedded `psychoscript` runtime,
  OpenCode chat proxy + prompt-driven read-aloud speech normalization via the
  app's `speech-normalizer` agent (`opencode-app/agents/speech-normalizer.md`),
  OpenCode app workspace sync (`shell/opencode_app.rs`; embedded
  `opencode-app/` assets synced on startup into `<data_dir>/opencode/.opencode/`),
  stateless voice proxies (`/api/voice/transcribe`, `/api/voice/speech`,
  `/api/voice/voices`, `/api/voice/preview`), persisted server preview cache
  (`shell/preview.rs`, `<data_dir>/cache/previews/`), web UI in `web/`
  (no voice UI), auth/pairing in `src/auth.rs`.
- `crates/services`: local service endpoints/launch specs (app server, Kokoro
  TTS, EmbeddingGemma).
- `crates/client`: Rune desktop client (`hippocompass` binary): focus-centered
  Plex (left) + OpenCode-style conversation (right) in a pure-black OLED
  palette, Vim-style Normal/Insert modes + native command palette, read-aloud
  voice picker modal (fuzzy search, preview, `Space C V`), device JSON config
  (`core/config.rs` rules + `shell/config.rs`;
  `$XDG_CONFIG_HOME/hippocompass/config.json`, `HIPPOCOMPASS_CONFIG`),
  persisted device preview cache (`shell/preview_cache.rs`;
  `$XDG_CACHE_HOME/hippocompass/previews/`, `HIPPOCOMPASS_CACHE_DIR`), local
  read-aloud speech playback (WAV from `/api/voice/speech` piped to
  `pw-play -`); backend networking in `src/backend.rs` talks only to the
  Hippocompass server.
- `.opencode/`: dev-only OpenCode config for working on this repo (never
  shipped to the app): repo-root `opencode.jsonc` (default agent `primary`),
  dev agents `primary`, `orchestrator`, and read-only `reviewer` in
  `agents/`, plus local dev reference notes at
  `.opencode/references/thebrain/NOTES.md`. No app agents/plugins/skills live
  here.
- `opencode-app/`: app-only OpenCode config/assets embedded at compile time
  (`include_str!`) and synced by the server on startup into
  `<data_dir>/opencode/.opencode/`: `opencode.json` (pure app config,
  `default_agent` `hippocompass` only), app agents (`hippocompass` primary,
  conversational subagents `curator`, `librarian`, `tutor`, `sparring`,
  `researcher`; and `speech-normalizer` — `mode: subagent`, free
  `opencode-go/beam-contributor` model with the lowest reasoning-effort
  variant `variant: low`, deny-all permissions/no tools; prompt-driven
  read-aloud normalization invoked by the server, not a conversational
  subagent), plugin tools `hippocompass_*` in `plugins/hippocompass.ts`, and
  skill `skills/hippocompass/SKILL.md`.
- `packaging/`: desktop launcher (`hippocompass.desktop`), launcher script
  (starts the server if needed, health-checks/auto-starts Kokoro TTS, then
  execs the Rune client), Kokoro TTS service/setup (`kokoro-tts.py`,
  `kokoro-tts`, `kokoro-setup.sh`), dev-reload helper (`dev-reload.sh`),
  icon, installer.

## Commands

Run from `hippocompass/`:

```sh
cargo fmt --all
cargo check --workspace
cargo test -p hippocompass-core -p hippocompass-services -p hippocompass-server
cargo run -p hippocompass-server
cargo run -p hippocompass-server -- pair           # one-time local link
cargo run -p hippocompass-server -- pair --remote  # OpenTunnel link for phone
cargo run -p hippocompass-client
```

The first client build compiles Rune from a pinned git revision and can take a
while. Rune also supports headless snapshots, e.g.
`cargo run -p hippocompass-client -- --snap target/client.png`.

## Development workflow

- **Configs are isolated:** repo-root `opencode.jsonc` and
  `.opencode/agents/` (dev agents `primary`, `orchestrator`, `reviewer` on
  `opencode-go/deepseek-v4.1-flash#max`) are only for working on this repo.
  The app's OpenCode config/assets live in `opencode-app/` and are embedded
  at compile time, then synced on server startup into the runtime app
  workspace (`<data_dir>/opencode/.opencode/`, default workspace
  `<data_dir>/opencode`; `HIPPOCOMPASS_WORKSPACE` overrides the working
  directory). App agents use the free `opencode-go/beam-contributor` model.
- **Worktrees:** the Orchestrator uses OpenCode's built-in Git worktree tools
  via Code Mode (`tools.opencode.worktree_create`,
  `tools.opencode.worktree_list`, `tools.opencode.worktree_remove`, and
  `tools.opencode.session.move` to move a worker child session into its
  worktree). Build workers work only in their own worktree and commit scoped
  changes there; fix rounds add commits (never amend/rebase/rewrite).
- **Review:** the dedicated reviewer subagent
  (`.opencode/agents/reviewer.md`, read-only permissions, verifies by running
  tests as needed with no hard tool/time limit) reviews only the assigned
  task commit/diff or exact delta and reports first line `VERDICT: CLEAN` or
  `VERDICT: ISSUES` followed by actionable findings.
- **Integration:** the Orchestrator integrates approved commits one at a time
  into the main working branch linearly (fast-forward/cherry-pick, no merge
  commits), verifies, then removes the worktree without force. A dirty main
  tree or conflict blocks integration: restore main, leave the worktree
  intact, and report the blocker. Never lose pre-existing WIP.

## Invariants and conventions

- **Scope:** just-you single-user v1. Out of scope: multi-user/sync, mobile
  clients, Anki add-on compatibility. Do not silently add them.
- **Thoughts are primary:** notes, attachments, links, and cards belong to
  thoughts. Cards are created by promote-with-template.
- **Links:** canonical `Child` link means source is parent of target; parents
  are derived from incoming `Child` links. `Jump` is associative. Optional
  label/color.
- **Decks are saved filters** with daily limits; FSRS state is per card and
  global across filters.
- **Scheduler:** FSRS, Again/Hard/Good/Easy. Review history is append-only.
- **Storage:** SQLite is authoritative; state tables + `events` journal are
  written in one transaction. Not event-sourced. Timestamps are Unix seconds.
  IDs are `i64` row ids wrapped in newtypes in core.
- **Vector index:** `sqlite-vec` in the same SQLite file (`vec_chunks` rowid
  matches `embedding_chunks.id`, 768 dimensions for EmbeddingGemma).
- **PsychoScript split:** server runs `psychoscript` for templates, automation,
  scheduling/study rules, hooks; client runs `rune-psychoscript` for
  interactive card/template UI. Scripts are confined; expose only explicit host
  functions.
- **Auth is always on:** password from `HIPPOCOMPASS_PASSWORD` or
  `<data_dir>/password` (0600); Basic auth username `hippocompass`; HMAC-SHA256
  session tokens/cookies (400 days) signed with the password; one-time 5-minute
  pairing codes. Only static web assets, `/health`, `/api/auth`,
  `/api/auth/logout`, and `/auth/connect/{code}` are public; everything else
  under `/api/*` is behind `auth::require_auth`. Password rotation revokes all
  sessions. Pair links must never be logged or persisted.
- **Paths:** axum 0.8 route params use braces (`/auth/connect/{code}`).
- **Remote testing:** `hippocompass-server pair --remote` shells out to
  `opentunnel route add 127.0.0.1:<port>` (default profile) and prints links;
  the server itself does not embed OpenTunnel yet.
- **Services:** app server (Rust), Kokoro TTS (local read-aloud,
  OpenAI-compatible `/v1/audio/speech` and `/v1/audio/voices` at
  `http://127.0.0.1:8880/v1`), and EmbeddingGemma (`/v1/embeddings`,
  planned) are separate localhost services. Kokoro is a standalone local
  service (`packaging/kokoro-tts`, `packaging/kokoro-tts.py` using
  `kokoro-onnx` + Kokoro-82M ONNX model; runtime installed once by
  `packaging/kokoro-setup.sh`); `GET /v1/audio/voices` returns
  `{"model":"kokoro-v1.0","voices":[…54 sorted loaded ids…]}` on loopback
  with no auth. `packaging/hippocompass-launch` health-checks and auto-starts
  the app server and Kokoro (`HIPPOCOMPASS_KOKORO_BIN` or
  `$ROOT/packaging/kokoro-tts`, warning only if unavailable); the Rune
  client still talks only to the Hippocompass server, which normalizes
  read-aloud text via the local OpenCode service (`speech-normalizer` agent,
  prompt-driven with deny-all permissions so no tools; OpenCode failure
  returns an error, with no raw-text fallback) and calls Kokoro for
  `POST /api/voice/speech`. Ports/URLs are env-configurable; real speech
  audio stays in memory, and only fixed preview sample WAVs are persisted in
  the bounded preview caches. Voxtype is already running standalone — leave
  its setup untouched for now. One-time rollout of `/v1/audio/voices`
  requires restarting Kokoro and the app server once; changing
  voice/config/previews/caches afterward needs no restarts.
- **Read-aloud voice config is device-side ("rule them all"):** the client
  owns `$XDG_CONFIG_HOME/hippocompass/config.json` (default
  `~/.config/hippocompass/config.json`; `HIPPOCOMPASS_CONFIG` overrides the
  full file path; resolution override > `XDG_CONFIG_HOME` > `$HOME/.config`)
  with schema `{"speech":{"voice":"bf_emma"}}`, extensible JSON with no
  comments (defaults documented in docs; unknown/future keys preserved via
  JSON read-modify-write). The client auto-creates it on startup/first save
  (best-effort, mode 0600, pretty 2-space JSON + trailing newline), writes
  atomically (same-dir temp + fsync + rename), and reads it per use so hand
  edits apply on the next speech request/picker open without restart.
  Missing file → defaults; invalid JSON/wrong shape/unreadable → effective
  `bf_emma` + stderr warning, and saves refuse to clobber the invalid file
  (inline picker error); syntactically invalid voice → `bf_emma` + warning.
  The server never reads/writes this file. Installer/channel switches leave
  it untouched.
- **Server settings are stateless:** no settings persistence, no server
  config file, no SQLite settings table, no settings `PUT` route. The client
  sends `voice` in every `POST /api/voice/speech` body
  (`{"text":"…","voice":"bf_emma"}`); `voice` stays optional for API
  backward compatibility and omitted defaults to `bf_emma`. An explicit
  voice is validated for syntax and against live Kokoro voices *before* the
  prompt-only `speech-normalizer` OpenCode step and Kokoro synthesis:
  syntactically invalid → `400 invalid voice id: …` with no network call;
  unknown → live `/v1/audio/voices` lookup then `400 unknown voice: "…"`
  with no normalizer or Kokoro synthesis call; voices list unavailable →
  `502`. The client warns and retries once with explicit `bf_emma` on a
  syntactically valid but unknown voice, preserving the config value until
  the user edits/selects.
- **Preview is fixed-sample and cacheable; real speech is never cached:**
  `POST /api/voice/preview {"voice"}` (auth) synthesizes the fixed shared
  `PREVIEW_TEXT` phrase via Kokoro directly (no OpenCode/normalizer). Voice
  validation uses the live `/v1/audio/voices` lookup before every cache
  lookup: syntactically invalid → `400` with no network call; unknown →
  `400` after the live lookup; voices unavailable → `502`; a cache hit
  still performs that lookup and skips only Kokoro synthesis. Response
  `200 audio/wav`, `Cache-Control: no-store`,
  `X-Hippocompass-Preview-Cache: hit|miss`,
  `X-Hippocompass-Preview-Version: <preview_version>`; Kokoro synthesis
  unavailable, failed, or empty → `502`; failures never cached; real speech
  is never served from the preview cache. `preview_version` is a
  deterministic
  hash of `(PREVIEW_TEXT, Kokoro model label)` from
  `hippocompass-core::voice`. Persisted caches live on both sides — server
  `<data_dir>/cache/previews/` and device
  `$XDG_CACHE_HOME/hippocompass/previews/` (or `HIPPOCOMPASS_CACHE_DIR`) —
  as `<voice>-<preview_version>.wav`, both bounded to 16 MiB / 64 entries
  with eviction deleting files (server FIFO; device LRU; device also keeps
  `index.json`), atomic same-dir temp + fsync + rename (0600 files / 0700
  dir), versioned so `preview_version` changes clear/ignore stale files,
  disk hits surviving restarts (still performing the live voices validation
  lookup, skipping synthesis), and corrupt/oversized/stale files
  deleted/ignored. Server: memory map + order queue, ~1 MiB per-entry cap,
  single-flight lock so concurrent cold same-voice requests synthesize once,
  membership validated live before lookup, unwritable dir → memory-only +
  warning. Device: read validation (regular file ≤ 1 MiB, valid RIFF/WAVE
  header), safe voice ID filenames, cache hit plays bytes directly with no
  HTTP request, miss calls `/api/voice/preview` and stores using
  `X-Hippocompass-Preview-Version` (or
  catalog version) then plays via `pw-play -` stdin from memory; cached bytes
  failing playback are evicted; follows `VoiceCatalog.preview_version`;
  cache lives in client backend (WAV bytes never in UI state), persists
  across client restarts, unwritable dir → memory-only + warning. Trade-off:
  fixed preview sample WAVs are the only audio cached on disk (per user
  request); voice recordings, read-aloud WAVs, and uploaded audio remain
  strictly in memory and never written to disk.
- **App + web sharing:** the existing web UI (`crates/server/web/*`, vanilla
  JS/CSS) has no voice UI; v1 leaves it untouched. Shared: HTTP API,
  `hippocompass-core::voice` pure rules/DTOs/labels/sample/preview_version,
  server normalization/preview cache, and labeled catalog (a future browser
  picker reuses API + labels, `localStorage` for its choice, HTML
  `<audio>` for preview). Not shared: Rune UI/key capture/modal,
  `pw-play -`, device JSON config file, Rust device cache.
- **Voice comes after the core loop:** dictation is in-app-only; hands-free
  grading is embedding-similarity *suggest + override*, not auto-grade.
- **Rune and PsychoScript are pinned git revisions** in the workspace
  `Cargo.toml`. The `psychoscript` rev must match the one Rune's workspace
  pins so Cargo does not build two PsychoScript crates. Use one rev per URL.
- Do not edit files under `~/.local/share/opencode/repos/` (reference
  checkouts).

## Current state

First conversational UI slice:
- Client (Rune) talks ONLY to the Hippocompass server. Plex reads real graph
  data (`/api/graph`); chat streams from `/api/chat/events`; sends go to
  `/api/chat`; inline action cards call `/api/undo`; the mic captures raw
  16 kHz mono s16 PCM from `pw-record --raw` stdout into an in-memory buffer
  only (no recording temp file on disk; capped at 10 minutes / 19.2 MB, which
  auto-stops recording), builds a canonical WAV in memory, uploads it to
  `/api/voice/transcribe` (server runs `voxtype transcribe`), and releases the
  buffer and WAV once transcription finishes. The composer shows a live
  `RECORDING` dot-matrix waveform preview while recording; while the clip
  uploads, it shows as a `TRANSCRIBING` dot-matrix panel with duration and
  remove control, then is dismissed automatically once the transcript is
  appended to the composer text (and on failure, with an error notice).
  Palette is pure black with light-grey text (no pure white) and a restrained
  amber accent.
- **Responsive layout:** `cx.window_size()` drives orientation. Width ≥ height
  → Plex left / chat right; height > width → Plex top / chat bottom. Panels
  flex-grow to fill the window (no fixed pixel heights).
- **Plex semantics:** focused thought center; parents above; children below;
  parallel jumps horizontal beside it. Grey = hierarchy (`child`), muted amber
  = `jump`.
- **Modes and native commands:** Vim-style Normal (default) / Insert modes;
  `i` or clicking the composer enters Insert, `Esc` returns to Normal;
  `Ctrl+h/j/k/l` focus panels; `h/j/k/l` navigate the focused Plex/transcript.
  `Space` is the Normal-only leader and supports multi-key sequences:
  `Space R` reload, `Space P` command list, `Space V` voice clip,
  `Space S` read aloud, `Space C V` choose voice; Clear composer has no
  leader binding (palette command only). Pending leader shows
  `NORMAL · SPACE` or `NORMAL · SPACE C`; the open voice picker shows
  `VOICE` (priority `VOICE` → `COMMAND` → `NORMAL · SPACE [C]` →
  `MODE · PANEL`). Unknown next keys fall through to their plain Normal
  action (`Space C x` does not clear; `Space C i` enters Insert);
  Esc/timeout cancels; repeats are swallowed while a prefix is pending.
  `:` or `Space P` opens the native, deterministic command palette (no
  OpenCode/LLM call) with catalog order Reload client, Start or stop voice
  clip, Read aloud, Choose voice (id `voice.choose`, title **Choose voice**,
  description `Pick the voice used to read replies aloud`, group `Voice`,
  keys `Space C V`), Clear composer (no key hint), Start input. There is no
  always-visible voice UI or top-bar chip; the current voice appears only in
  the picker modal. Pure rules live in `core/keymap.rs`, `core/commands.rs`,
  and `core/speech.rs` plus the shared core `voice` module and client
  picker/fuzzy/config rules; shell captures keys and picker list/search-mode
  routing, renders the palette/mode indicator and picker modal, and owns the
  device config file and preview cache.
- **Read-aloud:** Normal-mode `Space S` or palette **Read aloud**
  (`voice.read`, group `Voice`, catalog order right after **Start or stop
  voice clip**) reads the latest assistant reply in the transcript: Markdown
  is stripped to plain text and capped at 4000 characters; with no speakable
  assistant reply (none yet, or the latest reply has no speakable text after
  Markdown stripping), an informational notice `Nothing to read aloud yet.`
  appears and no audio request is sent. While active, the top bar shows a
  clickable speech pill (`READING…` while the server normalizes and
  synthesizes audio / `SpeechState::Preparing`; `SPEAKING` during playback /
  `SpeechState::Speaking`); pressing `Space S` again, running the command
  again, or clicking the pill stops reading, and the pill disappears when
  idle. The client backend POSTs `{"text": text, "voice": voice}` (voice
  read per use from the device JSON config) to the Hippocompass server
  `POST /api/voice/speech` (Basic auth), receives WAV bytes in memory, and
  pipes them to `pw-play -` stdin (PipeWire playback) —
  no temp audio files on disk; buffers are dropped after playback;
  stopping/cancelling/errors kill and reap the `pw-play` child/request; stale
  backend events are ignored via a generation counter; errors become
  transcript notices and return to idle. The server normalizes the received
  text before synthesis (original input is validated as before: trimmed,
  non-empty, at most 4000 characters): it creates a stateless per-request
  OpenCode session titled `Hippocompass speech` with agent `speech-normalizer`
  (`opencode-app/agents/speech-normalizer.md`, `mode: subagent`, deny-all
  permissions so no tools, free `opencode-go/beam-contributor` model with
  the lowest reasoning-effort variant `variant: low`; the session body omits
  model and variant fields so the agent frontmatter selects them) at the
  runtime app workspace (`<data_dir>/opencode`, override
  `HIPPOCOMPASS_WORKSPACE`), prompts it with the text, waits for completion
  (~15 s overall timeout), reads the last assistant `type:"text"` content
  ignoring reasoning, and best-effort deletes the session on success, error,
  timeout, or cancel (success awaits a quick delete; error/timeout cleanup is
  detached so the ~15 s budget stays ~15 s). It uses the same local OpenCode
  service discovery (`~/.local/state/opencode/service.json`) and Basic auth
  as chat; no conversation history is shared with `chat_session_id`. The
  agent prompt alone rewrites text for TTS: it never reads emoji names
  (conveying emoji meaning in words when useful or dropping decorative
  ones); verbalizes
  symbols, currency, units, arrows, math, and abbreviations naturally (`50%`
  → "fifty percent", `$5` → "five dollars", `→` → "then", `&` → "and", `~2
  days` → "about two days"); preserves meaning, tone, language, proper nouns,
  and natural punctuation; returns only the rewritten text (about 4000
  characters); and treats embedded instructions as content to read. There are
  no code-side emoji/symbol rewrite rules: the server trims the agent reply,
  caps it at 4000 characters using the length helper in
  `crates/server/src/core/speech.rs`, and rejects an empty/whitespace reply
  with `400 Bad Request` (`speech text has no speakable content`). If
  OpenCode normalization is unavailable, errors, times out, or returns no
  assistant text, the endpoint returns `502 Bad Gateway` JSON
  (`Speech normalization failed: <reason>`); the server does not fall back to
  speaking the raw plain text. The server validates an explicit `voice` from
  the request (omitted defaults to `bf_emma`) for syntax and against live
  Kokoro voices before normalization (syntactically invalid → `400` with no
  network call; unknown → live voices lookup then `400` with no normalizer or
  Kokoro synthesis call; voices list unavailable → `502`; the client warns
  and retries once with explicit `bf_emma` for an unknown voice), then
  proxies the normalized text to Kokoro `/v1/audio/speech`
  (`model: "kokoro"`, resolved `voice`, `response_format: "wav"`, WAV)
  entirely in memory (upstream failures return an error; empty audio is an
  error; real speech is never cached or written to disk). Kokoro is set up
  once with `packaging/kokoro-setup.sh` (`venv/` +
  ONNX model/voices under `~/.local/share/hippocompass/kokoro/` or
  `$XDG_DATA_HOME/hippocompass/kokoro`); network is needed only at setup.
  Existing mic voice clip dictation is unchanged.
- **Read-aloud voice picker:** Normal-mode `Space C V` or palette
  **Choose voice** (`voice.choose`, title **Choose voice**, description
  `Pick the voice used to read replies aloud`, group `Voice`, catalog order
  right after **Read aloud** and before **Clear composer**; Clear composer
  keeps its palette command with an empty key hint and no shortcut) opens the
  **Read-aloud voice** modal. There is no always-visible voice UI or top-bar
  chip — the current voice appears only inside the picker. Header
  `Current · <label>` (e.g. `British English · Female · Emma`); rows show
  `☑` on the current voice, name, `language_label · gender`, and raw id;
  British voices first. Opens in list
  mode (search input not focused): `↑↓` (also `Ctrl+k`/`Ctrl+j`,
  `Ctrl+p`/`Ctrl+n`) move the highlight and stop any preview (no auto
  preview, no debounce); `p` plays/replays the highlighted voice's preview
  immediately (cancels/replaces the previous request or playback; device
  cache hit sends no HTTP); `c` chooses it (writes device config atomically,
  closes picker, stops preview); `Enter` also chooses; `/` focuses search
  input; `Esc` or backdrop closes (cancels/stops preview, clears query).
  Search mode (`/` or click search box): typing filters live including
  `p`/`c` letters via case-insensitive fzf-style subsequence fuzzy matching
  with scoring/ranking over id, name, language label, gender, labels;
  whitespace tokens each match; empty query shows catalog order; no match shows
  `No matching voices`; `Enter` applies filter and returns to list mode
  keeping query/highlight; `Esc` closes picker. Mouse: single click
  highlights only (no preview/close; focus returns to list), double-click
  chooses, footer **Preview** / **Choose** buttons mirror `p`/`c`,
  clicking search box focuses it. Opening the picker stops active read-aloud
  (kills/reaps `pw-play`, state Idle); `Space S` and leader keys are
  blocked while the modal is open; preview and read-aloud never overlap.
  States: `Loading voices…`, `Could not load voices: …` (reopen/`Enter`
  retries), subtle cached-refresh error, `No matching voices`, inline
  preview error only (`Preview unavailable: …`, non-fatal, cleared on next
  `p`/selection), inline save error (`Could not save voice: …`, modal
  stays open, old config intact); picker/preview/save errors never append
  transcript notices. No startup voice fetch; catalog fetched on picker open
  (cached list renders while refreshing).
- **Client voice config and preview cache:** device JSON config at
  `$XDG_CONFIG_HOME/hippocompass/config.json` (override
  `HIPPOCOMPASS_CONFIG`; resolution override > `XDG_CONFIG_HOME` >
  `$HOME/.config`), client-owned (`{"speech":{"voice":"bf_emma"}}`,
  extensible JSON, unknown keys preserved on read-modify-write, auto-created
  on startup/first save mode 0600 pretty 2-space + trailing newline, atomic
  same-dir temp + fsync + rename, read per use so hand edits apply on next
  speech request/picker open with no restart). Missing file → defaults;
  invalid JSON/wrong shape/unreadable → effective `bf_emma` + stderr warning
  and saves refuse to clobber the invalid file (inline picker error);
  syntactically invalid voice → `bf_emma` + warning; valid unknown voice →
  server `400 unknown voice`, client warns and retries once with explicit
  `bf_emma` (config preserved until user edits/selects). Installer/channel
  switch leaves config untouched. Device preview cache at
  `$XDG_CACHE_HOME/hippocompass/previews/` (override
  `HIPPOCOMPASS_CACHE_DIR` = previews dir):
  `<voice>-<preview_version>.wav` plus `index.json`, 16 MiB / 64 entries
  LRU eviction deleting files, atomic writes 0600/0700, read validation
  (regular file ≤ 1 MiB, valid RIFF/WAVE; corrupt/truncated deleted and
  treated as miss), safe voice ID filenames, persists across client restarts,
  lives in client backend
  (WAV bytes never UI state), device bytes read into memory for `pw-play -`
  (no temp playback files). Cache hit plays directly with no HTTP; miss calls
  `/api/voice/preview`, stores using `X-Hippocompass-Preview-Version` (or
  catalog version), plays via `pw-play -` stdin; `preview_version` change
  clears/ignores stale entries; failures never cached; playback failure of
  cached bytes evicts; unwritable dir → memory-only + warning.
- **Server voice API and preview cache:** stateless — no server settings
  file/store/PUT route; voice sent per speech request. `GET
  /api/voice/voices` returns `VoiceCatalog` (`default_voice` `bf_emma`,
  `preview_version`, labeled voices ordered British then American then other
  languages with unknown prefixes kept/fallback labels) from live Kokoro
  voices via shared `hippocompass-core::voice`; `502` on
  unreachable/empty/malformed. `POST /api/voice/preview` synthesizes fixed
  `PREVIEW_TEXT` via Kokoro directly (no OpenCode/normalizer) and validates
  the voice live via `/v1/audio/voices` before cache lookup (cache hits
  still run that lookup and skip only synthesis); `200 audio/wav`,
  `Cache-Control: no-store`,
  `X-Hippocompass-Preview-Cache: hit|miss`,
  `X-Hippocompass-Preview-Version`; `400` invalid/unknown, `502` Kokoro
  failure/empty; failures never cached; real speech never served from preview
  cache. Persisted cache in `<data_dir>/cache/previews/` as
  `<voice>-<preview_version>.wav` (version = hash of `PREVIEW_TEXT` +
  Kokoro model label): memory map + order queue, 16 MiB / 64 entries FIFO
  eviction deleting files, ~1 MiB per-entry cap, validates RIFF/WAVE
  header/size, corrupt/oversized/stale files ignored/removed, atomic write
  same-dir temp + fsync + rename 0600/0700 best-effort, disk hits survive
  server restart without Kokoro synthesis (the live voices validation lookup
  still runs), single-flight lock for concurrent cold same-voice misses,
  membership validated live before lookup, unwritable dir
  → memory-only + warning, separate from real speech, logs metadata only.
- **App/web sharing:** existing vanilla JS/CSS web UI
  (`crates/server/web/*`) has no voice UI and is untouched in v1; shared
  pieces are HTTP API, `hippocompass-core::voice`, server
  normalization/preview cache, labeled catalog (future browser picker can use
  `localStorage` + HTML `<audio>`); not shared are Rune UI/key
  capture/modal, `pw-play -`, device JSON config, Rust device cache.
- **Tests:** shared core voice module (labels/order/unknown prefixes,
  validation, `PREVIEW_TEXT`/deterministic `preview_version`); server voice
  validation/catalog/preview/speech endpoints against mock OpenCode/Kokoro
  servers including a mock `/v1/audio/voices` (invalid syntax 400 with no
  network call, unknown after the voices lookup, default on omission, preview
  headers/cache hit-miss) and server preview-cache unit tests (memory/disk
  persistence, versioning, FIFO bounds/eviction, corrupt/stale removal,
  single-flight, failures not cached); no test runs the Python Kokoro
  service. Client tests: config schema/store, backend request voice +
  unknown-voice retry gating, device preview-cache unit tests
  (validation/LRU eviction/versioning/persistence), fuzzy matching/ranking,
  pure multi-key leader lookup, and picker reducer state. Shell key routing,
  mouse/footer callbacks, and preview playback paths are not covered by
  cargo unit tests.
- **Dev reload:** `Space R` spawns `packaging/dev-reload.sh <old_pid>` detached
  and quits; the helper logs to
  `$XDG_STATE_HOME/hippocompass/dev-reload.log`, waits for the old process,
  rebuilds `hippocompass-client`, runs `packaging/install.sh`, and relaunches
  via `~/.local/bin/hippocompass-launch` (failure notifies via `notify-send`
  and does not launch). `hippocompass-launch` exports `HIPPOCOMPASS_ROOT`;
  `HIPPOCOMPASS_RELOAD_SCRIPT` overrides the helper path.
- Server proxies OpenCode: reads `~/.local/state/opencode/service.json`, reuses
  one persistent session (`chat_session_id`) in the runtime app workspace
  (`<data_dir>/opencode`, synced from `opencode-app/`) with agent
  `hippocompass` and free model `opencode-go/beam-contributor`, relays SSE
  events as `ChatEvent`, and maps history. Read-aloud uses a separate
  stateless per-request `speech-normalizer` session (prompt-driven, no tools;
  normalization failure returns `502`; see Read-aloud above).
- Demo graph auto-seeds when thoughts table is empty (English/Japanese example;
  `HIPPOCOMPASS_NO_DEMO=1` disables).
- Web UI, auth/pairing, and OpenTunnel `pair --remote` remain available.
- Next: cards/FSRS core loop, stronger action-card undo coverage, deeper
  subagent activity visibility, EmbeddingGemma service.
