# Hippocompass

A personal **capture → connect → remember** workspace: a conversational
second brain with a TheBrain-style associative graph and Anki-style spaced
repetition underneath. Built with [Rune](https://github.com/anomalyco/rune) and
the local [OpenCode](https://github.com/anomalyco/opencode) server as the LLM
backend.

*Status: first conversational Rune UI slice is live — split Plex + chat
transcript proxied through the Hippocompass server to OpenCode, project-local
Hippocompass agent/tools, Voxtype voice clips, auth/pairing, and OpenTunnel
phone testing. Cards/FSRS core loop is next.*

See [`docs/DESIGN.md`](docs/DESIGN.md) for the design and roadmap.

## Architecture

```
Rune desktop client / web UI       (talk ONLY to the Hippocompass server)
        │ HTTP + SSE
        ▼
Hippocompass server (Rust)         owns graph data + auth + proxies
        ├── OpenCode server        LLM chat via project-local agent/tools
        ├── Voxtype                WAV → transcript via `voxtype transcribe`
        ├── Kokoro TTS             planned (standalone service)
        └── EmbeddingGemma         planned (standalone service)
```

The Rune client never talks to OpenCode or Voxtype directly. The Hippocompass
server exposes one authenticated API surface (and the paired web UI).

Both the server and the Rune client follow **functional core, imperative shell**:

- **Functional core (`core/`)** — pure, synchronous, deterministic rules and
  state transitions with no I/O, database, network, process, clock, or Rune
  rendering types. This covers thought/link validation, graph traversal and
  classification, undo mapping, action-card construction, auth token/cookie
  decisions, OpenCode event translation, Voxtype output parsing, the demo graph
  spec, and (in the client) the reducer, transcript state, update presentation,
  chat layout rules, and Plex geometry.
- **Imperative shell (`shell/`)** — adapters that gather input, call the pure
  core, and execute returned decisions/effects: axum HTTP/SSE handlers, SQLite
  repository and migrations, filesystem secrets, OpenCode/Voxtype HTTP and
  subprocess clients, Rune rendering, and the client's background networking and
  recording runtime.

Shared domain types and pure graph/thought rules live in `crates/core`. Pure
core modules have no runtime dependencies and are unit-tested directly.

## Workspace

| Crate | Role |
| --- | --- |
| `crates/core` (`hippocompass-core`) | Shared domain types, chat events, API DTOs, pure thought and graph rules |
| `crates/server` (`hippocompass-server`) | Local daemon + pairing CLI: `core/` pure rules → `shell/` axum, SQLite/FTS5/sqlite-vec, event journal, OpenCode proxy, Voxtype transcription, web UI |
| `crates/services` (`hippocompass-services`) | Endpoint config and launch specs for local services |
| `crates/client` (`hippocompass-client`) | Rune desktop app: `core/` reducer + chat/Plex layout → `shell/` rendering (reusing `rune-kit::Markdown`), networking, recording, updater |
| `packaging/` | `.desktop` launcher, icon, install script, Linux client release/update-manifest builder |
| `.github/workflows/release-client.yml` | Tag/dispatch release workflow that builds and publishes the client archive + `latest.json` |
| `.opencode/` | Project-local OpenCode agent (`hippocompass`), subagents (`curator`, `librarian`, `tutor`, `sparring`, `researcher`), `hippocompass_*` tools plugin, and `hippocompass` skill |

## Quick start

Requirements for the conversational backend:

- An OpenCode background service running on this machine (discovered from
  `~/.local/state/opencode/service.json`).
- The project-local `.opencode/` config is discovered automatically for
  sessions created in this repo. The `hippocompass` agent and subagents use
  the free `opencode-go/beam-contributor` model.
- Voice uses `pw-record` (PipeWire) in the client and `voxtype transcribe` in
  the server.

```sh
# Tests / compile
cargo test --workspace
cargo check --workspace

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
- **Composer:** rounded composer card with the text input on top and controls
  below: mic button + Send. Click the mic to start a voice clip, click again to
  stop; the clip is sent to Hippocompass → Voxtype and the transcript lands in
  the composer. Send stays separate, so you can stage several clips before
  sending.
- **Demo graph:** `Language → English / Japanese`, `Vocabulary → apple`,
  `語彙 → りんご`, jump links `apple ↔ りんご` and `Vocabulary ↔ 語彙`. Disable
  auto-seeding with `HIPPOCOMPASS_NO_DEMO=1`.

### How the conversational agent works

- Project-local `.opencode/agents/hippocompass.md` is the primary agent; it is
  instructed to stay responsive and delegate work to subagents:
  - `curator` — all graph writes via `hippocompass_*` tools
  - `librarian` — searches/reads the graph
  - `tutor` — quizzes on request
  - `sparring` — explores ideas and suggests connections
  - `researcher` — web research
- `.opencode/plugins/hippocompass.ts` registers the project-local tools
  (`hippocompass_graph`, `hippocompass_search`, `hippocompass_create_thought`,
  `hippocompass_update_thought`, `hippocompass_create_link`,
  `hippocompass_delete_link`, `hippocompass_delete_thought`) which call the
  authenticated Hippocompass HTTP API.
- `.opencode/skills/hippocompass/SKILL.md` documents the graph modeling rules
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
| `GET /api/events` | required | SSE stream of domain events |
| `POST /api/pair` | required | Mint a one-time pairing code |

## Environment variables

| Variable | Default | Purpose |
| --- | --- | --- |
| `HIPPOCOMPASS_ADDR` | `127.0.0.1:4280` | App server bind address |
| `HIPPOCOMPASS_DATA_DIR` | `$XDG_DATA_HOME/hippocompass` or `~/.local/share/hippocompass` | Database, password file, media, chat session id |
| `HIPPOCOMPASS_PASSWORD` | generated file | Override server password |
| `HIPPOCOMPASS_SERVER_URL` | `http://127.0.0.1:4280` | Endpoint used by client/pair command |
| `HIPPOCOMPASS_OPENCODE_URL` / `HIPPOCOMPASS_OPENCODE_PASSWORD` | from OpenCode `service.json` | OpenCode server override |
| `HIPPOCOMPASS_WORKSPACE` | this repo | Working directory for the OpenCode session |
| `HIPPOCOMPASS_NO_DEMO` | unset | Set to `1` to skip seeding the demo graph |
| `HIPPOCOMPASS_KOKORO_URL` | `http://127.0.0.1:8880/v1` | Kokoro TTS endpoint (planned) |
| `HIPPOCOMPASS_EMBEDDING_URL` | `http://127.0.0.1:8890/v1` | EmbeddingGemma endpoint (planned) |
| `HIPPOCOMPASS_DISABLE_AUTOUPDATE` | unset | Set to `1`/`true` to disable client update checks |
| `HIPPOCOMPASS_UPDATE_FEED` | GitHub Releases `latest.json` | Override the client update manifest URL (debug loopback HTTP allowed) |
| `HIPPOCOMPASS_UPDATE_INITIAL_DELAY_MS` | `10000` | Delay before the first background update check |
| `HIPPOCOMPASS_UPDATE_AUTO_INSTALL_ON_READY` | unset | Set to `1` to install a staged update automatically (testing) |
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
  agent runtime used as the chat backend, through project-local agents,
  subagents, tools, and skills (model: `opencode-go/beam-contributor`). Its
  chat UI and `rune-update`-based desktop updater were the reference for our
  chat layout, Markdown presentation, and client-update architecture.
- **[PsychoScript](https://github.com/anomalyco/psychoscript)** — confined,
  resumable JavaScript interpreter embedded for future card templates,
  automation, study rules, and hooks.
- **[Voxtype](https://github.com/peteonrails/voxtype)** — local push-to-talk
  speech-to-text; the server runs `voxtype transcribe` for voice clips.
- **[PipeWire](https://pipewire.org/) (`pw-record`)** — microphone capture for
  in-app voice clips.
- **[SQLite](https://sqlite.org/)**, **FTS5**, and
  **[sqlite-vec](https://github.com/asg017/sqlite-vec)** — authoritative
  storage, full-text search, append-only event journal, and vector index.
- **[OpenTunnel](https://github.com/anomalyco/opentunnel)** — encrypted remote
  route used by `hippocompass-server pair --remote` for phone testing.
- **Kokoro TTS** ([hexgrad/kokoro](https://github.com/hexgrad/kokoro)) —
  planned/configured OpenAI-compatible local read-aloud service
  (`/v1/audio/speech`).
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
