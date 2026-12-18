# GitHub release workflow

`.github/workflows/release-client.yml` (workflow name `Release client`) builds
the Linux x64 client release archive and `latest.json`, then publishes them as
a GitHub Release. That release becomes the update feed read by installed
`stable` clients.

Related: [Release artifacts and manifest](artifacts.md) ·
[Build channels and update identity](../client/updates/channels.md) ·
[Self-update architecture](../client/updates/architecture.md).

## Triggers

| Trigger | Version source | Notes source |
| --- | --- | --- |
| Push a tag matching `v*` (e.g. `v0.1.2`) | Tag name with leading `v` stripped (`0.1.2`) | Workflow input `notes` is empty on tag pushes, so it defaults to `Hippocompass <version>`. |
| Manual `workflow_dispatch` | Required `version` input (semver, e.g. `0.1.2`) | Optional `notes` input; empty defaults to `Hippocompass <version>`. |

The workflow runs on `ubuntu-24.04` with `permissions: contents: write` so the
job's `github.token` can create/upload releases. No extra feed hosting is needed
because clients read
`https://github.com/aotomzda/hippocompass/releases/latest/download/latest.json`.

## Job steps

Single job: `release-linux-x64`.

1. **Checkout** `actions/checkout@v4`.
2. **Install Linux build dependencies:**
   `build-essential`, `zstd`, `mesa-vulkan-drivers`, `libvulkan1`,
   `libxkbcommon-dev`, `libwayland-dev`.
3. **Rust toolchain:** `dtolnay/rust-toolchain@stable`.
4. **Cache:** `Swatinem/rust-cache@v2` with workspace `.`.
5. **Determine version:** reads the tag or `workflow_dispatch` inputs and emits
   `version` and `notes` step outputs.
6. **Build release archive and update manifest:**

   ```sh
   ./packaging/build-client-release.sh "$VERSION" dist
   ```

   with environment `NOTES`, `SEQUENCE=${{ github.run_number }}`. This builds
   the versioned binary with `HIPPOCOMPASS_VERSION` + `HIPPOCOMPASS_BUILD_CHANNEL=stable`,
   verifies its `--version` banner, writes the `.tar.zst` archive and
   `latest.json` into `dist/`. Details are in
   [Release artifacts and manifest](artifacts.md).
7. **Publish GitHub release** (`GH_TOKEN: ${{ github.token }}`):

   ```sh
   if gh release view "$TAG" >/dev/null 2>&1; then
     gh release upload "$TAG" dist/* --clobber
   else
     gh release create "$TAG" dist/* \
       --target "$GITHUB_SHA" \
       --title "Hippocompass $TAG" \
       --notes "$NOTES" \
       --latest
   fi
   ```

   - New release: created at `v<version>` (e.g. `v0.1.2`) targeting the
     workflow commit, titled `Hippocompass v<version>`, with the notes, marked
     **latest**. Uploading `dist/*` attaches
     `hippocompass-<version>-linux-x64.tar.zst` and `latest.json`.
   - Existing release: assets are replaced in place with `--clobber`; release
     title/notes/latest status are not changed by the upload step.
   - Marking the release latest makes GitHub's
     `/releases/latest/download/latest.json` URL serve this release's manifest,
     which is the feed URL compiled into `stable` clients.

## Dispatching a release

Manual dispatch example (from the repo root):

```sh
gh workflow run release-client.yml --ref main \
  -f version=0.1.2 \
  -f notes="Release notes for 0.1.2"

# Discover and watch the run
gh run list --workflow=release-client.yml --limit 5
gh run watch <run-id> --exit-status
```

Tag-based release:

```sh
git tag v0.1.2
git push origin v0.1.2
```

The version must be valid semver (`X.Y.Z` with optional prerelease/build
suffix) and must be newer than the installed client's version to be offered as
an update (semantic version comparison). For example, after local dev work that
follows the published `v0.1.1`, use the next release version such as `0.1.2`
so stable `0.1.1` clients see it as newer.

## Verifying a published release

```sh
# Workflow result
gh run list --workflow=release-client.yml --limit 5

# Release metadata and assets
gh release view v0.1.2 -R aotomzda/hippocompass \
  --json tagName,isDraft,isPrerelease,url,assets \
  --jq '{tag: .tagName, draft: .isDraft, prerelease: .isPrerelease, url, assets: [.assets[].name]}'

# Feed URL resolves to the manifest
curl -fsSL -o /dev/null -w 'latest.json HTTP %{http_code}\n' \
  https://github.com/aotomzda/hippocompass/releases/latest/download/latest.json
```

Checklist:

- Workflow job succeeded (the build step printed the archive size/SHA-256 and
  manifest path).
- Release is not draft/prerelease and is marked latest (the latest download URL
  returns HTTP 200).
- Assets include `hippocompass-<version>-linux-x64.tar.zst` and `latest.json`.
- `latest.json` has `schema: 1`, `app: "hippocompass"`, `artifact: "client"`,
  `channel: "stable"`, the expected `release.version`, and a
  `linux-x64-zst` target whose `url`, `size`, and `sha256` match the attached
  archive.
- A stable client sees the version as an available update; local `dev` builds
  ignore the GitHub feed by design (see
  [Build channels](../client/updates/channels.md)).

## Operational notes

- The repo is public; never put runtime data, DBs, passwords, chat sessions, or
  secrets into release assets. Release archives contain only `bin/hippocompass`.
- The workflow requires `contents: write` (and a GitHub token with workflow
  scope for manual dispatch from a local `gh` CLI).
- A failed workflow can be re-run or re-dispatched with the same version; the
  publish step replaces existing release assets via `--clobber` for an existing
  tag.
