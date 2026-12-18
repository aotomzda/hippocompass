# AGENTS.md — Hippocompass

> **Conversational product agent?** If you are the `hippocompass` agent running inside
> the app's chat, your instructions are in `.opencode/agents/hippocompass.md` and
> `.opencode/skills/hippocompass/SKILL.md`. The repository rules below are context about
> the app you live in; do not start coding or running shell commands unless the person
> asks you to work on the app itself.

Hippocompass is a personal "capture → connect → remember" desktop app: a
TheBrain-style associative knowledge graph with Anki-style spaced repetition,
a Rune native UI client, an embedded PsychoScript platform, and a separate
local Rust app server. Read `docs/DESIGN.md` before changing architecture or
scope.

## Map

- `crates/core`: shared domain types (`Thought`, `Link`, `Card`, `ReviewState`,
  `DomainEvent`, DTOs). Keep it dependency-light (serde only).
- `crates/server`: local daemon + pairing CLI (axum/tokio), SQLite + FTS5 +
  sqlite-vec, append-only event journal, embedded `psychoscript` runtime,
  web UI in `web/`, auth/pairing in `src/auth.rs`.
- `crates/services`: local service endpoints/launch specs (app server, Kokoro
  TTS, EmbeddingGemma).
- `crates/client`: Rune desktop client (`hippocompass` binary): focus-centered
  Plex (left) + OpenCode-style conversation (right) in a pure-black OLED
  palette; backend networking in `src/backend.rs` talks only to the
  Hippocompass server.
- `.opencode/`: project-local OpenCode agent `hippocompass`, subagents
  (`curator`, `librarian`, `tutor`, `sparring`, `researcher`), plugin tools
  `hippocompass_*` in `plugins/hippocompass.ts`, and skill
  `skills/hippocompass/SKILL.md`.
- `packaging/`: desktop launcher (`hippocompass.desktop`), launcher script
  (starts the server if needed, then execs the Rune client), icon, installer.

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
- **Services:** app server (Rust), Kokoro TTS (`/v1/audio/speech`),
  EmbeddingGemma (`/v1/embeddings`) are separate localhost services; the Rune
  client launches/supervises them on demand. Ports/URLs are env-configurable.
  Voxtype is already running standalone — leave its setup untouched for now.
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
  `/api/chat`; inline action cards call `/api/undo`; mic clips record with
  `pw-record` and upload to `/api/voice/transcribe` (server runs
  `voxtype transcribe`). Palette is pure black with light-grey text (no pure
  white) and a restrained amber accent.
- **Responsive layout:** `cx.window_size()` drives orientation. Width ≥ height
  → Plex left / chat right; height > width → Plex top / chat bottom. Panels
  flex-grow to fill the window (no fixed pixel heights).
- **Plex semantics:** focused thought center; parents above; children below;
  parallel jumps horizontal beside it. Grey = hierarchy (`child`), muted amber
  = `jump`.
- Server proxies OpenCode: reads `~/.local/state/opencode/service.json`, reuses
  one persistent session (`chat_session_id`) in this repo with agent
  `hippocompass` and free model `opencode-go/beam-contributor`, relays SSE
  events as `ChatEvent`, and maps history.
- Demo graph auto-seeds when thoughts table is empty (English/Japanese example;
  `HIPPOCOMPASS_NO_DEMO=1` disables).
- Web UI, auth/pairing, and OpenTunnel `pair --remote` remain available.
- Next: cards/FSRS core loop, stronger action-card undo coverage, deeper
  subagent activity visibility, Kokoro TTS/EmbeddingGemma services.
