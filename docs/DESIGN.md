# Hippocompass — Design

**Status:** first conversational Rune UI slice implemented on top of the M0
scaffold; LLM/voice core slice is the current focus.
**Name:** Hippocompass (hippocampus + compass, memory center + navigation).
**Home:** `2026-12-14-brain/hippocompass/`

## 1. Vision

Hippocompass is a personal **capture → connect → remember** app. It gives you a
TheBrain-style associative knowledge network for thoughts, notes, links, and
attachments, then lets you promote anything into Anki-style spaced-repetition
cards and review them in the same place. A local voice loop (in-app dictation,
read-aloud, hands-free review) comes after the core loop works.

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
| TTS | Separate Kokoro service exposing OpenAI-compatible `/v1/audio/speech` |
| STT | Voxtype is already running standalone on this machine; leave its setup untouched for now and integrate it after the core loop |
| Hands-free grading | Voxtype transcript → EmbeddingGemma similarity vs expected answer → **suggested grade**, user confirms/overrides |
| Dictation scope | In-app only: push-to-talk targets the active note/card field; can attach audio to the thought |
| Service lifecycle | Rune client launches and supervises the app server, Kokoro, and embedding services on demand; dev can run them manually |
| v1 cut | Core loop first, voice and semantic features next |
| License | Not chosen yet |

## 3. Relationship to the reference projects

Hippocompass borrows ideas, not code compatibility:

- **Anki** (`ankitects/anki`): spaced repetition, note/card distinction, card
  templates, review log, stats and forecast. No `.apkg` fidelity or add-on
  compatibility in v1.
- **TheBrain** (`thebrain.com`): the Plex (focus-centered animated network),
  thoughts and links, parents/children/jumps, notes and attachments, tags/types.
  UI notes are captured in `../.opencode/references/thebrain/NOTES.md`.
- **OpenCode** (`anomalyco/opencode`): local daemon + thin client pattern,
  HTTP + streaming events, agent-friendly local API, desktop app built on Rune.
- **Rune** (`anomalyco/rune`): GPU-rendered native Rust UI framework. Pre-release;
  pin a dev revision.
- **PsychoScript** (`anomalyco/psychoscript`): confined, resumable JavaScript
  interpreter. Rust crate used server-side; `rune-psychoscript` embeds the same
  language in the Rune client for UI/template scripting.
- **Voxtype** (`peteonrails/voxtype`): local push-to-talk speech-to-text.
  Already installed and running standalone; integration is deferred.
- **Kokoro** (`hexgrad/kokoro`): local open-weight text-to-speech model, wrapped
  as a standalone OpenAI-compatible service.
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

Keyboard grading is always available; voice is layered on later.

## 5. Voice and semantic layer (post-core-loop)

### 5.1 Services

| Service | Shape | Default endpoint |
| --- | --- | --- |
| App server | Rust daemon (`axum`/`tokio`) | `http://127.0.0.1:4280` |
| Kokoro TTS | Standalone service, OpenAI-compatible `/v1/audio/speech` | `http://127.0.0.1:8880/v1` |
| EmbeddingGemma | Standalone service, OpenAI-compatible `/v1/embeddings` | `http://127.0.0.1:8890/v1` |
| Voxtype | Existing user-run installation | untouched for now |

Ports and URLs are configurable through environment variables
(`HIPPOCOMPASS_SERVER_URL`, `HIPPOCOMPASS_KOKORO_URL`,
`HIPPOCOMPASS_EMBEDDING_URL`, app server bind `HIPPOCOMPASS_ADDR`).

### 5.2 Lifecycle

The Rune client launches and supervises the app server, the Kokoro service, and
the embedding service on demand: spawn, health-check, log capture, and shutdown
on exit. In development any service may instead be run manually (or configured
with `*_BIN` environment variables) and the client should attach to it when it is
already reachable.

Voxtype is deliberately excluded from supervision in the current milestone: the
existing standalone setup stays as-is.

### 5.3 Dictation and read-aloud

- **Dictation:** in-app-only push-to-talk. The active note/card text field is the
  target; transcripts can also be stored as audio attachments on the thought.
- **Read-aloud:** TTS via the Kokoro OpenAI-compatible service.
- **Hands-free review flow:**
  1. TTS reads the card prompt.
  2. User answers aloud; Voxtype produces the transcript.
  3. EmbeddingGemma embeds the transcript and the expected answer (locally).
  4. Cosine similarity suggests a grade (`again`/`hard`/`good`/`easy`).
  5. User confirms or overrides; the review is logged with transcript and
     similarity for later calibration.

Grading is **suggest + override** in v1. Auto-accept for high confidence can be
added once real review data calibrates thresholds.

## 6. Architecture

```
┌────────────────────────────────────────────┐
│ Rune desktop client                        │
│  • Plex, thoughts, review UI               │
│  • embedded PsychoScript (rune-psychoscript│
│    renders interactive card templates)     │
│  • launches & supervises local services    │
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
  OpenCode service/prompt/SSE → `ChatEvent` translation, Voxtype output parsing,
  and the demo graph spec. Timestamps, ids, and booleans are passed in by the
  shell; nothing here touches SQLite, HTTP, files, processes, clocks, or
  randomness.
- **Server shell (`crates/server/src/shell/`):** axum route and SSE handlers,
  SQLite connection/migrations/repository, password and pair-code storage,
  OpenCode HTTP/SSE client and background bridge, Voxtype subprocess wrapper,
  and event broadcast channels.
- **Client core (`crates/client/src/core/`):** `update(CoreState, UiEvent) ->
  (CoreState, Vec<Effect>)` reducer for transcript/activity/action-card/mic/
  update state, transcript formatting helpers, chat presentation rules
  (`chat.rs`: centered column width, user-bubble cap, role formats, composer
  hints), update-chip rules, and deterministic Plex layout geometry. No Rune
  widgets, networking, threads, or filesystem.
- **Client shell (`crates/client/src/shell/`):** Rune view rendering, shared
  theme tokens, a thin Markdown adapter around Rune's reusable
  `rune-kit::Markdown` component (no hand-written Markdown parser/renderer),
  runtime state and `TextEdit`, effect execution, background Tokio HTTP/SSE
  runtime, `pw-record` recording, audio upload to the Hippocompass server, and
  the `rune-update` self-update integration.

Shared DTOs and pure thought/graph rules live in `crates/core` and are reused by
both cores. The server remains the only process that talks to OpenCode, Voxtype,
and future services.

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
- `logs/` (planned; client captures child-service logs)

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
├── docs/DESIGN.md             # this document
├── crates/
│   ├── core/                  # shared domain types + API DTOs (serde only)
│   ├── server/                # axum daemon, SQLite/vec/FTS, Psychoscript, events
│   │   ├── migrations/        # SQL migrations
│   │   └── web/               # mobile-friendly web UI (HTML/CSS/JS)
│   ├── services/              # endpoints + launch specs for local services
│   └── client/                # Rune desktop app + embedded Psychoscript panel
│       └── scripts/panel/     # starter Psychoscript UI script
├── README.md
└── AGENTS.md
```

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
2. Kokoro OpenAI-compatible TTS service + read-aloud.
3. Voxtype integration for in-app push-to-talk dictation.
4. Hands-free review: TTS prompt → STT answer → embedding similarity suggestion
   → confirm/override; log transcript + similarity.

### M3 — Extensibility and polish

- User PsychoScript automation scripts, study rules, and hooks.
- CLI and agent-facing local API.
- Image occlusion cards, import/export, more views, polish.

## 9. Open questions

- License (not chosen yet).
- Exact Kokoro service implementation (custom thin service vs existing
  OpenAI-compatible server) — API contract is settled.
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
the clients talk to and fans out to OpenCode, Voxtype, and future services.

### Agent architecture (project-local `.opencode/`)

- **Primary agent `hippocompass`** (`opencode-go/beam-contributor`, free OpenCode
  Go model): single ongoing conversational thread; stays light and responsive,
  delegates work to subagents.
- **Subagents** (same model): `curator` (all graph writes), `librarian`
  (search/read), `tutor` (quiz/review on request), `sparring` (idea exploration
  and suggested connections), `researcher` (web).
- **Project-local tools** (`.opencode/plugins/hippocompass.ts`): call the
  Hippocompass HTTP API with the local password and an agent-origin header:
  `hippocompass_graph`, `hippocompass_search`, `hippocompass_create_thought`,
  `hippocompass_update_thought`, `hippocompass_create_link`,
  `hippocompass_delete_link`, `hippocompass_delete_thought`.
- **Skill** `.opencode/skills/hippocompass/SKILL.md` encodes modeling rules:
  `child` = hierarchy/containment (multiple parents allowed), `jump` =
  parallel/translation/association, shared parents for cross-cutting
  categories (e.g. `Language → English, Japanese`), never forced one-to-one
  chains. Example seed: Language/English/Japanese, Vocabulary/語彙, apple/りんご,
  jump links `apple ↔ りんご` and `Vocabulary ↔ 語彙`.

### Server proxy

- Discovers OpenCode from `~/.local/state/opencode/service.json`; creates/reuses
  one session in this repo with agent `hippocompass` and model
  `opencode-go/beam-contributor` (persisted in `chat_session_id`).
- `GET /api/chat/history` adapts OpenCode messages; `POST /api/chat` forwards
  prompts; a background task subscribes to OpenCode `/api/event` and relays
  `session.text.delta`, `session.tool.*`, `session.execution.*` as `ChatEvent`s
  on `GET /api/chat/events`.
- Graph API additions: `/api/graph`, `/api/links`, `PATCH/DELETE
  /api/thoughts/{id}`, `DELETE /api/links/{id}`, `POST /api/undo`.
- Agent-origin graph writes broadcast inline `ActionCard` chat events with
  Undo (currently create-thought / create-link).
- Voice: `POST /api/voice/transcribe` saves a WAV and runs `voxtype transcribe`;
  parser strips Voxtype status lines and returns the transcript.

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
    to record, click again to stop; the Voxtype transcript lands in the
    composer, and Send submits when ready. OpenCode's `/` command and `@`
    context pickers, mode/model selectors in the composer, and attach button
    are intentionally not faked; the active model is shown in the top bar.
- **Voice interaction**: click mic to record, click again to stop; clip uploads
  through Hippocompass to Voxtype; transcript is appended to the composer;
  Send stays separate so several voice clips can be staged.
- **Palette**: pure-black OLED background (`#000`), minimal lifted surfaces,
  light-grey text (no pure white), monochrome base + restrained amber accent.
