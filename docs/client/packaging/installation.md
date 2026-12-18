# Desktop installation and launcher

`packaging/install.sh` installs Hippocompass' per-user desktop client using
Rune's `rune-update` unpacked install layout (`hippocompass --install-linux
--no-xdg`), then wires the launcher, desktop entry, and icon.

Related: [Application icon](icon.md) ·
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
| `~/.local/share/hippocompass/` (or `HIPPOCOMPASS_DATA_DIR` / `$XDG_DATA_HOME/hippocompass`) | server/client runtime | SQLite DB, media, password file, chat session, and `<data_dir>/updates` staging/store. Not managed or deleted by the installer. |
| `$XDG_STATE_HOME/hippocompass/server.log` (or `~/.local/state/hippocompass/server.log`) | launcher | Log for an auto-started local server. |

The repo itself must remain in place (for `packaging/hippocompass-launch`,
`packaging/hippocompass-server` builds, the desktop entry source, and the icon
source), or the launcher must find it via `HIPPOCOMPASS_ROOT`.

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
or update staging under `~/.local/share/hippocompass`.

## Launcher behavior (`packaging/hippocompass-launch`)

The desktop entry runs `~/.local/bin/hippocompass-launch`. The launcher:

1. Resolves the repo root from its own resolved path (`packaging/..`), or
   `HIPPOCOMPASS_ROOT` when set/needed.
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
5. On failure, calls `notify-send` (when available) and exits non-zero.
6. `exec`s the client with the original arguments.

Environment overrides used by the launcher:

| Variable | Default | Purpose |
| --- | --- | --- |
| `HIPPOCOMPASS_CLIENT_BIN` | installed client path | Force a specific client binary. |
| `HIPPOCOMPASS_ROOT` | repo root resolved from script | Point the launcher at a Hippocompass source checkout. |
| `HIPPOCOMPASS_SERVER_URL` | `http://127.0.0.1:4280` | Server base URL for health checks. |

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
