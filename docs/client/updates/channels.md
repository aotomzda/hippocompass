# Build channels and update identity

Hippocompass separates **local development builds** (`dev`) from **official
GitHub releases** (`stable`). This prevents a local build with newer code from
being overwritten by an older-but-higher-numbered GitHub release, and prevents
stable releases from accepting local/dev manifests.

Related: [Self-update architecture](architecture.md) ·
[Update UI behavior](update-ui.md) ·
[Desktop installation](../packaging/installation.md).

## Channel model

| Build | Compile-time identity | `--version` output | Updater behavior | Top-bar resting state |
| --- | --- | --- | --- | --- |
| Local `cargo build`, `cargo run`, `cargo test` (debug or release) | `HIPPOCOMPASS_BUILD_CHANNEL` unset -> `dev`; `HIPPOCOMPASS_VERSION` unset -> crate version (`0.1.0`) | `hippocompass 0.1.0 (dev)` | Disabled unless `HIPPOCOMPASS_UPDATE_FEED` is explicitly set | Non-clickable `v0.1.0 · dev` badge |
| Official release build (`packaging/build-client-release.sh` / `Release client` workflow) | Script sets `HIPPOCOMPASS_VERSION=<release>` and `HIPPOCOMPASS_BUILD_CHANNEL=stable` | `hippocompass <version> (stable)` | Enabled; checks GitHub Releases `latest.json` | Clickable `v<version>` chip (manual check) |
| Manual build with explicit env | `HIPPOCOMPASS_VERSION=<v> HIPPOCOMPASS_BUILD_CHANNEL=stable cargo build ...` | `hippocompass <v> (stable)` | Enabled like a release build | Same as stable |

The channel is **compiled in** via `option_env!` in
`crates/client/src/shell/updater.rs`; it is not a runtime command-line switch.
Local release-profile binaries (`cargo build --release`) still report `dev` and
`0.1.0` unless those compile-time variables are set.

### Why this split exists

Previously, local builds defaulted to `stable` with version `0.1.0`. When
GitHub published stable `v0.1.1`, the local `0.1.0 (stable)` dev build saw it as
a newer semantic version and self-updated backwards (replacing newer local code
with the older release). Channel-wide identity fixes that: the GitHub feed only
belongs to `stable`, while local builds are `dev` and ignore the GitHub feed by
default.

## Feed identity enforcement

`build_feed()` wraps both the default GitHub URL and
`HIPPOCOMPASS_UPDATE_FEED` overrides in `StaticJsonFeed` with:

```text
expected identity = ("hippocompass", "client", build_channel())
```

A manifest is rejected unless it declares:

```json
{
  "app": "hippocompass",
  "artifact": "client",
  "channel": "<build channel>"
}
```

Consequences:

- Official GitHub release manifests declare `"channel": "stable"` and are
  accepted only by `stable` builds.
- Local dev builds never query the GitHub feed unless a feed override is set,
  and a `stable` manifest served via an override is still rejected for a `dev`
  build.
- To test updates on a local dev build, serve a manifest with
  `"channel": "dev"` (and an artifact whose staged binary reports the matching
  version/channel banner). The manifest version must still be a newer semantic
  version than the running client.

Example dev manifest shape:

```json
{
  "schema": 1,
  "app": "hippocompass",
  "artifact": "client",
  "channel": "dev",
  "sequence": 1,
  "release": {
    "version": "0.1.2",
    "notes": "Local dev test",
    "rollout_percent": 100,
    "required": false,
    "targets": {
      "linux-x64-zst": {
        "url": "hippocompass-0.1.2-linux-x64.tar.zst",
        "size": 12345678,
        "sha256": "<64 hex characters>"
      }
    }
  }
}
```

`packaging/build-client-release.sh` emits `channel: stable` only; dev test
artifacts need to be built with
`HIPPOCOMPASS_VERSION=<v> HIPPOCOMPASS_BUILD_CHANNEL=dev` and packaged with a
matching `dev` manifest.

## Runtime environment variables

| Variable | Default | Effect |
| --- | --- | --- |
| `HIPPOCOMPASS_DISABLE_AUTOUPDATE` | unset | `1` or `true` disables the updater even for `stable` builds or explicit feeds. |
| `HIPPOCOMPASS_UPDATE_FEED` | GitHub `releases/latest/download/latest.json` | Overrides the manifest URL; enables the updater on non-`stable` builds; manifest channel must match the build channel. Loopback HTTP works for local debug feeds. |
| `HIPPOCOMPASS_UPDATE_INITIAL_DELAY_MS` | `10000` | Milliseconds before the first background update check. |
| `HIPPOCOMPASS_UPDATE_AUTO_INSTALL_ON_READY` | unset | `1` or `true` installs a staged update automatically when ready (testing). |
| `HIPPOCOMPASS_DATA_DIR` | `$XDG_DATA_HOME/hippocompass` or `~/.local/share/hippocompass` | Data root; update staging/store live in `<data_dir>/updates`. |

## Compile-time environment variables

| Variable | Default | Effect |
| --- | --- | --- |
| `HIPPOCOMPASS_VERSION` | Cargo crate version (`0.1.0`) | Embedded runtime version and manifest comparison target. |
| `HIPPOCOMPASS_BUILD_CHANNEL` | `dev` | Embedded channel used by `--version`, feed identity, and updater gating. Set to `stable` only by `packaging/build-client-release.sh` for official releases. |

## Installation channel receipt and switching

`--install-linux` writes `~/.local/lib/hippocompass/install.json` containing a
`channel` field. `packaging/install.sh` compares the channel reported by the
candidate binary's `--version` against that receipt:

- same channel: normal reinstall over the existing client prefix;
- different channel (for example `stable -> dev`): removes only
  `~/.local/lib/hippocompass` and `~/.local/bin/hippocompass`, then installs the
  new channel and prints `Switching client channel: <old> -> <new>`.

User data (`~/.local/share/hippocompass`: SQLite DB, media, password, chat
session, update cache) is untouched. Details and commands are in
[Desktop installation and launcher](../packaging/installation.md).

## Checking a build's channel

```sh
~/.local/lib/hippocompass/bin/hippocompass --version
# hippocompass 0.1.0 (dev)      # local build
# hippocompass 0.1.1 (stable)   # official release build

cat ~/.local/lib/hippocompass/install.json
# { "schema": 1, "channel": "dev", ... }
```

The installed receipt channel should match the binary's `--version` channel.
