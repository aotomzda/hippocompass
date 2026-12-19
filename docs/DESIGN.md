# Hippocompass — Design

**Status:** first conversational Rune UI slice implemented on top of the M0
scaffold; LLM/voice core slice is the current focus.
**Name:** Hippocompass (hippocampus + compass, memory center + navigation).
**Home:** `2026-12-14-brain/hippocompass/`

## 1. Vision

Hippocompass is a personal **capture → connect → remember** app. It gives you a
TheBrain-style associative knowledge network for thoughts, notes, links, and
attachments, then lets you promote anything into Anki-style spaced-repetition
cards and review them in the same place. The local voice loop is being built
out: in-app dictation and read-aloud are in place, while hands-free review
comes after the core loop works.

It is a single-user, local-first desktop application built with the **Rune**
native UI framework and an **embedded PsychoScript** scripting layer (confined,
resumable JavaScript) on both sides of a client/server split.

## 2. Decisions at a glance

| Area | Decision |
| --- | --- |
| Audience | Just you in v1; personal tool, no accounts |
| Explicitly out of scope v1 | Multi-user & sync, mobile clients, Anki add-on compatibility |
| App shape | Rune desktop client + separate local Rust app server |
| Client/server pattern | OpenCode-style local daemon: server owns data/ops; thin clients over HTTP + streaming events; CLI possible later |
| Web UI | Mobile-friendly single-page web client served by the app server at `/` (works on phone browsers) |
| Auth | Server password (file/env), HTTP Basic auth, HMAC-signed session cookie/token (400 days), one-time 5-minute pairing links; password rotation revokes sessions |
| Remote access | Optional OpenTunnel route for phone testing: `hippocompass-server pair --remote`; tunnel daemon owns TLS, relay never sees plaintext |
| Corpus model | **Thoughts primary**; notes, links, attachments, cards hang off thoughts |
| Links | Parent/child hierarchy + jumps, with optional labels and colors; multiple parents allowed |
| Card creation | Promote a thought (or span in its note) with a template, preview, save |
| Card types v1 | Basic front/back, Reversed, Cloze, Type-in answer, Audio prompt/answer (image occlusion later) |
| Decks | **Saved filters** over thoughts/cards with daily new/review limits (no deck containers) |
| Scheduler | FSRS with Again/Hard/Good/Easy, customizable through Psychoscript |
| Review UX | Both: quick overlay in the Plex + dedicated full-screen reviewer |
| Search | FTS5 full-text + filters; semantic search via embeddings + sqlite-vec (phase 2) |
| Database | SQLite (WAL) + sqlite-vec in the same file + append-only event journal + media folder |
| PsychoScript | Server: templates, user automation scripts, scheduling/study rules, hooks. Client: interactive card template rendering via `rune-psychoscript` |
| Embeddings | Separate local OpenAI-compatible `/v1/embeddings` service running EmbeddingGemma |
| TTS | Separate local Kokoro service (`packaging/kokoro-tts`) exposing OpenAI-compatible `/v1/audio/speech`, behind server-side natural-speech normalization via the prompt-driven app `speech-normalizer` agent (`opencode-app/agents/speech-normalizer.md`; no code-side rewrite rules) |
| STT | Voxtype is already running standalone on this machine; leave its setup untouched for now and integrate it after the core loop |
| Hands-free grading | Voxtype transcript → EmbeddingGemma similarity vs expected answer → **suggested grade**, user confirms/overrides |
| Dictation scope | In-app only: push-to-talk targets the active note/card field; can attach audio to the thought |
| Service lifecycle | Launcher ensures the app server and health-checks/auto-starts Kokoro (`packaging/kokoro-tts`), warning only on failure; dev can run services manually; embedding service not yet implemented |
| v1 cut | Core loop first, voice and semantic features next |
| License | Not chosen yet |

## 3. Relationship to the reference projects

Hippocompass borrows ideas, not code compatibility:

- **Anki** (`ankitects/anki`): spaced repetition, note/card distinction, card
  templates, review log, stats and forecast. No `.apkg` fidelity or add-on
  compatibility in v1.
- **TheBrain** (`thebrain.com`): the Plex (focus-centered animated network),
  thoughts and links, parents/children/jumps, notes and attachments, tags/types.
  UI notes are captured in `.opencode/references/thebrain/NOTES.md`.
- **OpenCode** (`anomalyco/opencode`): local daemon + thin client pattern,
  HTTP + streaming events, agent-friendly local API, desktop app built on Rune.
- **Rune** (`anomalyco/rune`): GPU-rendered native Rust UI framework. Pre-release;
  pin a dev revision.
- **PsychoScript** (`anomalyco/psychoscript`): confined, resumable JavaScript
  interpreter. Rust crate used server-side; `rune-psychoscript` embeds the same
  language in the Rune client for UI/template scripting.
- **Voxtype** (`peteonrails/voxtype`): local push-to-talk speech-to-text.
  Already installed and running standalone; integration is deferred.
- **Kokoro** (`hexgrad/kokoro`, `thewh1teagle/kokoro-onnx`): local open-weight
  text-to-speech model (Kokoro-82M ONNX), wrapped as a standalone offline
  OpenAI-compatible service (`packaging/kokoro-tts.py`).
- **EmbeddingGemma**: local open embedding model, wrapped as a standalone
  OpenAI-compatible embedding service.

## 4. Domain model

### 4.1 Thoughts

A **thought** is the primary object:

- unique id (`i64` row id in SQLite)
- `title` (short text)
- `note_markdown` (Markdown note; hybrid WYSIWYG editor in the client)
- optional `thought_type`
- `tags` (normalized: trimmed, sorted, deduplicated)
- timestamps (`created_at`, `updated_at`, Unix seconds)
- derived: attachments, outgoing/incoming links, cards

Thoughts can be promoted into cards. Nothing forces a thought to be a card;
most knowledge-graph nodes stay plain thoughts, and the ones worth remembering
become cards.

### 4.2 Links

TheBrain-style navigation exposes parents, children, and jumps.

- Stored link direction is `source → target`.
- `LinkKind::Child` means **source is a parent of target**; a thought's parents
  are derived from incoming `Child` links. Multiple parents are allowed.
- `LinkKind::Jump` is an associative jump with no hierarchy implied.
- Every link may carry an optional `label` and `color`.
- Deleting a thought cascades to its links, attachments, cards, and review data.

The client presents these as **Parents / Children / Jumps** around the focused
thought in the Plex.

### 4.3 Cards and templates

Card creation is **promote with template**:

1. Pick a thought (or a span inside its note).
2. Choose a template/type and fill or confirm fields.
3. Preview the generated card, then save.

Card kinds shipping in v1:

- **Basic** — front/back.
- **Reversed** — generate both directions from one thought.
- **Cloze** — hide spans inside note text.
- **Type-in** — type the answer; compare against the expected answer (normalized
  text; embedding similarity may assist later).
- **Audio** — audio as prompt and/or answer (TTS or recorded).

A card belongs to one thought and one template. Templates are reusable records
whose logic lives in Psychoscript; the server generates/stores card content
(`front`, `back`) and the client renders interactive templates through its
embedded `rune-psychoscript` VM.

### 4.4 Decks as saved filters

Instead of Anki-style deck containers, a **deck is a saved filter**:

- `name`, filter `query`, `daily_new_limit`, `daily_review_limit`.
- A filter can match cards by text, tags, types, link neighborhood, due state,
  etc. (query syntax defined with the queue builder).
- A card can appear in several saved filters. **FSRS state is per card and
  global**; reviewing it in one filter updates its state everywhere.
- Daily limits are tracked per saved filter per day.

### 4.5 Scheduling (FSRS)

- FSRS state per card: memory state (`new`, `learning`, `review`, `relearning`),
  due time, stability, difficulty, reps, lapses, last review time.
- Grades: `again`, `hard`, `good`, `easy`.
- Every review is appended to `review_log`, including optional transcript and
  similarity for hands-free reviews.
- Default FSRS logic lives in Rust for speed and correctness. Psychoscript
  extensions cover custom study rules and scheduler customization; they consume
  card/state data through host functions and cannot rewrite review history.

### 4.6 Review modes

Both modes share the same queue and card renderer:

1. **In-Plex overlay** — review the focused thought in the graph; neighbors stay
   visible for context.
2. **Dedicated full-screen reviewer** — focused session with progress and a
   summary at the end.

Keyboard grading is always available; voice review is layered on later.

## 5. Voice and semantic layer (voice slice in progress)

### 5.1 Services

| Service | Shape | Default endpoint |
| --- | --- | --- |
| App server | Rust daemon (`axum`/`tokio`) | `http://127.0.0.1:4280` |
| Kokoro TTS | Local stdlib Python service (`packaging/kokoro-tts.py`, `kokoro-onnx` + Kokoro-82M ONNX), OpenAI-compatible `/v1/audio/speech` (WAV) + `/v1/audio/voices` (live voice list) | `http://127.0.0.1:8880/v1` |
| EmbeddingGemma | Standalone service, OpenAI-compatible `/v1/embeddings` | `http://127.0.0.1:8890/v1` |
| Voxtype | Existing user-run installation | untouched for now |

Kokoro TTS is implemented as a local offline service (`packaging/kokoro-tts.py`,
wrapped by `packaging/kokoro-tts`) serving `POST /v1/audio/speech` with JSON
`model`/`input`/`voice`/`response_format` and returning WAV, plus
`GET /v1/audio/voices` returning
`200 {"model":"kokoro-v1.0","voices":[…54 sorted loaded ids…]}` (loopback, no
auth), `GET /health`, and `GET /v1/health`. Defaults: British female voice
`bf_emma` (language `en-gb`), model label `kokoro`, response format `wav`
only, text trimmed and max 4000 characters; synthesis happens entirely in
memory (no temp audio files on disk) and model/voices load once.
`packaging/kokoro-setup.sh` installs its runtime under
`~/.local/share/hippocompass/kokoro/` (or `$XDG_DATA_HOME/hippocompass/kokoro`,
override `HIPPOCOMPASS_KOKORO_DATA_DIR`): a Python 3.13 venv with
`kokoro-onnx` (via `uv`) and `models/kokoro-v1.0.onnx` +
`models/voices-v1.0.bin` downloaded from the `thewh1teagle/kokoro-onnx`
model-files-v1.0 release. Network access is needed only at setup; runtime
synthesis is offline.

Ports and URLs are configurable through environment variables
(`HIPPOCOMPASS_SERVER_URL`, `HIPPOCOMPASS_KOKORO_URL`,
`HIPPOCOMPASS_KOKORO_BIN`, `HIPPOCOMPASS_KOKORO_DATA_DIR`,
`HIPPOCOMPASS_EMBEDDING_URL`, app server bind `HIPPOCOMPASS_ADDR`).

### 5.2 Lifecycle

Service lifecycle is currently handled by `packaging/hippocompass-launch`, not
full in-client supervision. After ensuring the app server is healthy
(`GET <HIPPOCOMPASS_SERVER_URL>/health`, auto-starting the server if needed),
the launcher checks Kokoro health at `$HIPPOCOMPASS_KOKORO_URL/health` (default
`http://127.0.0.1:8880/v1`). If unreachable, the URL is loopback (`127.0.0.1`,
`localhost`, or `[::1]`), and a Kokoro program exists (`HIPPOCOMPASS_KOKORO_BIN`
if set, else `$ROOT/packaging/kokoro-tts` when executable), it starts it
detached with output appended to `$XDG_STATE_HOME/hippocompass/kokoro.log` and
waits up to ~6 s for health. Non-loopback URLs are health-checked only: the
launcher does not start a local Kokoro program and warns immediately. Any
failure only warns on stderr; the client still launches and read-aloud fails
until the service is reachable. In development any service may be run manually
and pointed at with environment variables. The embedding service remains
planned. Rollout of the Kokoro `/v1/audio/voices` endpoint requires one
one-time Kokoro + app-server restart; changing voice/config/previews or
caches afterward needs no restarts.

Voxtype is deliberately excluded from supervision in the current milestone: the
existing standalone setup stays as-is.

### 5.3 Dictation and read-aloud

- **Dictation:** in-app-only push-to-talk. The active note/card text field is the
  target; transcripts can also be stored as audio attachments on the thought.
- **Read-aloud (implemented for the conversation transcript):** Normal-mode
  `Space S` or the palette **Read aloud** command (listed right before
  **Choose voice**) reads the latest assistant reply aloud: Markdown is
  stripped to plain text and capped at 4000 characters; when there is no
  speakable assistant reply (none yet, or the latest reply has no speakable
  text after Markdown stripping), a non-error notice `Nothing to read aloud
  yet.` appears and no request is sent. The client reads the voice from its
  device JSON config per use and POSTs `{"text": text, "voice": voice}` to
  `POST /api/voice/speech`; the server is stateless for voice settings (no
  config file, SQLite settings table, or settings `PUT` route) and accepts
  an omitted `voice` as `bf_emma` for API backward compatibility. An
  explicit voice is validated for syntax and against live Kokoro voices
  *before* the normalizer and Kokoro synthesis (syntactically invalid →
  `400 invalid voice id: …` with no network call; unknown → live voices
  lookup then `400 unknown voice: "…"` with no normalizer or Kokoro
  synthesis call; voices unavailable → `502`); on an unknown voice the
  client warns and retries once with explicit `bf_emma`, preserving the
  config value until edited/selected. The server validates the original text
  (trim, non-empty, at most 4000 characters; else `400 Bad Request`) and
  normalizes it into natural spoken language before Kokoro synthesis using a
  stateless per-request OpenCode session titled
  `Hippocompass speech` with the app `speech-normalizer` agent
  (`opencode-app/agents/speech-normalizer.md`, `mode: subagent`, deny-all
  permissions so no tools, free `opencode-go/beam-contributor` model with
  the lowest reasoning-effort variant `variant: low`; the session body omits
  model and variant fields so the agent frontmatter selects them): create
  the session at the runtime app workspace (`<data_dir>/opencode`, override
  `HIPPOCOMPASS_WORKSPACE`), prompt it with `{text}`, wait for
  completion (~15 s overall timeout), read the last assistant `type:"text"`
  content ignoring reasoning, and delete the session best-effort on success,
  error, timeout, or cancel (success awaits a quick delete; error/timeout
  cleanup is detached so the ~15 s budget stays ~15 s), using the same
  `~/.local/state/opencode/service.json` discovery and Basic auth as chat (no
  conversation history is shared with the chat session). The agent prompt
  alone rewrites text for TTS: never reads emoji names (conveying emoji
  meaning in words when useful or dropping decorative ones); verbalizes
  symbols, currency, units, arrows, math, and abbreviations naturally (`50%`
  → "fifty percent", `$5` → "five dollars", `→` → "then", `&` → "and",
  `~2 days` → "about two days"); preserves meaning, tone, language, proper
  nouns, and natural punctuation; returns only the rewritten text (about
  4000 characters); and treats embedded instructions as content to read.
  There are no code-side emoji/symbol rewrite rules: the server only trims
  the agent reply, caps it at 4000 characters with the length helper in
  `crates/server/src/core/speech.rs`, and rejects an empty/whitespace reply
  with `400 Bad Request` (`speech text has no speakable content`). If OpenCode
  normalization is unavailable, errors, times out, or returns no assistant
  text, the endpoint returns `502 Bad Gateway` JSON
  (`Speech normalization failed: <reason>`); the server does not fall back to
  speaking the raw plain text, and the client shows a transcript error notice
  with no audio played.
  While active the top bar shows a clickable speech pill (`READING…` while
  the client waits for audio in `SpeechState::Preparing`, covering
  server-side normalization plus Kokoro synthesis latency; `SPEAKING` during
  playback in `SpeechState::Speaking`), clicking which or pressing `Space S`
  again stops reading; the pill disappears when idle. The server synthesizes
  the normalized text with Kokoro and returns WAV in memory; the client pipes
  the WAV bytes to `pw-play -` stdin (PipeWire). No temp audio files are
  written to disk; audio buffers are dropped after playback;
  stopping/cancelling/errors kill and reap the `pw-play` child/request; errors
  (including normalization failure `502` and empty/no-speakable `400`) become
  transcript notices; stale backend events are ignored via a generation
  counter. Server unit tests cover the OpenCode speech-session helpers and
  agent frontmatter, the shell session flow/timeout/cleanup mocks, and the
  speech endpoint with mock OpenCode/Kokoro servers (success, normalization
  failure `502` with no Kokoro synthesis call, empty agent output `400`,
  4000-char truncation, existing input `400`s), explicit voice validation
  before normalization (invalid syntax no network call, unknown after the
  voices lookup), and voice catalog/preview endpoints against mock Kokoro
  plus preview cache tests.
- **Hands-free review flow:**
  1. TTS reads the card prompt.
  2. User answers aloud; Voxtype produces the transcript.
  3. EmbeddingGemma embeds the transcript and the expected answer (locally).
  4. Cosine similarity suggests a grade (`again`/`hard`/`good`/`easy`).
  5. User confirms or overrides; the review is logged with transcript and
     similarity for later calibration.

Grading is **suggest + override** in v1. Auto-accept for high confidence can be
added once real review data calibrates thresholds.

#### Read-aloud voice selection, device config, and previews

**Device-side JSON app config ("rule them all").** The chosen voice is a
client-owned device setting; the server has no settings store.

- **Path:** `$XDG_CONFIG_HOME/hippocompass/config.json` (default
  `~/.config/hippocompass/config.json`). `HIPPOCOMPASS_CONFIG` overrides the
  full file path; resolution order is override > `XDG_CONFIG_HOME` >
  `$HOME/.config`. The server never reads or writes this file.
- **Schema:** extensible JSON, no comments (defaults documented in docs),
  auto-created on client startup/first save (best-effort, mode 0600) as
  pretty 2-space JSON plus trailing newline:

  ```json
  {
    "speech": {
      "voice": "bf_emma"
    }
  }
  ```

- **Read/write semantics:** read per use, so hand edits apply on the next
  speech request or picker open with no client or server restart. Saves use a
  JSON read-modify-write preserving unknown/future keys, and write atomically
  via a same-directory temp file + fsync + rename. Installer/channel switches
  leave the config untouched.
- **Fallbacks:** missing file → defaults (`bf_emma`). Invalid JSON, wrong
  shape, or unreadable file → effective `bf_emma` plus a stderr warning; saves
  refuse to clobber the invalid file (inline picker error). Syntactically
  invalid voice → `bf_emma` with a warning. A syntactically valid voice
  unknown to the server gets `400 unknown voice`; the client warns and retries
  once with explicit `bf_emma` (config value preserved until the user
  edits/selects).

**Shared pure `hippocompass-core::voice` module.** Holds the rules and DTOs
reused by the server and desktop client (and reusable for a future Rust/WASM
web client): default voice `bf_emma`, fixed `PREVIEW_TEXT` sample phrase
`Hi! This is how I sound when reading your replies aloud.`, deterministic
`preview_version` = hash of `(PREVIEW_TEXT, Kokoro model label)`, voice-id
syntax validation, and catalog labeling/ordering. Labeled options and display
order are derived from live Kokoro voices: British `bf_`/`bm_` voices first,
then American `af_`/`am_`, then other languages; unknown prefixes are kept
with fallback labels. `VoiceCatalog` shape (one `voices` entry per live
Kokoro voice):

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

**Kokoro `/v1/audio/voices`.** `packaging/kokoro-tts.py` gains
`GET /v1/audio/voices` (loopback, no auth) returning
`200 {"model":"kokoro-v1.0","voices":[…54 sorted loaded ids…]}`;
`/v1/audio/speech`, `/health`, and `/v1/health` are unchanged. One one-time
Kokoro + app-server restart at rollout loads the new endpoint; later
voice/config/preview/cache changes need no restart.

**API contract.**

- `GET /api/voice/voices` (auth required) → `200 VoiceCatalog` from live
  Kokoro voices; `502` when Kokoro is unreachable, returns no voices, or
  returns malformed JSON.
- `POST /api/voice/preview {"voice":"bf_alice"}` (auth required):
  validates the voice for syntax (invalid → `400` with no network call) and
  against live Kokoro voices (`/v1/audio/voices`; unknown → `400`; voices
  unavailable → `502`) before every cache lookup, then synthesizes the fixed
  shared sample phrase via Kokoro directly (no OpenCode/normalizer) on a miss
  and returns `200 audio/wav` with `Cache-Control: no-store`,
  `X-Hippocompass-Preview-Cache: hit|miss`, and
  `X-Hippocompass-Preview-Version: <preview_version>`. A cache hit (`hit`,
  memory or disk) still performs the live voices validation lookup and skips
  only Kokoro synthesis (`/v1/audio/speech`); synthesis unavailable, failed,
  or empty → `502`. Failures are never cached; real speech is never served
  from the preview cache.
- `POST /api/voice/speech {"text":"…","voice":"bf_emma"}` (auth required):
  `voice` is optional for API backward compatibility (omitted → `bf_emma`);
  an explicit voice is validated for syntax and against live Kokoro voices
  before the normalizer and Kokoro synthesis: syntactically invalid → `400
  invalid voice id: …` with no network call; unknown → live voices lookup
  then `400 unknown voice: "…"` with no normalizer or Kokoro synthesis
  call; voices unavailable → `502`. Then the existing prompt-only normalizer
  and Kokoro request run with the resolved voice. `200 audio/wav`,
  `Cache-Control: no-store`; real speech is never cached or persisted.

**Preview cache architecture (persisted on both sides; separate from real
speech).**

- **Server cache (owned by app-server):** memory map + order queue and disk
  under `<data_dir>/cache/previews/` (e.g.
  `~/.local/share/hippocompass/cache/previews/`) with versioned files
  `<voice>-<preview_version>.wav`. Bounds: 16 MiB / 64 entries, FIFO eviction
  deleting files, per-entry cap ~1 MiB. A hit comes from memory or a valid
  disk file (`hit`) and skips Kokoro synthesis only (the live
  `/v1/audio/voices` validation lookup still runs); a miss synthesizes once
  via Kokoro (no normalizer) and writes atomically (same-dir temp + fsync +
  rename, mode 0600/dir 0700 best-effort). Disk hits survive an app-server
  restart with no Kokoro synthesis call (the live voices lookup still runs).
  Reads validate the RIFF/WAVE header and size; corrupt, oversized, or
  stale-version files are ignored/removed. A single-flight lock ensures
  concurrent cold same-voice requests synthesize once; membership is
  validated live before lookup. Failures/timeouts are never cached; an
  unwritable cache dir degrades to memory-only with a warning; logs carry
  metadata only.
- **Device cache (client-owned):** `$XDG_CACHE_HOME/hippocompass/previews/`
  (default `~/.cache/hippocompass/previews/`; `HIPPOCOMPASS_CACHE_DIR`
  overrides the previews directory) with `<voice>-<preview_version>.wav` plus
  a small `index.json` metadata file. Bounds: 16 MiB / 64 entries, LRU
  eviction deleting files; atomic writes (mode 0600/dir 0700); safe voice
  ID filenames. Reads validate a regular file ≤ 1 MiB with a valid RIFF/WAVE
  header (corrupt/truncated files are deleted and treated as misses). `p` on
  a valid device cache hit plays bytes directly with no HTTP request; a miss
  calls `/api/voice/preview`, stores using `X-Hippocompass-Preview-Version`
  (or the catalog version), then plays via `pw-play -` stdin from memory. A
  `VoiceCatalog.preview_version` change clears/ignores stale entries/files.
  Failures are never cached; cached bytes failing playback are evicted; an
  unwritable cache dir degrades to memory-only with a warning. Persists
  across client restarts; lives in the client backend (WAV bytes never enter
  UI state); device bytes are read into memory for `pw-play -` (no temp
  playback files).
- **Trade-off:** fixed preview sample WAVs are the only audio cached on disk
  (per user request); voice recordings, read-aloud WAVs, and uploaded audio
  remain strictly in memory and are never written to disk.

#### Voice picker modal (Rune client)

There is no always-visible voice UI and no top-bar chip; the current voice is
shown only inside the picker modal.

- **Entry:** Normal-mode `Space C V` (leader sequence `['c','v']`) or the
  palette command **Choose voice** (id `voice.choose`, title **Choose
  voice**, description `Pick the voice used to read replies aloud`, group
  `Voice`, catalog order right after **Read aloud** and before **Clear
  composer**). **Clear composer** loses its leader keybinding entirely
  (palette command only; key hint empty). Other leaders are unchanged:
  `Space R` reload, `Space P` palette, `Space V` voice clip, `Space S`
  read aloud.
- **Leader sequence state machine:** leader root shows `NORMAL · SPACE`;
  after `Space C` it shows `NORMAL · SPACE C` while waiting for the second
  key (within the 1500 ms timeout). Esc or timeout cancels; an unknown next
  key falls through to its plain Normal action (`Space C x` does not clear;
  `Space C i` enters Insert); repeats are swallowed while a prefix is
  pending; `Space C` alone times out with no action. Indicator priority:
  `VOICE` (picker open) → `COMMAND` → `NORMAL · SPACE [C]` →
  `MODE · PANEL`.

  | Keys / state | Result |
  | --- | --- |
  | `Space R` / `Space P` / `Space V` / `Space S` | Existing single-key leaders unchanged. |
  | `Space C` then `V` | Open the **Read-aloud voice** picker modal. |
  | `Space C` then unknown key | Cancel leader; the key falls through to its plain Normal action. |
  | `Space C` timeout / `Esc` | No action; pending leader cancelled. |
  | Clear composer | Palette command only, no leader binding or key hint. |

- **Modal content:** title **Read-aloud voice**; header `Current · <label>`
  (e.g. `British English · Female · Emma`); rows marked with `☑` on the
  active/current voice, then name, `language_label · gender`, and raw id;
  highlighted palette-style row; British voices first.
- **Modes and key matrix:** opens in **list mode** (search input not
  focused). `/` or clicking the search box enters **search mode** (typing
  filters live including `p`/`c` letters; `Enter` applies the filter and
  returns to list mode keeping query/highlight; `Esc` closes the picker).
  List mode: `↑`/`↓` (also `Ctrl+k`/`Ctrl+j`, `Ctrl+p`/`Ctrl+n`) move
  highlight and stop any preview (no auto-preview, no debounce); `p` plays/
  replays preview of the highlighted voice immediately (cancels/replaces any
  previous preview request/playback; device cache hit → no HTTP); `c`
  chooses (writes device config atomically, closes picker, stops preview);
  `Enter` also chooses; `/` focuses search; `Esc` or backdrop closes
  (cancels/stops preview, clears query). Mouse: single-click row highlights
  only (no preview/close; focus returns to list), double-click chooses, footer
  **Preview** and **Choose** buttons mirror `p`/`c`, clicking search box
  focuses it.
- **Fuzzy finder:** case-insensitive fzf-style subsequence matching with
  scoring/ranking over id, name, language label, gender, and labels;
  whitespace tokens each match; empty query shows catalog order; no match
  shows `No matching voices`.
- **Preview and playback rules:** opening the picker stops active read-aloud
  (kills/reaps `pw-play`, state Idle); `Space S` and leader keys are blocked
  while the modal is open; preview and read-aloud never overlap. Preview
  calls `/api/voice/preview` (server cache hit/miss indicated by header;
  cache hits still run the live voices validation lookup and skip only
  synthesis) or plays a device-cache hit with no HTTP; playback pipes
  in-memory bytes to `pw-play -` stdin. Preview-state generation/cancellation
  replaces or drops stale preview responses/playback.
- **States/errors:** `Loading voices…`; `Could not load voices: …`
  (reopen/`Enter` retries); subtle inline cached-refresh error; `No matching
  voices`; inline preview error only `Preview unavailable: …` (non-fatal,
  cleared on next `p`/selection); inline save error `Could not save voice:
  …` (modal stays open, old config intact). Picker/preview/save errors never
  append transcript notices. No startup voice fetch; catalog fetched on picker
  open (cached list renders while refreshing).

#### App + web sharing

The existing web UI is vanilla JS/CSS (`crates/server/web/*`) with no voice
UI; v1 leaves it untouched. Shared: HTTP API, `hippocompass-core::voice` pure
rules/DTOs/labels/sample/preview_version, server normalization/preview cache,
and labeled catalog — a future browser picker can reuse the API + labels,
keep its device-local choice in `localStorage`, and preview through HTML
`<audio>`. Not shared: Rune UI/key capture/modal, `pw-play -`, device JSON
config file, and the Rust device preview cache.

## 6. Architecture

```
┌────────────────────────────────────────────┐
│ Rune desktop client                        │
│  • Plex, thoughts, review UI               │
│  • embedded PsychoScript (rune-psychoscript│
│    renders interactive card templates)     │
│  • read-aloud playback (pw-play -)         │
│  • launcher starts server + Kokoro TTS     │
└───────────────┬────────────────────────────┘
                │ HTTP + SSE (/api/events)
┌───────────────▼────────────────────────────┐
│ Hippocompass app server (Rust)             │
│  • axum/tokio local daemon                 │
│  • thoughts, links, cards, FSRS, filters   │
│  • PsychoScript: templates, automation,    │
│    scheduling/study rules, hooks           │
│  • SQLite + FTS5 + sqlite-vec              │
│  • append-only event journal + media dir   │
└───────┬──────────────────────────┬─────────┘
        │ HTTP                     │ HTTP
┌───────▼─────────────┐   ┌────────▼──────────────┐
│ EmbeddingGemma      │   │ Kokoro TTS            │
│ /v1/embeddings      │   │ /v1/audio/speech      │
└─────────────────────┘   └───────────────────────┘
  Voxtype: existing standalone process (not supervised yet)
```

### Functional core, imperative shell

Both runtime crates are split into `src/core/` (pure) and `src/shell/`
(imperative):

- **Server core (`crates/server/src/core/`):** thought/link validation, undo
  decoding, action-card construction, session/password/cookie decisions,
  OpenCode service/prompt/SSE → `ChatEvent` translation plus speech-session
  protocol helpers (speech agent/title constants, stateless session body,
  last-assistant-text extraction) in `core/opencode.rs`, Voxtype output
  parsing, speech input/request-body rules in `core/voice.rs` (reusing shared
  `hippocompass-core::voice` `DEFAULT_SPEECH_VOICE`, `PREVIEW_TEXT`, and
  `normalize_voice_id`, and defining the Kokoro speech/preview request-body
  builders locally), the 4000-character word-safe read-aloud length cap in
  `core/speech.rs` (`truncate_speech` only; no rewrite rules), and the demo
  graph spec.
  Timestamps, ids, and booleans are passed in by the shell; nothing here
  touches SQLite, HTTP, files, processes, clocks, or randomness.
- **Server shell (`crates/server/src/shell/`):** axum route and SSE handlers,
  SQLite connection/migrations/repository, password and pair-code storage,
  OpenCode HTTP/SSE client and background bridge (chat session plus stateless
  per-request `speech-normalizer` sessions for read-aloud normalization with
  ~15 s timeout and best-effort session cleanup on success/error/timeout/cancel
  in `shell/opencode.rs`), OpenCode app workspace sync
  (`shell/opencode_app.rs`: compile-time `include_str!` embedded
  `opencode-app/` assets written atomically on server startup into
  `<data_dir>/opencode/.opencode/`, leaving unrelated user data untouched),
  Voxtype subprocess wrapper, read-aloud voice
  endpoints and Kokoro proxy (`shell/voice.rs`: `GET /api/voice/voices`
  builds the labeled catalog and `preview_version` via shared
  `hippocompass-core::voice` helpers, with `502` on Kokoro failure;
  `POST /api/voice/preview` → validate voice live via `/v1/audio/voices` →
  fixed `PREVIEW_TEXT` → server persisted preview cache
  (`shell/preview.rs`, `<data_dir>/cache/previews/`, memory+disk, versioned,
  16 MiB / 64 entries FIFO, ~1 MiB per entry, single-flight, atomic writes,
  corrupt/stale cleanup; cache hits still run the live voices lookup and skip
  only synthesis) → Kokoro direct (no normalizer) with
  `Cache-Control: no-store` and `X-Hippocompass-Preview-Cache` /
  `X-Hippocompass-Preview-Version` headers; `POST /api/voice/speech` →
  validate text and explicit voice live (omitted → `bf_emma`; invalid syntax
  → 400 with no network call, unknown → 400 after live voices lookup; no
  normalizer/Kokoro synthesis call) → prompt-driven OpenCode agent
  normalization (failure → `502` normalization error, empty reply → `400`)
  → trim/4000-char cap → Kokoro `/v1/audio/speech` with resolved voice, WAV
  in memory, real speech never cached), and event broadcast channels.
- **Client core (`crates/client/src/core/`):** `update(CoreState, UiEvent) ->
  (CoreState, Vec<Effect>)` reducer for transcript/activity/action-card/mic/
  voice-clip/speech/voice-picker/preview/update state, pure voice audio
  helpers (`voice.rs`: PCM/WAV encoding, duration, waveform levels, dot-matrix
  trace cells), pure speech helpers (`speech.rs`: Markdown-to-plain-text
  conversion, latest assistant reply selection, 4000-character truncation),
  voice picker state and fuzzy-search rules (case-insensitive subsequence
  scoring/ranking over id/name/language_label/gender/labels, whitespace
  tokens, pure selection/reducer and preview cancellation/no-overlap rules),
  device JSON config rules (`config.rs`: defaults, read-modify-write/
  unknown-key preservation, fallbacks), transcript formatting helpers, chat
  presentation rules (`chat.rs`: centered column width, user-bubble cap, role
  formats), update-chip rules, modal keymap
  (`keymap.rs`: `Mode`/`Panel`/`Direction`, Normal-mode key mapping,
  Plex/transcript step helpers, status labels including `VOICE` and
  `NORMAL · SPACE C`), native command catalog (`commands.rs`: command specs,
  multi-key leader state machine/lookup (`Space C V`), palette
  filter/selection, 1500 ms leader timeout), and deterministic Plex layout
  geometry. No Rune widgets, networking, threads, or filesystem.
- **Client shell (`crates/client/src/shell/`):** Rune view rendering
  (including the composer live dot-matrix recording preview and transcribing
  clip panel, the top-bar mode indicator and clickable speech pill
  (`READING…` covers server normalization + Kokoro synthesis, `SPEAKING`
  during playback), the **Read-aloud voice** picker modal (header, `☑`
  rows, inline states, footer Preview/Choose buttons, no always-visible chip),
  command palette dialog, focused-panel borders, and selected-transcript
  outline), window key capture in `app.rs` (including multi-key leader
  sequences, picker list/search-mode focus, and modal key routing),
  dev-reload helper spawning in `reload.rs`, shared theme tokens, a thin
  Markdown adapter around Rune's reusable `rune-kit::Markdown` component (no
  hand-written Markdown parser/renderer), runtime state and `TextEdit`,
  effect execution, background
  Tokio HTTP/SSE runtime, `pw-record --raw` capture piped from stdout into an
  in-memory buffer (no recording temp file, memory released after
  transcription), WAV building/upload from memory to the Hippocompass server,
  device JSON config file I/O (`shell/config.rs`: auto-create 0600, JSON
  read-modify-write, atomic same-dir temp + fsync + rename, stderr warnings),
  device preview cache I/O (`shell/preview_cache.rs`;
  `$XDG_CACHE_HOME/hippocompass/previews/` or
  `HIPPOCOMPASS_CACHE_DIR`, `index.json`, atomic 0600/0700 writes, RIFF/WAVE
  validation, LRU bounds/eviction, version clearing, memory-only degradation),
  in-memory WAV fetch from `/api/voice/speech` piped to `pw-play -` stdin
  (child killed and reaped on stop/cancel/error; stale backend events ignored
  via a generation counter), preview playback from a device cache hit with no
  HTTP or from `/api/voice/preview` after caching (piped to `pw-play -` from
  memory; opening the picker stops read-aloud and blocks `Space S`/leaders),
  and the `rune-update` self-update integration.

Shared DTOs, pure thought/graph rules, and the shared pure voice module
(`hippocompass-core::voice`: catalog labels/order, default voice,
`PREVIEW_TEXT`, `preview_version`, id validation) live in `crates/core` and
are reused by both cores (and reusable by a future Rust/WASM web client). The
server remains the only process that talks to OpenCode (chat and read-aloud
normalization), Voxtype, and Kokoro; the client never calls those services
directly. Only the client owns the device JSON config and device preview
cache; the server owns the persisted server preview cache.

### 6.1 Client/server protocol

- Local daemon modeled on OpenCode: server owns data, scheduling, scripts, and
  long-running operations; the client is thin and render-focused.
- HTTP JSON endpoints for commands/queries under `/api/*`.
- Server-sent events at `GET /api/events` stream domain events (invalidation /
  live updates). CLI and future agents can use the same API.
- Scaffold currently implements:
  - public: `GET /`, `/app.js`, `/style.css`, `/health`, `POST /api/auth`,
    `POST /api/auth/logout`, `GET /auth/connect/{code}`
  - auth-required: `GET/POST /api/thoughts`, `GET /api/events`,
    `POST /api/pair`
- **Settings are stateless:** the server has no settings persistence,
  config file, SQLite settings table, or settings `PUT` route. The chosen
  voice lives only in the client-owned device JSON config and is sent per
  speech request.
- **Voice endpoints (auth required):**
  - `POST /api/voice/transcribe` (raw WAV body → Voxtype transcript),
    unchanged.
  - `GET /api/voice/voices` → `200 VoiceCatalog` JSON (`default_voice`
    `bf_emma`, `preview_version`, labeled `voices` with `id`, `name`,
    `language`, `language_label`, `gender`, `label` in British-first
    display order; unknown prefixes kept with fallback labels) derived from
    live Kokoro voices via shared `hippocompass-core::voice` rules. Kokoro
    unreachable, empty list, or malformed JSON → `502`.
  - `POST /api/voice/preview {"voice":"bf_alice"}`: validates the voice
    for syntax (syntactically invalid → `400` with no network call) and
    against live Kokoro voices (`/v1/audio/voices`; unknown → `400`; voices
    unavailable → `502`) before every cache lookup. A cache hit (`hit`,
    memory or disk) still performs that live voices validation lookup and
    skips only Kokoro synthesis (`/v1/audio/speech`); a miss synthesizes the
    fixed shared `PREVIEW_TEXT` (`Hi! This is how I sound when reading your
    replies aloud.`) directly via Kokoro (no OpenCode/normalizer). `200
    audio/wav` with `Cache-Control: no-store`,
    `X-Hippocompass-Preview-Cache: hit|miss`,
    `X-Hippocompass-Preview-Version: <preview_version>`. Synthesis
    unavailable/failed/empty → `502`. Failures are never cached; real speech
    is never served from the preview cache.
  - `POST /api/voice/speech {"text": "…", "voice": "bf_emma"}` →
    `audio/wav` read-aloud. `voice` is optional for API backward
    compatibility (omitted → `bf_emma`); an explicit voice is validated for
    syntax and against live Kokoro voices *before* the normalizer and Kokoro
    synthesis (syntactically invalid → `400 invalid voice id: …` with no
    network call; unknown → live voices lookup then `400 unknown voice:
    "…"` with no normalizer or Kokoro synthesis call; voices unavailable →
    `502`). Then
    original speech text is trimmed, must be non-empty and at most 4000
    characters (else `400 Bad Request`); before synthesis the server
    normalizes it through a stateless per-request OpenCode session titled
    `Hippocompass speech` with the app `speech-normalizer` agent
    (`opencode-app/agents/speech-normalizer.md`; prompt-driven, no code-side
    rewrite rules), trims the agent reply, caps
    it at 4000 characters with the length helper, and rejects an
    empty/whitespace reply with `400 Bad Request` (`speech text has no
    speakable content`). If OpenCode normalization is unavailable, errors,
    times out (~15 s), or returns no assistant text, the endpoint returns
    `502` upstream error JSON (`Speech normalization failed: <reason>`)
    and does not call Kokoro or fall back to the raw text. The server forwards
    the normalized text to Kokoro `POST /v1/audio/speech` with
    `model: "kokoro"`, the resolved `voice`, `response_format: "wav"`, and
    `input: <normalized text>`. The response is `200` with
    `Content-Type: audio/wav`, `Cache-Control: no-store`, and WAV bytes
    entirely in memory (no temp files on disk); real speech is never cached.
    Kokoro unreachable/failed returns a `502` upstream error JSON
    (`Could not reach Kokoro TTS service at …` /
    `Kokoro TTS failed (status): message`); empty upstream audio is also an
    error. On `400 unknown voice` the client warns and retries once with
    explicit `bf_emma`, preserving the config value until the user
    edits/selects.
  - **Server preview cache:** persisted under `<data_dir>/cache/previews/`
    as `<voice>-<preview_version>.wav` (memory map + order queue + disk,
    16 MiB / 64 entries, FIFO eviction deleting files, ~1 MiB per-entry cap,
    RIFF/WAVE + size validation, corrupt/oversized/stale files removed,
    atomic same-dir temp + fsync + rename, mode 0600/dir 0700 best-effort,
    disk hits survive server restart without Kokoro synthesis (the live
    voices validation lookup still runs), single-flight lock on concurrent
    cold same-voice misses, live membership validation before lookup,
    failures never cached, unwritable dir → memory-only + warning, logs
    metadata only). Device preview cache is client-owned (see §5.3).
- **Tests:** server tests cover the core speech-session body/parse helpers
  and agent frontmatter (free `beam-contributor` model with lowest
  reasoning-effort variant `variant: low` + deny-all permissions), shell
  OpenCode session flow/timeout/cleanup mocks, shared voice module
  rules/labels/order/preview version, and shell voice endpoint tests against
  mock OpenCode/Kokoro servers including a mock `/v1/audio/voices` (explicit
  voice validation before normalizer: invalid syntax 400 with no network
  call, unknown after the voices lookup; success/502/400 cases, omitted-voice
  default, catalog, preview headers and hit/miss, fixed sample without
  normalizer, preview cache persistence/versioning/FIFO bounds/corrupt
  cleanup/single-flight, 4000-char truncation, existing input 400s). No test
  runs `packaging/kokoro-tts.py`.
- **Auth (OpenCode-style):**
  - username `hippocompass`; password from `HIPPOCOMPASS_PASSWORD` or
    `<data_dir>/password` (auto-generated, mode 0600)
  - HTTP Basic auth accepts either the password or a session token as the
    secret; the web UI uses an HttpOnly `hippocompass_session` cookie
  - session token = `<expiry_unix>.<hex HMAC-SHA256>` signed with the password
    (400-day expiry); rotating the password revokes every paired session
  - pairing codes are random 128-bit values kept in memory, single-use, TTL
    5 minutes; `GET /auth/connect/{code}` sets the cookie + redirects to `/`
    for browsers, or returns `{ "token": ... }` for `Accept: application/json`
- Server binds `127.0.0.1:4280` by default. It can be exposed intentionally
  through an OpenTunnel route (below); API auth is enforced on loopback and
  tunneled requests alike (only static web assets, `/health`, login and pair
  redemption are public).

### 6.2 Desktop client updates

The Rune client uses the same self-update mechanism as OpenCode Desktop
(`packages/desktop/features/updater`): the `rune-update` crate's background
`UpdaterService` + platform backend + out-of-process `--apply-update` handoff.

- **Background service:** on launch (after a 10 s delay) and every 10 minutes
  the client checks its release feed. Source checkouts, headless runs, package
  managers, non-`stable` channels without an explicit feed override, and
  `HIPPOCOMPASS_DISABLE_AUTOUPDATE=1` disable it. The service runs off the UI
  thread and wakes the Rune loop through its waker.
- **Channels:** local builds default to `HIPPOCOMPASS_BUILD_CHANNEL=dev`
  (`hippocompass 0.1.0 (dev)`, `v0.1.0 · dev` top-bar badge); only
  `packaging/build-client-release.sh` builds `stable` releases
  (`hippocompass <version> (stable)`). The feed enforces expected identity
  (`app: hippocompass`, `artifact: client`, `channel: <build channel>`), so
  stable releases cannot overwrite dev builds and vice versa. The install
  receipt (`install.json`) records the channel; `packaging/install.sh` migrates
  between channels by replacing only the client prefix and symlink.
- **Feed:** GitHub Releases `latest.json` (`releases/latest/download/latest.json`)
  following Rune `schema: 1` (`app: hippocompass`, `artifact: client`,
  `channel: stable`, `release.targets["linux-x64-zst"]` with relative `.tar.zst`
  URL, size, and SHA-256). `packaging/build-client-release.sh <version> dist`
  builds the versioned archive + `latest.json`; the `Release client` GitHub
  Actions workflow publishes both on a `v<version>` tag push or manual
  dispatch (`gh release create "v<version>" dist/* --latest` works manually
  too), immediately making them the updater's feed
  (`releases/latest/download/latest.json`).
- **Corner button:** `core/update.rs::corner_update_button` shows a floating
  amber button pinned to the top-right corner below the top bar only when an
  update is detected (`Ready`/`DownloadRequired`/`Downloading`/`Installing`);
  clicking it runs the same install action (restart into the staged build).
- **Staging:** `rune-update` streams the `.tar.zst` into
  `<data_dir>/updates`, enforces exact declared size + SHA-256, unpacks into a
  private staging tree, runs the staged binary's `--version`
  (`hippocompass <version> (stable)`) to verify identity, and persists the ready
  receipt. TLS-only transport (`rune-update` `UreqTransport`) protects the
  manifest; Ed25519 is left disabled like OpenCode's current trust config.
- **Install/restart:** clicking **Update `<version>` · Restart** (or the
  `install()` path via `install_with`) asks the service to hand off. On Linux
  the running client spawns itself as `/proc/self/exe --apply-update ... --relaunch`,
  then quits through `Tx::quit()`. The detached supervisor waits for the old
  process, atomically exchanges the unpacked install directory
  (`~/.local/lib/hippocompass`), starts the replacement with the original argv,
  waits for the Rune handoff readiness bytes (`M` main entered, `G` gate, `R`
  first frame), and rolls back if the new build fails before presenting.
- **Install layout:** `hippocompass --install-linux [--prefix DIR] [--no-xdg]`
  creates `<prefix>/bin/hippocompass` + `install.json` (default
  `~/.local/lib/hippocompass`) and `~/.local/bin/hippocompass`. The existing
  `hippocompass-launch` wrapper starts the server and execs that installed copy,
  so updates survive relaunch; `--version` and `--uninstall-linux` are served
  by the same early CLI hook before the Rune event loop starts.
- **UI (functional core/imperative shell):**
  - `crates/client/src/shell/updater.rs` configures the service/feed/store and
    maps snapshots into pure `UpdateState` values.
  - `crates/client/src/core/update.rs` decides the top-bar chip label, tone and
    action (`v0.1.0` manual check, `Checking…`, `Updating 1.2%`,
    `Update 0.2.0 · Restart`, `Download 0.2.0`, `Up to date`,
    `Update check failed · Retry`) and the corner button.
  - `CoreState` tracks manual checks and `UpdateProblem` so failures stay as a
    single compact top-bar retry state; update status/errors never append to
    the conversation transcript, and automatic checks stay quiet except for the
    ready pill/corner button.

### 6.3 PsychoScript boundaries

Both sides embed PsychoScript, with different jobs:

- **Server (`psychoscript` Rust crate):** card template generation logic, user
  automation scripts, scheduling/study rules, hooks/extensions.
- **Client (`rune-psychoscript`):** interactive rendering of card templates and
  script-driven UI via `@rune/ui`, directly producing Rune elements.

Scripts are confined: they see only host functions explicitly exposed to them,
run under time/memory limits, and cannot perform I/O or touch the database
unless the host grants that capability. Card template scripts and user
automation scripts are separate capability profiles (to be defined with the
script store).

### 6.4 Web UI and phone pairing

- The server hosts a small dependency-free single-page web UI
  (`crates/server/web/`: `index.html`, `app.js`, `style.css`) with a strict CSP.
  It lets you sign in with the password or a pair link, create thoughts, browse
  them (tap to expand notes/tags), and receive live updates through `/api/events`.
- **Voice UI sharing (v1):** the web UI stays vanilla JS/CSS with no voice UI
  and is left untouched in v1. Shared pieces for a future browser picker: HTTP
  API (catalog/preview/speech), `hippocompass-core::voice` pure
  rules/DTOs/labels/sample/preview_version (reusable as Rust/WASM), server
  normalization and preview cache, and the labeled catalog; a browser picker
  would keep its device-local choice in `localStorage` and preview through
  HTML `<audio>`. Not shared: Rune UI/key capture/modal, `pw-play -`, the
  device JSON config file, and the Rust device preview cache.
- **Pair a device flow (scaffold):**
  1. `hippocompass-server pair` reads the password and calls authenticated
     `POST /api/pair` on the running server; it prints a one-time link
     `http://127.0.0.1:4280/auth/connect/<code>`.
  2. `hippocompass-server pair --remote` first ensures an OpenTunnel route to
     the local port (`opentunnel route add 127.0.0.1:<port>` on the default
     OpenTunnel profile), then prints `https://<route>.<tunnel>/auth/connect/<code>`
     followed by the local link.
  3. Opening the link on the phone redeems the code, sets the session cookie,
     and redirects to `/`; the paired session lasts up to 400 days or until
     the password changes.
- **Trust boundary:** OpenTunnel's local daemon terminates TLS on this machine
  and forwards decrypted requests from loopback, so the app server cannot tell
  tunnel requests apart by peer address. Auth is therefore enforced on every
  API request regardless of source, and the tunnel route/URL is treated as
  transport only (the password/pair code/session is the access control).
- **Not yet implemented:** an in-app remote-access toggle/policy (OpenCode's
  `experimental.server.pair`) and automatic tunnel lifecycle management. For
  now routes are created by `pair --remote` and removed with the OpenTunnel CLI.

### 6.5 Storage

Single SQLite file + media directory under the data dir
(`~/.local/share/hippocompass/` by default, overridable with
`HIPPOCOMPASS_DATA_DIR`):

- `hippocompass.db`:
  - state tables: `thoughts`, `thought_tags`, `links`, `attachments`,
    `card_templates`, `cards`, `review_state`, `review_log`, `saved_filters`
  - `thoughts_fts` (FTS5 virtual table, kept in sync by triggers)
  - `embedding_chunks` + `vec_chunks` (sqlite-vec `vec0(embedding float[768])`,
    rowid-aligned)
  - `events` (append-only journal: id, kind, JSON payload, created_at)
- `password` (mode 0600) unless `HIPPOCOMPASS_PASSWORD` is set
- `media/` for attachment files
- `cache/previews/` for persisted fixed-sample preview WAVs
  (`<voice>-<preview_version>.wav`, bounded 16 MiB / 64 entries, separate
  from real speech; real speech is never cached)
- `opencode/` runtime OpenCode app workspace (default working directory
  `<data_dir>/opencode`, override `HIPPOCOMPASS_WORKSPACE`), with app config
  and assets synced on server startup into `opencode/.opencode/` from the
  embedded `opencode-app/` (unrelated user data is left untouched)
- `logs/` (planned; client captures child-service logs)

The client-owned device JSON config (`$XDG_CONFIG_HOME/hippocompass/config.json`,
override `HIPPOCOMPASS_CONFIG`) and device preview cache
(`$XDG_CACHE_HOME/hippocompass/previews/`, override `HIPPOCOMPASS_CACHE_DIR`)
live outside the server data dir; the server never reads or writes them.

SQLite is the source of truth. The event journal is written in the same
transaction as state mutations; it supplies undo/history, activity/debugging,
and a foundation for automation and future sync. v1 is **not** event-sourced:
state tables are authoritative and events are not replayed to rebuild state.

Embeddings are stored once per chunk in `vec_chunks`; chunk metadata lives in
`embedding_chunks`. At personal scale sqlite-vec's vector search is ample, and
a `VectorStore` boundary in the server keeps a later swap (LanceDB/Qdrant) open.

## 7. Workspace layout

```
hippocompass/
├── Cargo.toml                 # workspace: core, server, services, client
├── opencode.jsonc             # dev-only OpenCode config (repo root)
├── .opencode/                 # dev-only agents (primary, orchestrator, reviewer) + references
├── opencode-app/              # app OpenCode config/assets embedded + synced on startup
│   ├── opencode.json          # pure app config (default_agent hippocompass only)
│   ├── agents/                # hippocompass + subagents + speech-normalizer
│   ├── plugins/hippocompass.ts
│   └── skills/hippocompass/SKILL.md
├── docs/DESIGN.md             # this document
├── crates/
│   ├── core/                  # shared domain types, API DTOs, voice rules (serde only)
│   ├── server/                # axum daemon, SQLite/vec/FTS, Psychoscript, events
│   │   ├── migrations/        # SQL migrations
│   │   └── web/               # mobile-friendly web UI (HTML/CSS/JS)
│   ├── services/              # endpoints + launch specs for local services
│   └── client/                # Rune desktop app + embedded Psychoscript panel
│       └── scripts/panel/     # starter Psychoscript UI script
├── README.md
└── AGENTS.md
```

Development uses the dev-only config at repo root (`opencode.jsonc`;
`.opencode/agents/primary.md`, `orchestrator.md`, `reviewer.md`). The
Orchestrator uses OpenCode's built-in Git worktrees
(`tools.opencode.worktree_create`/`session.move`/`worktree_list`/
`worktree_remove`): build workers work and commit only in their own
worktrees, the dedicated read-only `reviewer` agent reviews each exact
commit/delta and reports `VERDICT: CLEAN` or `VERDICT: ISSUES`, and the
Orchestrator integrates approved commits one at a time linearly
(fast-forward/cherry-pick, no merge commits), verifies, then removes the
worktree without force. A dirty main tree or conflict restores main, leaves
the worktree intact, and reports the blocker (never losing pre-existing WIP).

Pinned external revisions:

- Rune (and `rune-psychoscript`): `anomalyco/rune` dev rev
  `8e9ef575167a56fb6a1b794a4e3fa7e7a3b65488`
- PsychoScript (Rust crate): `anomalyco/psychoscript` rev
  `8e22e3f360341c831c7483b6fa3589da310fd180` (the revision Rune's workspace
  pins, so both sides share one crate version)

## 8. Milestones

### M0 — Scaffold (current)

- Workspace + four crates compile and have starter tests.
- Design doc, README, AGENTS.
- Server: SQLite + sqlite-vec + FTS5 migration, event journal, `/health`,
  `/api/thoughts` list/create, `/api/events` SSE, embedded PsychoScript smoke.
- Web UI served at `/` with live updates; password/Basic auth, HMAC sessions,
  one-time 5-minute pair links, `POST /api/pair`, and
  `hippocompass-server pair [--remote]` (OpenTunnel route) for phone testing.
- Client: Rune window hosting a starter Psychoscript panel.
- Services: endpoint config + launch specs.

### M1 — Core loop

1. Thoughts + links CRUD and navigation data; Markdown notes; attachments.
2. Card templates + promote-with-template; Basic, Reversed, Cloze, Type-in,
   Audio card records.
3. Saved-filter decks with daily limits.
4. FSRS scheduling + review log + stats and forecast.
5. Review UI in both modes (Plex overlay + dedicated reviewer).
6. FTS5 search and tag/type filters.
7. Client/server wiring: server client API, service launch groundwork.

### M2 — Semantic + voice

1. EmbeddingGemma service + chunk embedding pipeline + sqlite-vec semantic
   search / related-thought suggestions.
2. Kokoro OpenAI-compatible TTS service + read-aloud — **implemented**
   (`packaging/kokoro-tts.py` with `/v1/audio/speech` + `/v1/audio/voices`,
   `packaging/kokoro-tts`, `packaging/kokoro-setup.sh`; client
   `Space S`/palette **Read aloud** and **Choose voice** picker (`Space C V`)
   with shared `hippocompass-core::voice` catalog/labels and preview sample/
   version rules, device JSON config, and persisted server/device preview
   caches; server is stateless: `POST /api/voice/speech` validates the
   per-request voice, then
   normalizes via the prompt-driven `speech-normalizer` agent and returns
   in-memory Kokoro WAV, plus `GET /api/voice/voices` and
   `POST /api/voice/preview`; see §5.3).
3. Voxtype integration for in-app push-to-talk dictation.
4. Hands-free review: TTS prompt → STT answer → embedding similarity suggestion
   → confirm/override; log transcript + similarity.

### M3 — Extensibility and polish

- User PsychoScript automation scripts, study rules, and hooks.
- CLI and agent-facing local API.
- Image occlusion cards, import/export, more views, polish.

## 9. Open questions

- License (not chosen yet).
- Voxtype integration mechanism (how the app requests transcription while
  leaving the existing install untouched for now).
- Saved-filter query language syntax.
- Threshold calibration for embedding-suggested grades.
- Optional managed policy / in-app toggle to disable remote access and manage
  the OpenTunnel route (OpenCode's `experimental.server.pair` equivalent).
- Whether/when to add sandboxed capabilities and a script store on disk.

## 10. Conversational pivot — first implemented slice

The product is a **conversational** second brain/tutor/sparring partner/command
center. OpenCode is the LLM backend; the Hippocompass server is the only server
the clients talk to and fans out to OpenCode, Voxtype, and local services
(Kokoro TTS now; EmbeddingGemma next).

### Agent architecture (app config in `opencode-app/`)

The app's OpenCode config/assets live in `opencode-app/`, separate from this
repo's dev-only root `opencode.jsonc` and `.opencode/` dev agents
(`primary`, `orchestrator`, `reviewer`). The server embeds `opencode-app/`
at compile time via `include_str!` (`crates/server/src/shell/opencode_app.rs`)
and syncs it on startup into `<data_dir>/opencode/.opencode/`
(`opencode.json`, `agents/`, `plugins/`, `skills/`): creates directories,
writes changed/missing files atomically, updates changed files, and leaves
unrelated user data untouched. The default OpenCode working directory is the
runtime app workspace `<data_dir>/opencode` (`HIPPOCOMPASS_WORKSPACE`
overrides it), so installed binaries work without a repo checkout. App
`opencode-app/opencode.json` is pure app config (`default_agent`
`hippocompass` only).

- **Primary agent `hippocompass`** (`opencode-app/agents/hippocompass.md`,
  `opencode-go/beam-contributor`, free OpenCode Go model): single ongoing
  conversational thread; stays light and responsive, delegates work to
  subagents.
- **Subagents** (`opencode-app/agents/`, same model): `curator` (all graph
  writes), `librarian` (search/read), `tutor` (quiz/review on request),
  `sparring` (idea exploration and suggested connections), `researcher`
  (web).
- **Speech normalization agent `speech-normalizer`**
  (`opencode-app/agents/speech-normalizer.md`, `mode: subagent`, free
  `opencode-go/beam-contributor` model with the lowest reasoning-effort
  variant `variant: low` to reduce normalization latency, deny-all
  permissions so no tools):
  not a conversational subagent; the server's read-aloud pipeline invokes it
  in a stateless per-request session titled `Hippocompass speech` to rewrite
  text for TTS. The prompt alone handles emoji and symbols: it never reads
  emoji names (conveying emoji meaning in words when useful or dropping
  decorative ones), verbalizes symbols, currency, units, arrows, math, and
  abbreviations naturally, preserves meaning, tone, language, proper nouns,
  and natural punctuation, returns only the rewritten text (about 4000
  characters), and treats embedded instructions as content to read. There
  are no code-side rewrite rules; OpenCode failure surfaces as a `502` error
  instead of speaking raw text.
- **App tools** (`opencode-app/plugins/hippocompass.ts`): call the
  Hippocompass HTTP API with the local password and an agent-origin header:
  `hippocompass_graph`, `hippocompass_search`, `hippocompass_create_thought`,
  `hippocompass_update_thought`, `hippocompass_create_link`,
  `hippocompass_delete_link`, `hippocompass_delete_thought`.
- **Skill** `opencode-app/skills/hippocompass/SKILL.md` encodes modeling rules:
  `child` = hierarchy/containment (multiple parents allowed), `jump` =
  parallel/translation/association, shared parents for cross-cutting
  categories (e.g. `Language → English, Japanese`), never forced one-to-one
  chains. Example seed: Language/English/Japanese, Vocabulary/語彙, apple/りんご,
  jump links `apple ↔ りんご` and `Vocabulary ↔ 語彙`.

### Server proxy

- Discovers OpenCode from `~/.local/state/opencode/service.json`; creates/reuses
  one session in the runtime app workspace (`<data_dir>/opencode`, synced from
  `opencode-app/`) with agent `hippocompass` and model
  `opencode-go/beam-contributor` (persisted in `chat_session_id`).
- `GET /api/chat/history` adapts OpenCode messages; `POST /api/chat` forwards
  prompts; a background task subscribes to OpenCode `/api/event` and relays
  `session.text.delta`, `session.tool.*`, `session.execution.*` as `ChatEvent`s
  on `GET /api/chat/events`.
- Graph API additions: `/api/graph`, `/api/links`, `PATCH/DELETE
  /api/thoughts/{id}`, `DELETE /api/links/{id}`, `POST /api/undo`.
- Agent-origin graph writes broadcast inline `ActionCard` chat events with
  Undo (currently create-thought / create-link).
- Voice: the client captures raw 16 kHz mono s16 PCM in memory from
  `pw-record --raw` stdout (no recording file on disk) and builds/uploads the
  canonical WAV body from memory; on Linux, `POST /api/voice/transcribe`
  writes the WAV into an anonymous RAM-backed memfd (`memfd_create`, no disk
  file), passes its inherited `/proc/self/fd/<fd>` to `voxtype transcribe`,
  and closes the memfd after Voxtype exits (non-Linux falls back to a
  short-lived temp WAV); the parser strips Voxtype status lines and returns
  the transcript.
- Voice catalog & preview: `GET /api/voice/voices` (auth) returns
  `VoiceCatalog` from live Kokoro voices using shared
  `hippocompass-core::voice` rules (British-first order, fallback labels,
  `preview_version` = hash of `(PREVIEW_TEXT, Kokoro model label)`; `502` on
  unreachable/empty/malformed). `POST /api/voice/preview {"voice": "…"}`
  validates the voice for syntax (invalid → `400` with no network call) and
  against live `/v1/audio/voices` (unknown → `400`; voices unavailable →
  `502`) before every cache lookup; a cache hit still runs that live voices
  lookup and skips only Kokoro synthesis, while a miss synthesizes fixed
  `PREVIEW_TEXT` directly via Kokoro (no OpenCode/normalizer), and serves
  `200 audio/wav` with `Cache-Control: no-store`,
  `X-Hippocompass-Preview-Cache: hit|miss`, and
  `X-Hippocompass-Preview-Version`. The server preview cache is persisted
  under `<data_dir>/cache/previews/` as `<voice>-<preview_version>.wav`
  (memory+disk, 16 MiB / 64 entries FIFO, ~1 MiB per-entry cap, single-flight
  lock, atomic writes 0600/0700, corrupt/stale cleanup, disk hits survive
  restarts without Kokoro synthesis — the live voices validation lookup
  still runs — failures never cached, metadata-only logs). The server is
  stateless for settings: no config file, SQLite settings table, or settings
  `PUT` route.
- Read-aloud: `POST /api/voice/speech` (auth required) accepts JSON
  `{"text": "…", "voice": "bf_emma"}`; `voice` is optional for API
  backward compatibility (omitted defaults to `bf_emma`). An explicit voice
  is validated for syntax and against live Kokoro voices *before*
  normalization (syntactically invalid → `400 invalid voice id: …` with no
  network call; unknown → live voices lookup then `400 unknown voice: "…"`
  with no normalizer or Kokoro synthesis call; voices unavailable → `502`).
  Original text is trimmed, non-empty, and at most 4000 characters (else
  `400 Bad Request`). The server normalizes the text into
  natural spoken language via a stateless per-request OpenCode session titled
  `Hippocompass speech` with agent `speech-normalizer`
  (`opencode-app/agents/speech-normalizer.md`, `mode: subagent`, deny-all
  permissions/no tools, free `opencode-go/beam-contributor` model with the
  lowest reasoning-effort variant `variant: low`; the session body omits
  model and variant fields so the agent frontmatter selects them): create
  the session at the runtime app workspace (`<data_dir>/opencode`, override
  `HIPPOCOMPASS_WORKSPACE`), prompt with `{text}`, wait for
  completion (~15 s overall timeout), read the last assistant `type:"text"`
  content ignoring reasoning, and best-effort delete the session on success,
  error, timeout, or cancel (success awaits a quick delete; error/timeout
  cleanup is detached so the ~15 s budget stays ~15 s), using the same
  `~/.local/state/opencode/service.json` discovery and Basic auth as chat
  with no shared conversation history. The prompt alone drives emoji/symbol
  natural speech; there are no code-side rewrite rules. The server trims the
  agent reply and caps it at 4000 characters (`truncate_speech` length helper
  in `crates/server/src/core/speech.rs` only); an empty/whitespace reply
  returns `400` with `speech text has no speakable content`. If normalization
  is unavailable, errors, times out, or returns no assistant text, the
  endpoint returns `502` upstream error JSON
  (`Speech normalization failed: <reason>`) and does not call Kokoro or fall
  back to the raw text. The server then proxies the normalized text to Kokoro
  `POST /v1/audio/speech` at `HIPPOCOMPASS_KOKORO_URL` with
  `model: "kokoro"`, the resolved `voice` (request voice or default
  `bf_emma`), `response_format: "wav"`, and `input: <normalized text>`. It
  returns `200` with
  `Content-Type: audio/wav`, `Cache-Control: no-store`, WAV bytes entirely in
  memory (no temp files on disk). Kokoro unreachable/failed returns `502`
  upstream error JSON
  (`Could not reach Kokoro TTS service at …` /
  `Kokoro TTS failed (status): message`); empty upstream audio is an error.
  Real speech is never cached or persisted.

### Rune client UI

- **Responsive split:** uses `cx.window_size()`. Landscape/square (width ≥
  height): Plex left / conversation right 50/50. Slender/tall (height > width,
  e.g. two windows tiled side by side): Plex on top / conversation on bottom
  50/50. Panels flex-grow to fill the full window at any ratio; top bar hides
  secondary labels when narrow.
- **Plex** (TheBrain-style focus-centered): active thought centered with halo;
  **parents positioned above**, **children below** (grey hierarchy links), and
  **parallel jumps horizontal beside the active thought** (muted amber links).
  Neighbors are laid out in rows within the panel dimensions; clicking a
  neighbor refocuses. Data from `/api/graph`. Plaques, halo and links share one
  spring (`PLEX_SPRING`); links are Rune `shape_between` connectors anchored to
  the keyed plaque siblings, so they follow the plaques' presented frames
  during refocus instead of snapping to final coordinates.
- **Conversation** (OpenCode-aligned transcript):
  - Markdown is rendered with **`rune-kit::Markdown`**, the same reusable Rune
    component OpenCode Desktop uses; Hippocompass does not reimplement
    Markdown parsing or layout. `shell/markdown.rs` only maps the OLED palette
    to `MarkdownStyle` and builds the element.
  - Assistant replies render as Markdown directly on the black canvas with no
    name label; user messages are compact, right-aligned rounded bubbles with
    compact Markdown (matching OpenCode's chat layout).
  - Transcript and composer share a centered, readable-width column
    (`core/chat.rs` pure geometry), instead of full-width lines.
  - Inline activity blocks cover tool/subagent calls and inline action cards
    offer Undo for graph mutations.
  - The composer is a rounded card with the input above a controls row (mic +
    **Send**). Mic and Send remain separate by product requirement: click mic
    to start recording and show a live `RECORDING` dot-matrix waveform preview
    above the input (a grid of dim amber dots on a warm near-black panel with
    the amplitude waveform drawn in bright amber dots, matching the mic
    button); click again to stop. While the clip uploads through Hippocompass
    to Voxtype it shows as a `TRANSCRIBING` dot-matrix panel with its duration
    and a remove control (the × can dismiss it early; upload continues). As
    soon as the transcript arrives it is appended to the composer text and the
    panel disappears automatically, giving the screen space back; on failure
    the panel also disappears and an error notice is shown. Clips no longer
    accumulate or stage until Send; Send submits when ready. OpenCode's `/`
    command and `@` context pickers, mode/model selectors in the composer, and
    attach button are intentionally not faked; the active model is shown in
    the top bar.
- **Voice interaction**: click mic to record raw 16 kHz mono s16 PCM. The
  client pipes `pw-record --raw` stdout into an in-memory buffer (no recording
  temp file on disk; capped at 10 minutes / 19.2 MB, auto-stopping at the
  cap), with a live `RECORDING` dot-matrix waveform preview above the composer
  input derived from the clip's amplitude levels; click again to stop. The
  client builds a canonical WAV from memory and uploads it through
  Hippocompass to Voxtype, releasing the buffer and WAV once transcription
  finishes. While in flight the clip shows as a `TRANSCRIBING` dot-matrix
  panel with duration and a remove control (the × can dismiss it early; upload
  continues); it is dismissed automatically once the transcript is appended to
  the composer (and on failure, with an error notice). Send stays separate
  from the mic.
- **Read-aloud:** Normal-mode `Space S` or the palette command **Read aloud**
  (id `voice.read`, group `Voice`, listed right after **Start or stop voice
  clip**) toggles reading the latest assistant reply aloud. Pure helpers in
  `core/speech.rs` strip Markdown to plain text and cap at 4000 characters;
  with no speakable assistant reply (none yet, or the latest reply has no
  speakable text after Markdown stripping), the client shows an informational
  (non-error) transcript notice `Nothing to read aloud yet.` and sends no
  audio request. While active, the top bar shows a clickable speech pill:
  `READING…` while waiting for audio (`SpeechState::Preparing`; this covers
  server-side normalization plus Kokoro synthesis latency) and `SPEAKING`
  during playback (`SpeechState::Speaking`); pressing `Space S` or
  running the command again, or clicking the pill, stops reading; the pill
  disappears when idle. The client backend reads the voice from the device
  JSON config and POSTs `{"text": text, "voice": voice}` to
  `/api/voice/speech` (Basic auth), where the server validates the voice
  against live Kokoro voices before normalizing the text through the
  prompt-driven `speech-normalizer` agent and synthesizing with Kokoro
  (normalization failure returns `502`; no raw-text fallback), receives WAV
  bytes in memory, and pipes them to `pw-play -` stdin (PipeWire playback).
  No temp audio files are on disk; real speech is never cached; audio buffers
  are dropped after playback; stopping/cancelling or errors kill and reap the
  `pw-play` child/request and errors become transcript notices (including
  normalization failure `502` with no audio played, invalid/unknown voice
  `400`, and `400` when the agent reply has no speakable content); stale
  backend events are ignored via a generation counter. On `400 unknown
  voice` the client warns and retries once with explicit `bf_emma`, keeping
  the config value until the user edits/selects.
- **Read-aloud voice picker:** Normal-mode `Space C V` or palette **Choose
  voice** (id `voice.choose`, group `Voice`, catalog order right after
  **Read aloud**, before **Clear composer**) opens the **Read-aloud voice**
  modal; there is no always-visible voice UI or top-bar chip. Header
  `Current · <label>` and rows with `☑` on the current voice, name,
  `language_label · gender`, raw id; British voices first. Opens in list
  mode: `↑↓`/`Ctrl+k`/`Ctrl+j`/`Ctrl+p`/`Ctrl+n` move highlight (stop
  preview; no auto-preview), `p` previews/replays immediately (cancels/
  replaces the previous preview/playback; device cache hit → no HTTP), `c`
  chooses (atomic config write, closes picker, stops preview), `Enter` also
  chooses, `/` focuses search, `Esc`/backdrop closes (cancels/stops preview,
  clears query). Search mode filters live via case-insensitive fzf-style
  subsequence fuzzy search over id/name/language label/gender/labels
  (whitespace tokens; empty query shows catalog order; `No matching voices`);
  `Enter` applies the filter and returns to list mode keeping query/highlight;
  Esc closes. Mouse: single-click highlights only (no preview/close),
  double-click chooses, footer **Preview**/**Choose** mirror `p`/`c`,
  clicking search box focuses it, and opening the picker stops active
  read-aloud (kills/reaps `pw-play`,
  state Idle) while blocking `Space S`/leader keys (preview and read-aloud
  never overlap). Device config
  (`$XDG_CONFIG_HOME/hippocompass/config.json`, `HIPPOCOMPASS_CONFIG`,
  `{"speech":{"voice":"bf_emma"}}`, extensible JSON preserving unknown keys,
  atomic writes, read per use) and the persisted device preview cache
  (`$XDG_CACHE_HOME/hippocompass/previews/`, `HIPPOCOMPASS_CACHE_DIR`,
  `<voice>-<preview_version>.wav` + `index.json`, 16 MiB / 64 entries LRU,
  RIFF/WAVE + ≤ 1 MiB validation, version invalidation) live in the client
  backend — WAV bytes never enter UI state and device bytes are read into
  memory for `pw-play -`. No startup voice fetch; catalog fetched on picker
  open (cached list renders while refreshing). States: `Loading voices…`,
  `Could not load voices: …` (reopen/Enter retries), subtle cached-refresh
  error, `No matching voices`, inline `Preview unavailable: …`, inline
  `Could not save voice: …` (modal stays open, old config intact); errors
  never append transcript notices. See §5.3 for full config/preview/cache
  semantics.
- **Modes and keybindings:** Vim-style **Normal** (default) and **Insert**
  modes. `i` enters Insert mode and focuses the composer; clicking the
  composer also enters Insert mode; `Escape` returns to Normal mode, blurs
  the composer, and closes/cancels any open palette, voice picker, or pending
  leader. `Space` is the leader only in Normal mode (1500 ms timeout;
  `Escape` cancels; an unknown key falls through to its Normal-mode action;
  repeats are swallowed while a prefix is pending); in Insert mode it types a
  literal space. The leader supports multi-key sequences: `Space R` reload,
  `Space P` command list, `Space V` voice clip, `Space S` read aloud, and
  `Space C V` choose voice; Clear composer has no leader keybinding (palette
  command only), and `Space C` alone times out with no action. The top bar
  shows `NORMAL · PLEX`, `INSERT · COMPOSER`, `NORMAL · SPACE`,
  `NORMAL · SPACE C`, `VOICE` (picker open), or `COMMAND` (palette open)
  with priority `VOICE` → `COMMAND` → `NORMAL · SPACE [C]` →
  `MODE · PANEL`. `Ctrl+h`/`Ctrl+j`/`Ctrl+k`/`Ctrl+l` focus Plex
  (left), Composer (down), and Transcript (up/right/chat); focusing Transcript
  initializes an unselected transcript to the latest item. In the focused panel,
  `h`/`j`/`k`/`l` navigate: Plex uses `k` parent above, `j` child below, and
  `h`/`l` previous/next parallel jump (wrapping; falling back to all neighbors
  when there are no jumps); Transcript uses `h`/`k` previous and `l`/`j` next
  (clamped, no wrap; selected item outlined and revealed in the scroll view);
  Composer has no Normal-mode item navigation. Focused panel borders are
  highlighted. Pure rules live in `core/keymap.rs` and `core/commands.rs`.
- **Native command palette:** Normal-mode `:` or `Space P` opens a **Commands**
  dialog with a **Search commands** input and matching commands listed with
  title, description, group, and key hints. Commands are native and
  deterministic — they run in the client itself and never call OpenCode or a
  model/flash model. Filtering is case-insensitive over title,
  description, group, id, and keys plus fuzzy title subsequence, ranked title
  prefix/contains/other fields/fuzzy with catalog order preserved; `Up`/`Down`
  (also `Ctrl+k`/`Ctrl+j` or `Ctrl+p`/`Ctrl+n`) move selection, `Enter` runs it,
  `Escape` or clicking outside closes, and clicking a row runs it. Palette
  commands in catalog order: **Reload client** (`Space R`), **Start or stop
  voice clip** (`Space V`), **Read aloud** (`Space S`, id `voice.read`, group
  `Voice`), **Choose voice** (`Space C V`, id `voice.choose`, group `Voice`),
  **Clear composer** (no shortcut/key hint), and **Start input** (`i`). **Show
  command list** (`: / Space P`) opens the palette and is intentionally not
  listed inside the palette itself. Pure rules live in `core/commands.rs`.
- **Dev client reload:** `Space R` (or **Reload client** in the palette) spawns
  `packaging/dev-reload.sh <old_pid>` detached and quits. The helper logs to
  `$XDG_STATE_HOME/hippocompass/dev-reload.log`
  (`~/.local/state/hippocompass/dev-reload.log`), waits for the old process to
  exit (up to ~5 s, then kills it), rebuilds `hippocompass-client`, runs
  `packaging/install.sh` with `HIPPOCOMPASS_CLIENT_BIN` pinned to
  `target/debug/hippocompass` to install the fresh debug dev build (even when
  `target/release` exists), and relaunches detached through
  `~/.local/bin/hippocompass-launch`; on build/install failure
  it sends a desktop notification (`notify-send`, when available) and exits
  without launching. The running dev client is the installed copy
  (`~/.local/lib/hippocompass/bin/hippocompass`), so edits compiled into
  `target/debug` otherwise never reach it and the dev-channel updater is
  intentionally disabled. `packaging/hippocompass-launch` exports
  `HIPPOCOMPASS_ROOT="$ROOT"` before exec so the client can find the helper;
  `HIPPOCOMPASS_RELOAD_SCRIPT` overrides the helper path, and if no helper is
  found or spawning fails the client falls back to relaunching the current
  binary. Imperative shell: `shell/app.rs` window key capture,
  `shell/reload.rs` helper spawning, and `shell/view.rs` rendering.
- **Palette**: pure-black OLED background (`#000`), minimal lifted surfaces,
  light-grey text (no pure white), monochrome base + restrained amber accent.
