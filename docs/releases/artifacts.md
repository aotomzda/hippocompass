# Release artifacts and manifest

`packaging/build-client-release.sh` produces the two artifacts consumed by the
`Release client` workflow and by installed `stable` clients:

1. `hippocompass-<version>-linux-<arch>.tar.zst`
2. `latest.json`

Related: [GitHub release workflow](workflow.md) ·
[Self-update architecture](../client/updates/architecture.md) ·
[Build channels and update identity](../client/updates/channels.md).

## Usage

```sh
NOTES="Release notes" SEQUENCE=42 \
  ./packaging/build-client-release.sh <version> [out-dir]
```

- `<version>` (required): semver matching
  `^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?$` (e.g. `0.1.2`).
- `[out-dir]`: output directory, default `dist`.
- Environment:
  - `NOTES`: release notes embedded in `latest.json`; default
    `Hippocompass <version>`.
  - `SEQUENCE`: manifest sequence integer; default `SEQUENCE` / `GITHUB_RUN_NUMBER`
    / `1` (the workflow passes `github.run_number`).
  - `HIPPOCOMPASS_CLIENT_BIN`: skip the release build and package an existing
    binary (still validated for the exact `--version` banner).

## Build and validation pipeline

1. **Platform checks:** Linux only (`uname -s` must be `Linux`); supported
   architectures are `x86_64` (`x64`, target key `linux-x64-zst`) and
   `aarch64`/`arm64` (`arm64`, target key `linux-arm64-zst`). CI currently runs
   only `ubuntu-24.04` x64, so published releases use `linux-x64-zst`.
2. **Stable binary build:** unless `HIPPOCOMPASS_CLIENT_BIN` is set, runs:

   ```sh
   HIPPOCOMPASS_VERSION="$VERSION" HIPPOCOMPASS_BUILD_CHANNEL=stable \
     cargo build --release -p hippocompass-client
   ```

   This embeds the release version/channel and leaves the verified binary at
   `target/release/hippocompass`.
3. **Banner verification:** runs `"$BIN" --version` and requires exact equality
   to `hippocompass <version> (stable)`. Any mismatch aborts before packaging.
4. **Archive creation:** stages the binary as `bin/hippocompass` (mode `0755`)
   and writes a zstd-compressed tar with numeric root ownership:

   ```sh
   tar --zstd --owner=0 --group=0 --numeric-owner -cf "$ARCHIVE" -C "$STAGING" bin
   ```

   Archive layout:

   ```text
   bin/
   bin/hippocompass
   ```

5. **Digest and manifest generation:** computes archive byte size and SHA-256,
   then writes `<out-dir>/latest.json` with Python.

## Manifest schema (`latest.json`)

```json
{
  "schema": 1,
  "app": "hippocompass",
  "artifact": "client",
  "channel": "stable",
  "sequence": 42,
  "release": {
    "version": "0.1.2",
    "notes": "Release notes",
    "rollout_percent": 100,
    "required": false,
    "targets": {
      "linux-x64-zst": {
        "url": "hippocompass-0.1.2-linux-x64.tar.zst",
        "size": 24277210,
        "sha256": "<64 lowercase hex characters>"
      }
    }
  }
}
```

| Field | Meaning |
| --- | --- |
| `schema` | Manifest schema version (`1`). |
| `app` | Application slug; must equal the client's expected identity `hippocompass`. |
| `artifact` | Artifact kind; must equal `client`. |
| `channel` | Release channel; `stable` for official releases. Must match the client's compiled build channel. |
| `sequence` | Monotonic release sequence (`SEQUENCE` / workflow run number). |
| `release.version` | Release version (compared against the installed client version). |
| `release.notes` | Human-readable release notes carried in the manifest metadata. |
| `release.rollout_percent` | Rollout percentage; currently `100` (all clients). |
| `release.required` | Whether the update is mandatory; currently `false`. |
| `release.targets.<key>` | Platform target. Linux x86_64 uses `linux-x64-zst`; each target has `url` (relative to the manifest location, i.e. the GitHub release asset), `size` (bytes), and `sha256` (archive digest). |

The manifest URL is resolved relative to GitHub's latest release:

```text
https://github.com/aotomzda/hippocompass/releases/latest/download/latest.json
```

so the release marked **latest** on GitHub is the one served to clients. See
the [GitHub release workflow](workflow.md).

## Client-side verification

`rune-update` uses the manifest as follows (full flow in
[Self-update architecture](../client/updates/architecture.md)):

- feed identity must match `("hippocompass", "client", <build channel>)`;
- manifest timeout is 30 s; transport is HTTPS (`UreqTransport`) with loopback
  HTTP allowed for local debug feeds;
- Ed25519 manifest signing is disabled (`SignatureMode::Disabled`); integrity
  relies on TLS, the declared archive `size`, SHA-256 verification of the
  downloaded `.tar.zst`, and probing the unpacked staged binary's
  `hippocompass <version> (<channel>)` banner;
- a release must be a newer semantic version than the running stable client to
  be offered;
- only the unpacked install prefix (`~/.local/lib/hippocompass`) is swapped on
  install; user data under `~/.local/share/hippocompass` is never part of the
  archive or replacement.

## Local release build example

```sh
NOTES="Local candidate" SEQUENCE=1 \
  ./packaging/build-client-release.sh 0.1.2 dist

ls -l dist/
# dist/hippocompass-0.1.2-linux-x64.tar.zst
# dist/latest.json

sha256sum dist/hippocompass-0.1.2-linux-x64.tar.zst
cat dist/latest.json
```

Running the script locally also leaves `target/release/hippocompass` as
`hippocompass 0.1.2 (stable)`, which `./packaging/install.sh` can install for
local testing if desired (see
[Desktop installation](../client/packaging/installation.md)).

## Constraints and invariants

- Never commit `dist/`, runtime DB/media/password/chat session, or secrets.
- Release versions must be strictly newer than the currently published stable
  version for clients to accept them (e.g. publish `0.1.2` rather than
  re-uploading `0.1.1` with new code, because `0.1.1` clients will not treat the
  same version as an update).
- The archive must contain only the client binary (`bin/hippocompass`); the
  local server (`hippocompass-server`) is a separate source build excluded from
  updater sibling handling.
- Both assets (`hippocompass-<version>-linux-<arch>.tar.zst` and `latest.json`)
  must be attached to the release marked latest so the relative archive URL in
  the manifest resolves.
