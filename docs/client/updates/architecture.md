# Client self-update architecture

Hippocompass mirrors OpenCode Desktop's client self-update path: the Rune
desktop client embeds the `rune-update` crate's background updater, which
checks a release manifest, downloads and verifies a `.tar.zst`, stages the
unpacked client, and hands off to an out-of-process `--apply-update` helper
that atomically swaps the install and relaunches.

- **Pure rules:** `crates/client/src/core/update.rs` (presentation state,
  chip/button decisions) and `crates/client/src/core/state.rs` (reducer).
- **Imperative shell:** `crates/client/src/shell/updater.rs` (build identity,
  environment config, feed/transport/store/platform wiring, CLI hooks).

Related: [Build channels and update identity](channels.md) ·
[Update UI behavior](update-ui.md) ·
[Desktop installation](../packaging/installation.md) ·
[Release artifacts](../../releases/artifacts.md).

## Components

| Path | Responsibility |
| --- | --- |
| `crates/client/src/core/update.rs` | Pure `UpdateState`, `UpdatePhase`, `UpdateProblem`, top-bar `update_chip`, `build_badge`, and `corner_update_button`. |
| `crates/client/src/core/state.rs` | Reducer for `ServerMsg::Update` / `ServerMsg::UpdateError` and `UiEvent::UpdateChipClicked`; emits `Effect::CheckUpdate` or `Effect::InstallUpdate`; never appends update status to the chat transcript. |
| `crates/client/src/shell/updater.rs` | Compiled-in `version()` / `build_channel()`; runtime environment config; feed construction; `rune-update` service; snapshot -> `UpdateState` mapping; early CLI hooks. |
| `crates/client/src/main.rs` | Runs `handle_cli()` before starting Rune and signals the update handoff readiness via `rune::handoff::enter_if_not_yet_with_legacy(Some("HIPPOCOMPASS_UPDATE"))`. |
| `packaging/install.sh`, `packaging/hippocompass-launch` | Per-user unpacked install, launcher, desktop entry, icon, and channel switching. |
| `packaging/build-client-release.sh` | Builds versioned `stable` release archives and `latest.json`. |

## Build identity

The client's updater identity is compiled in:

- `version()` uses `HIPPOCOMPASS_VERSION` when set at compile time, otherwise
  the crate version (`0.1.0` in `Cargo.toml`).
- `build_channel()` uses `HIPPOCOMPASS_BUILD_CHANNEL` when set, otherwise
  `dev`.
- `hippocompass --version` prints `hippocompass <version> (<channel>)`, e.g.
  `hippocompass 0.1.0 (dev)` for local builds or
  `hippocompass 0.1.1 (stable)` for official releases.

Only `packaging/build-client-release.sh` builds official `stable` artifacts, and
it verifies the binary reports `hippocompass <version> (stable)` before
packaging. See [Build channels](channels.md) for the full model.

## Lifecycle

### 1. Early CLI hooks

`main` calls `shell::updater::handle_cli()` first:

| Flag | Behavior |
| --- | --- |
| `--version` | Prints `hippocompass <version> (<channel>)` and exits. |
| `--install-linux` | Delegates to `rune-update` apply host (`ApplyHostConfig` with the data dir + Linux config) to install the unpacked per-user layout. |
| `--uninstall-linux` | Same `rune-update` host path; removes the unpacked layout. |
| `--apply-update` | Detached helper mode used by the updater handoff to atomically swap the install and relaunch. |

After the hooks, `main` enters the Rune handoff protocol so a waiting
`--apply-update` supervisor can observe startup readiness (main entered, gate,
first frame) and roll back if the new build fails before presenting.

### 2. Updater service startup

`UpdaterHandle::start(waker)` returns `None` when any of these hold:

- the process is headless (`rune::is_headless()`, e.g. `--snap`);
- `HIPPOCOMPASS_DISABLE_AUTOUPDATE` is `1` or `true`;
- the build channel is not `stable` **and** `HIPPOCOMPASS_UPDATE_FEED` is not
  set.

When disabled, `UpdateState::default()` is `UpdatePhase::Disabled`, which hides
the update chip; non-stable builds then show the non-clickable `v<version> · dev`
badge in the top bar.

When enabled, the `rune-update` service runs off the UI thread and wakes the
Rune loop through a waker. `poll()` forwards the service's quit/relaunch and
apply-error signals; the client approves the quit request and calls
`tx.relaunch()` or `tx.quit()` when the platform hands off.

### 3. Feed check

Default configuration in `build_config()` / `build_feed()`:

| Setting | Value |
| --- | --- |
| Manifest URL | `https://github.com/aotomzda/hippocompass/releases/latest/download/latest.json` |
| Feed override | `HIPPOCOMPASS_UPDATE_FEED` (trimmed non-empty URL) |
| First check delay | 10 s (`HIPPOCOMPASS_UPDATE_INITIAL_DELAY_MS`) |
| Check interval | 600 s (10 minutes) |
| Auto check | enabled |
| Manifest timeout | 30 s |
| Expected identity | `app: hippocompass`, `artifact: client`, `channel: <build channel>` |
| Transport | `rune-update` `UreqTransport` over HTTPS (loopback HTTP allowed for local debug feeds) |
| Signature mode | `SignatureMode::Disabled` (Ed25519 off; integrity comes from TLS, size, SHA-256, and version-banner probing) |
| Update store | `<data_dir>/updates/store.json` (`FileUpdateStore`) |
| Updates / staging dir | `<data_dir>/updates` |
| Helper prefix | `hippocompass-update-helper-` |
| User agent | `hippocompass/<version>/client` |
| App slug / bundle id | `hippocompass` / `com.hippocompass.desktop` |
| Package / WM class / URL scheme | `hippocompass` |
| Managed desktop marker | `X-Hippocompass-Managed=true` |
| Sibling binary handling | `hippocompass` is the GUI exe; `hippocompass-server` is an excluded sibling binary (the server lives in the repo and is not swapped by client updates) |
| Auto-install when ready | off unless `HIPPOCOMPASS_UPDATE_AUTO_INSTALL_ON_READY=1` (`true` also works) |
| Install on quit | disabled |

The feed is built as a `StaticJsonFeed` with expected identity
`("hippocompass", "client", build_channel())`, so a manifest with a different
app, artifact, or channel is rejected before download — including manifests
served via `HIPPOCOMPASS_UPDATE_FEED`. See
[Build channels](channels.md#feed-identity-enforcement).

### 4. Download, verify, and stage

For a newer version matching the channel, `rune-update`:

1. selects the platform target (`linux-x64-zst` for x86_64 releases),
2. resolves the manifest's relative archive URL,
3. streams the `.tar.zst` into `<data_dir>/updates`,
4. enforces the manifest's exact byte size and SHA-256,
5. unpacks into a private staging tree,
6. runs the staged binary's `--version` and checks the `hippocompass` banner
   and expected version/channel,
7. persists the staged/ready receipt in `<data_dir>/updates/store.json`.

### 5. Install and restart

The user-facing surfaces are described in
[Update UI behavior](update-ui.md). When an install is requested
(`Ready` or `DownloadRequired` phases via `Effect::InstallUpdate`, or
auto-install when enabled):

1. The running client spawns itself as a detached
   `/proc/self/exe --apply-update ... --relaunch` helper.
2. The old client quits through Rune (`tx.relaunch()` on handoff).
3. The supervisor waits for the old process to exit, then atomically exchanges
   the unpacked install directory (`~/.local/lib/hippocompass`).
4. It starts the replacement with the original argv, waits for the Rune
   readiness handoff from the new process, and rolls back if the replacement
   fails before presenting a frame.

`CurrentVersion` (`snapshot.version`) is mapped to
`UpdateState.current_version`; the staged/target version is mapped to
`target_version`. Progress percent is the snapshot progress fraction floored to
`0..=100`.

### Snapshot -> `UpdatePhase` mapping

| `rune-update` `View` | `UpdatePhase` |
| --- | --- |
| `Starting` / `Idle` | `Idle` |
| `Disabled` | `Disabled` |
| `Checking` | `Checking` |
| `Downloading(v)` | `Downloading` (with `target_version = v`) |
| `UpToDate` | `UpToDate` |
| `Installed(v)` | `Installed(v)` |
| `Ready(v)` | `Ready(v)` |
| `DownloadRequired(v)` | `DownloadRequired(v)` |
| `Installing(v)` | `Installing(v)` |
| `Error(message)` | `Error(message)` |

An apply handoff failure surfaces as `ServerMsg::UpdateError`, which sets the
UI's compact `UpdateProblem::ApplyFailed` state instead of touching the chat.

## Data layout

The client data directory resolves as:

1. `HIPPOCOMPASS_DATA_DIR` if set and non-empty,
2. `$XDG_DATA_HOME/hippocompass`,
3. `~/.local/share/hippocompass`.

| Path | Purpose |
| --- | --- |
| `<data_dir>/updates/` | Updater staging/download workspace. |
| `<data_dir>/updates/store.json` | `rune-update` persistent store (rollout bucket and installed release record). |
| `~/.local/lib/hippocompass/bin/hippocompass` | Installed client binary (the self-update target). |
| `~/.local/lib/hippocompass/install.json` | Unpacked install receipt (`channel`, timestamps, XDG flag). |

Server data, SQLite DB, media, password file, and chat session also live under
`<data_dir>` and are never part of the client install prefix replaced during
updates or channel switches.

## Safety invariants

- Channel identity is part of the manifest contract
  (`app = hippocompass`, `artifact = client`, `channel = build channel`); a
  local `dev` build cannot be replaced by a `stable` GitHub release and vice
  versa.
- Every download must match the manifest's declared size and SHA-256; the
  unpacked binary must also report the expected `hippocompass <version>
  (<channel>)` banner before it is staged.
- The updater swaps only the unpacked client install prefix and never touches
  `<data_dir>`; `hippocompass-server` is excluded as a sibling binary.
- Install-on-quit is disabled; installs go through the explicit restart/handoff
  path with rollback on readiness failure.
- Update status and errors are kept in compact UI states; updates never append
  conversation transcript notices (see [Update UI behavior](update-ui.md)).
