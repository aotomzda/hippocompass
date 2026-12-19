# Desktop installation and launcher

`packaging/install.sh` installs Hippocompass' per-user desktop client using
Rune's `rune-update` unpacked install layout (`hippocompass --install-linux
--no-xdg`), then wires the launcher, desktop entry, and icon.

Related: [Application icon](icon.md) ·
[Keyboard, modes, and commands](../keybindings.md) ·
[Build channels and update identity](../updates/channels.md) ·
[Self-update architecture](../updates/architecture.md) ·
[Release artifacts](../../releases/artifacts.md).

## Installed layout

| Path | Installed by | Purpose |
| --- | --- | --- |
| `~/.local/lib/hippocompass/bin/hippocompass` | `--install-linux` | Unpacked self-updating client binary (the target replaced by `rune-update`). |
| `~/.local/lib/hippocompass/install.json` | `--install-linux` | Install receipt (`schema`, `channel`, `installed_at`, `xdg_registered`). `--no-xdg` keeps XDG registration off so the custom desktop entry is not collided with. |
| `~/.local/bin/hippocompass` | `--install-linux` | Symlink to the installed client binary. Removed when switching channels so the installer can recreate it. |
| `~/.local/bin/hippocompass-launch` | `packaging/install.sh` | Symlink to the repo's `packaging/hippocompass-launch`. Ensures the server is running and execs the installed client. |
| `~/.local/share/applications/hippocompass.desktop` | `packaging/install.sh` | Desktop entry with `Exec=<absolute path to hippocompass-launch>` and `Icon=hippocompass`. |
| `~/.local/share/icons/hicolor/scalable/apps/hippocompass.svg` | `packaging/install.sh` | The app icon copied from `packaging/hippocompass.svg`. |
| `~/.local/share/hippocompass/` (or `HIPPOCOMPASS_DATA_DIR` / `$XDG_DATA_HOME/hippocompass`) | server/client runtime | SQLite DB, media, password file, chat session, `<data_dir>/updates` staging/store, the server preview cache `<data_dir>/cache/previews/` (fixed-sample preview WAVs, bounded 16 MiB / 64 entries; real speech is never cached), and the runtime OpenCode app workspace `<data_dir>/opencode/` with app config synced on server startup into `<data_dir>/opencode/.opencode/` from embedded `opencode-app/` assets. Not managed or deleted by the installer. |
| `$XDG_CONFIG_HOME/hippocompass/config.json` (default `~/.config/hippocompass/config.json`, or the full path in `HIPPOCOMPASS_CONFIG`) | client runtime (auto-created) | Client-owned device JSON config; holds the read-aloud voice as `{"speech":{"voice":"bf_emma"}}` (extensible JSON, unknown keys preserved on atomic save, read per use; missing/invalid falls back to `bf_emma`). Created by the client on startup/first save; the installer and channel switch leave it untouched. |
| `$XDG_CACHE_HOME/hippocompass/previews/` (default `~/.cache/hippocompass/previews/`, or `HIPPOCOMPASS_CACHE_DIR`) | client runtime | Client-owned persisted preview cache: `<voice>-<preview_version>.wav` plus `index.json`, bounded 16 MiB / 64 entries with atomic writes and RIFF/WAVE validation. Survives client restarts and is untouched by the installer and channel switch; an unwritable dir degrades to memory-only. |
| `~/.local/share/hippocompass/kokoro/` (or `HIPPOCOMPASS_KOKORO_DATA_DIR` / `$XDG_DATA_HOME/hippocompass/kokoro`) | `packaging/kokoro-setup.sh` | Kokoro read-aloud runtime: Python 3.13 `uv` venv with `kokoro-onnx` plus `models/kokoro-v1.0.onnx` and `models/voices-v1.0.bin`. Not managed or deleted by the client installer. |
| `$XDG_STATE_HOME/hippocompass/server.log` (or `~/.local/state/hippocompass/server.log`) | launcher | Log for an auto-started local server. |
| `$XDG_STATE_HOME/hippocompass/kokoro.log` (or `~/.local/state/hippocompass/kokoro.log`) | launcher | Log for an auto-started local Kokoro TTS service. |
| `$XDG_STATE_HOME/hippocompass/dev-reload.log` (or `~/.local/state/hippocompass/dev-reload.log`) | `packaging/dev-reload.sh` | Log for `Space R` dev client rebuild/reinstall/relaunch runs. |

The repo itself must remain in place (for `packaging/hippocompass-launch`,
`packaging/dev-reload.sh`, `packaging/hippocompass-server` builds, the desktop
entry source, and the icon source), or the launcher must find it via
`HIPPOCOMPASS_ROOT`.

## Install / reinstall

```sh
# Local development build (reports 'hippocompass 0.1.0 (dev)')
cargo build -p hippocompass-client
./packaging/install.sh
```

`install.sh` selects the candidate binary from:

1. `HIPPOCOMPASS_CLIENT_BIN` if set,
2. `target/release/hippocompass`,
3. `target/debug/hippocompass`.

For an official stable identity, build with the release script (which compiles
`target/release/hippocompass` as `hippocompass <version> (stable)` and packages
it) and then run the installer if you want that binary installed locally:

```sh
./packaging/build-client-release.sh 0.1.2 dist
./packaging/install.sh
```

A plain local `cargo build --release -p hippocompass-client` is still a `dev`
build (`hippocompass 0.1.0 (dev)`) — only the release script sets
`HIPPOCOMPASS_BUILD_CHANNEL=stable` and `HIPPOCOMPASS_VERSION=<version>`.

Installer side effects after installing the client:

- symlinks `packaging/hippocompass-launch` to `~/.local/bin/hippocompass-launch`,
- renders `packaging/hippocompass.desktop` with the absolute launcher path into
  `$XDG_DATA_HOME/applications/hippocompass.desktop`,
- copies `packaging/hippocompass.svg` to
  `$XDG_DATA_HOME/icons/hicolor/scalable/apps/hippocompass.svg`,
- validates the desktop file with `desktop-file-validate` when available,
- refreshes desktop/icon caches with `update-desktop-database` and
  `gtk-update-icon-cache` when available,
- prints the installed paths and the installed client channel.

Close a running client before re-installing if you want the new binary on the
desktop launcher immediately; installation/replacement is per-file and does not
kill a running process.

For local read-aloud TTS, run the one-time Kokoro setup (requires `uv` and
network access only during setup; synthesis runs offline afterwards):

```sh
./packaging/kokoro-setup.sh
```

It creates the runtime under `~/.local/share/hippocompass/kokoro/` (or
`$XDG_DATA_HOME/hippocompass/kokoro`, override `HIPPOCOMPASS_KOKORO_DATA_DIR`):
a Python 3.13 venv with `kokoro-onnx` and the `kokoro-v1.0.onnx` +
`voices-v1.0.bin` model files downloaded from the `thewh1teagle/kokoro-onnx`
model-files-v1.0 release. The client installer does not manage or remove it;
Kokoro is optional (the launcher warns but still starts the client if the
service is unavailable). The service serves `/v1/audio/speech`,
`/v1/audio/voices`, and health checks; after upgrading
`packaging/kokoro-tts.py` and the app server, restart Kokoro and the app
server once to load `/v1/audio/voices`. Changing the voice, config,
previews, or caches afterward needs no restarts.

## Channel switching

`--install-linux` refuses to replace an install receipt from another channel
(for example a `stable` release with a local `dev` build). `install.sh` handles
this before invoking `--install-linux`:

1. Read the candidate channel from the binary's `--version` output
   (`hippocompass <version> (<channel>)`).
2. Read the existing channel from `~/.local/lib/hippocompass/install.json`.
3. If both are present and differ, print
   `Switching client channel: <old> -> <new>`, remove **only**
   `~/.local/lib/hippocompass` and `~/.local/bin/hippocompass`, then run the
   unpacked install of the new channel.
4. Desktop entry, launcher symlink, icon, and all user data stay untouched.

This means installing a local dev build over the stable release (or the reverse)
is supported and does not disturb the database, media, password, chat session,
server preview cache, runtime OpenCode app workspace `<data_dir>/opencode/`
(its `opencode/.opencode/` app config is synced from the new binary's embedded
`opencode-app/` assets on next server startup; unrelated workspace data is
left untouched), or update staging under `~/.local/share/hippocompass`, nor
the client-owned device JSON config or device preview cache.

## Launcher behavior (`packaging/hippocompass-launch`)

The desktop entry runs `~/.local/bin/hippocompass-launch`. The launcher:

1. Resolves the repo root from its own resolved path (`packaging/..`), falling
   back to `HIPPOCOMPASS_ROOT` when set/needed, and exports
   `HIPPOCOMPASS_ROOT="$ROOT"` so the client can locate
   `packaging/dev-reload.sh` for `Space R` dev reload.
2. Chooses the client in this order:
   - `HIPPOCOMPASS_CLIENT_BIN` if set,
   - `~/.local/lib/hippocompass/bin/hippocompass` (the self-updating install),
   - `target/release/hippocompass`,
   - `target/debug/hippocompass`.
3. Chooses the server binary: `target/release/hippocompass-server`, falling
   back to `target/debug/hippocompass-server`.
4. Checks `GET <HIPPOCOMPASS_SERVER_URL>/health` (default
   `http://127.0.0.1:4280`). If unreachable and a server binary exists, starts
   the server detached with output appended to
   `$XDG_STATE_HOME/hippocompass/server.log`, waits up to ~4 seconds for health.
5. Checks Kokoro health at `$HIPPOCOMPASS_KOKORO_URL/health` (default
   `http://127.0.0.1:8880/v1`). If unreachable, the URL is loopback
   (`127.0.0.1`, `localhost`, or `[::1]`), and a Kokoro program exists
   (`HIPPOCOMPASS_KOKORO_BIN` if set, else `$ROOT/packaging/kokoro-tts` when
   executable), starts it detached with output appended to
   `$XDG_STATE_HOME/hippocompass/kokoro.log`, and waits up to ~6 seconds for
   health. Non-loopback URLs are health-checked only (no local program is
   started; it warns immediately); any failure warns on stderr but still
   launches the client (read-aloud fails until the service is reachable).
6. On server failure, calls `notify-send` (when available) and exits non-zero.
7. `exec`s the client with the original arguments (with `HIPPOCOMPASS_ROOT`
   exported to the resolved repo root).

Environment overrides:

| Variable | Default | Purpose |
| --- | --- | --- |
| `HIPPOCOMPASS_CLIENT_BIN` | installed client path | Force a specific client binary. |
| `HIPPOCOMPASS_CONFIG` | `$XDG_CONFIG_HOME/hippocompass/config.json` or `~/.config/hippocompass/config.json` | Full file path override for the client-owned device JSON config (read-aloud voice); resolution is override > `XDG_CONFIG_HOME` > `$HOME/.config`. |
| `HIPPOCOMPASS_CACHE_DIR` | `$XDG_CACHE_HOME/hippocompass/previews` or `~/.cache/hippocompass/previews` | Override the client-owned preview WAV cache directory (the previews directory itself, not the parent cache dir). |
| `HIPPOCOMPASS_ROOT` | repo root resolved from script | Point the launcher at a Hippocompass source checkout; the launcher exports the resolved root to the client for dev reload. |
| `HIPPOCOMPASS_SERVER_URL` | `http://127.0.0.1:4280` | Server base URL for health checks. |
| `HIPPOCOMPASS_KOKORO_URL` | `http://127.0.0.1:8880/v1` | Kokoro TTS base URL for launcher health checks and the server speech proxy. |
| `HIPPOCOMPASS_KOKORO_BIN` | unset (`$ROOT/packaging/kokoro-tts` if executable) | Override the Kokoro service program the launcher auto-starts. |
| `HIPPOCOMPASS_KOKORO_DATA_DIR` | `$XDG_DATA_HOME/hippocompass/kokoro` or `~/.local/share/hippocompass/kokoro` | Kokoro runtime directory (venv + model/voices) installed by `packaging/kokoro-setup.sh`. |
| `HIPPOCOMPASS_RELOAD_SCRIPT` | unset (auto-discovered) | Override the dev-reload helper path read by the client; wins over `HIPPOCOMPASS_ROOT` and checkout discovery when it names an existing file (tests/custom setups). |

### Dev client reload (`packaging/dev-reload.sh`)

`Space R` in the client (or **Reload client** in the command palette) spawns
`packaging/dev-reload.sh <old_pid>` detached and quits. The helper:

1. Appends output to `$XDG_STATE_HOME/hippocompass/dev-reload.log` (normally
   `~/.local/state/hippocompass/dev-reload.log`).
2. Waits for the old client process to exit (up to ~5 seconds, then kills it).
3. Runs `cargo build -p hippocompass-client`, then `./packaging/install.sh`
   with `HIPPOCOMPASS_CLIENT_BIN` pinned to `target/debug/hippocompass` so the
   fresh debug dev build is installed.
4. Relaunches detached through `~/.local/bin/hippocompass-launch` (falling back
   to the repo launcher if needed).
5. On build/install/launcher failure, sends a desktop notification via
   `notify-send` when available and exits without launching.

The helper prepends `$HOME/.cargo/bin` to `PATH` for desktop-launched sessions
and skips overlapping reloads via `flock` when available. This exists because
the running desktop client is the installed copy
(`~/.local/lib/hippocompass/bin/hippocompass`), so source edits only build into
`target/debug` and never reach the installed copy or running process; the
dev-channel updater is intentionally disabled. Note that `packaging/install.sh`
still chooses `target/release/hippocompass` before `target/debug/hippocompass`
when `HIPPOCOMPASS_CLIENT_BIN` is unset; `dev-reload.sh` pins the freshly built
debug binary explicitly. The client resolves the helper from
`HIPPOCOMPASS_RELOAD_SCRIPT` (when it names an existing file),
`HIPPOCOMPASS_ROOT`, ancestors of its executable, the launcher symlink target's
repo root, or the working directory; if none is found or spawning fails, it
logs to stderr and falls back to relaunching the current binary. See
[Keyboard, modes, and commands](../keybindings.md#dev-client-reload) for the
client-side flow.

## Desktop integration files

- `packaging/hippocompass.desktop` — freedesktop entry (`Name=Hippocompass`,
  `Exec=hippocompass-launch`, `Icon=hippocompass`, `StartupNotify=true`,
  categories/keywords). `install.sh` rewrites `Exec=` to the absolute launcher
  path in the user's applications directory.
- `packaging/hippocompass.svg` — source icon; see [Application icon](icon.md).
- `packaging/hippocompass-launch` — launcher script described above.
- `~/.local/bin/hippocompass` — CLI symlink created by `--install-linux`; the
  installed client binary's `--version`, `--install-linux`,
  `--uninstall-linux`, and `--apply-update` hooks are documented in
  [Self-update architecture](../updates/architecture.md#1-early-cli-hooks).
