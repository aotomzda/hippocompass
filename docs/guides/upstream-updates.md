# Upstream updates

Guide for checking, upgrading, and verifying the two fast-moving upstream dependencies on the `blood` branch: [Blood](https://github.com/anomalyco/blood) and [PsychoScript](https://github.com/anomalyco/psychoscript).

## Current upstream pins

- **Blood (`anomalyco/blood`):** compiler `v0.0.30` (`blood 0.0.30`, `#b47e811c`, store vintage `#0a10e4f8`, tag commit `c28f09053cb2fdabfd3bd6ee6aa8222ad3614309`). All Blood packages (`ui`, `ui.app`, `ui.tokens`, `motion`, and `svg` in [`package.blood`](../../package.blood), `regex` in [`vendor/psychoscript/package.blood`](../../vendor/psychoscript/package.blood), and their transitive `ui.*`/`abi`/`color`/`gpu`/`xml` siblings in [`package.lock`](../../package.lock)) resolve cleanly via `source: .Blood` (`refs/tags/v0.0.30`).
- **PsychoScript (`anomalyco/psychoscript`):** `vendor/psychoscript/` is vendored from `blood/psychoscript` plus `LICENSE` at `main` commit `1a770354ec1c767c6d02c56470c154ce85a89fe9` (post-`v0.23.0`, 6 `fix(blood):` commits ahead of `f82621369f69db0b1a26f044402d7e90064b77fc`, MIT, `caps: []`, zero FFI) and wired into the root [`workspace.blood`](../../workspace.blood) (`members: [".", "vendor/psychoscript"]`).

## Checking for updates

These read-only commands work without `gh` authentication:

```bash
# Built-in Blood release check (exits 0=current, 1=update available, 2=error)
blood update --check

# Blood tagged releases and recent main commits
git ls-remote --tags --refs https://github.com/anomalyco/blood.git | awk '{print $2 "\t" $1}' | sort -V | tail -n 10
curl -s https://api.github.com/repos/anomalyco/blood/releases/latest \
  | python3 -c "import sys,json; r=json.load(sys.stdin); print(r.get('tag_name'), r.get('published_at'), r.get('html_url'))"
curl -s 'https://api.github.com/repos/anomalyco/blood/commits?per_page=5' \
  | python3 -c "import sys,json; d=json.load(sys.stdin); print('\n'.join(f\"{c['sha'][:8]} {c['commit']['committer']['date']} {c['commit']['message'].splitlines()[0]}\" for c in d))"

# Inspect release notes and API diff before upgrading (distinguishes 0-diff patches from breaking releases)
TAG=<target-tag>
curl -sL "https://github.com/anomalyco/blood/releases/download/$TAG/api-diff.txt" | head -n 60
curl -sL "https://github.com/anomalyco/blood/releases/download/$TAG/UPGRADE.md"

# PsychoScript HEAD, latest release notes, and recent blood/psychoscript commits
git ls-remote https://github.com/anomalyco/psychoscript.git HEAD
curl -s https://api.github.com/repos/anomalyco/psychoscript/releases/latest \
  | python3 -c "import sys,json; r=json.load(sys.stdin); print(r.get('tag_name'), r.get('published_at'), r.get('html_url')); print(r.get('body') or '')"
curl -s 'https://api.github.com/repos/anomalyco/psychoscript/commits?path=blood/psychoscript&per_page=10' \
  | python3 -c "import sys,json; d=json.load(sys.stdin); print('\n'.join(f\"{c['sha'][:8]} {c['commit']['committer']['date']} {c['commit']['message'].splitlines()[0]}\" for c in d))"

# Compare changed files since the pinned commit (distinguishes 0-diff tag syncs from Blood-runtime changes)
PIN=<pinned-sha>
TARGET=<target-tag-or-sha>
curl -s "https://api.github.com/repos/anomalyco/psychoscript/compare/$PIN...$TARGET" \
  | python3 -c "import sys,json; c=json.load(sys.stdin); print('\n'.join(f\"{f['status']:8} +{f['additions']}/-{f['deletions']}  {f['filename']}\" for f in c.get('files', [])))"
```

## Upgrading Blood (compiler and `.Blood` packages)

All `.Blood` dependencies (`ui`, `ui.app`, `ui.tokens`, `motion`, `svg`, and `regex`, plus transitive `xml`) resolve together in [`package.lock`](../../package.lock) against the installed Blood release tag.

1. Upgrade the `blood` toolchain and verify the active version, default toolchain, and `store vintage` hash (needed for the pin line above):

   ```bash
   # Latest stable release (SHA-256 verified)
   blood update
   # Or pin to a specific release version:
   # blood toolchain install <ver> && blood toolchain default <ver>

   blood --version && blood toolchain list
   ```

2. Check the installed release artifacts under `~/.blood/toolchains/<tag>/share/migrations/` (`UPGRADE.md`, `api-diff.txt`). On releases with breaking changes or migration rules, preview and apply rewrites (`blood rewrite --to <ver> --from <prev>`, then add `--apply`); skip this step on 0-API-diff patch releases.
3. Refresh the lockfile, inspect `package.lock`, and run the verification gate from the repo root:

   ```bash
   blood pkg lock            # or `blood pkg update` if `blood pkg lock` retains an older `refs/tags/<prev>`
   git diff package.lock     # confirm every LockedDep points to the target commit SHA and `refs/tags/<tag>`
   blood check .
   blood lint .
   blood test 'hippocompass.' --engine native
   blood build --dev
   blood build --release
   ```

4. Keep the upgrade in its own commit (separate from feature work and, when possible, separate from PsychoScript bumps).
5. Watch for version skew: upstream [`vendor/psychoscript/deps.sh`](../../vendor/psychoscript/deps.sh) can pin an older Blood release (for example `v0.0.23` while this repo locks `v0.0.30`). If a new Blood release breaks `vendor/psychoscript/`, either bump PsychoScript in tandem or roll back quickly (`blood toolchain default <prev> && git checkout package.lock`) until upstream catches up.

## Upgrading vendored `vendor/psychoscript/`

Hippocompass vendors `blood/psychoscript` in-repo because upstream `blood/psychoscript/package.blood` declares `regex` without a root `workspace.blood`, which `blood pkg lock` cannot consume directly as a `.Git` dependency.

1. Confirm `git status` is clean, then sync upstream `blood/psychoscript/` plus `LICENSE` from the target `anomalyco/psychoscript` tag/commit (skip this step when `compare/$PIN...$TARGET` shows zero changes under `blood/psychoscript/` and `LICENSE`):

   ```bash
   TMP=$(mktemp -d)
   trap 'rm -rf "$TMP"' EXIT
   git clone --depth 1 --branch "$TARGET" https://github.com/anomalyco/psychoscript.git "$TMP"
   rsync -a --delete "$TMP/blood/psychoscript/" vendor/psychoscript/
   cp "$TMP/LICENSE" vendor/psychoscript/LICENSE
   ```

2. Re-apply the two minimal local patches (inspect `git diff vendor/psychoscript/` afterward to confirm nothing extra changed):
   - [`vendor/psychoscript/package.blood`](../../vendor/psychoscript/package.blood): set `Dep { name: "regex", source: .Blood, caps: [] }`.
   - [`vendor/psychoscript/src/runtime.blood`](../../vendor/psychoscript/src/runtime.blood):
     - Add `priv use_blood_host: bool = false` to `pub struct Runtime`.
     - Add:

       ```blood
       pub fn rt_enable_blood_host(mut rt: Runtime) {
           rt.use_blood_host = true
       }

       pub fn rt_register_blood_fn(mut rt: Runtime, name: str) {
           rt_register_host_fn(mut rt, name, 0u32, HOST_FLAG_SYNC | HOST_FLAG_BLOOD, 0u64, 0u64)
       }
       ```

     - Propagate `vm.use_blood_host = rt.use_blood_host` in `rt_boot_vm`.
3. Keep all Hippocompass host and bridge logic outside `vendor/psychoscript/` (in `src/script_bridge.blood`, `src/content.blood`, `src/extensions.blood`, and `src/node_runtime.blood`).
4. Run the verification gate below.

### Upstream lint baseline

Because [`workspace.blood`](../../workspace.blood) includes both `.` and `vendor/psychoscript`, `blood lint .` checks the vendored crate as well. `src/*.blood` currently has **0 warnings and 0 advice**; `vendor/psychoscript/` carries 5 upstream `advice` items left untouched to minimize the local diff:

- [`vendor/psychoscript/src/compiler/compiled.blood`](../../vendor/psychoscript/src/compiler/compiled.blood) (`ps.CodeStore.get`, line 31): `advice lint[bool_param_flag]` (2 `bool` parameters).
- [`vendor/psychoscript/src/runtime.blood`](../../vendor/psychoscript/src/runtime.blood) (`rt_boot_vm`, line 605): 2× `advice lint[needless_clone]` on `rt.host_fns.clone()` and `rt.host_nss.clone()`.
- [`vendor/psychoscript/src/vm.blood`](../../vendor/psychoscript/src/vm.blood) (`priv struct Frame`, line 110): `advice lint[large_copy_struct]` (72 bytes).
- [`vendor/psychoscript/src/vm.blood`](../../vendor/psychoscript/src/vm.blood) (`priv struct TvCache`, line 8766): `advice lint[large_copy_struct]` (88 bytes).

### Condition for retiring `vendor/psychoscript/`

`vendor/psychoscript/` and the extra workspace member in [`workspace.blood`](../../workspace.blood) can be removed once upstream `anomalyco/psychoscript` both:

1. Exposes pure-Blood `ps.Host` registration on `Runtime` (replacing `rt_enable_blood_host` and `rt_register_blood_fn`).
2. Structures `blood/psychoscript` so `blood pkg lock` can fetch and lock it directly as a `.Git` dependency.

## Verification gate and upgrade hygiene

- Run every bump in a dedicated commit; bump Blood and PsychoScript separately when possible so regressions are straightforward to bisect.
- **Zero-diff tag/pin doc sync** (when `compare/$PIN...$TARGET` confirms zero changes under `blood/psychoscript/` and `LICENSE` and `package.lock` is unchanged): `check_repo.py`, `blood check .`, and `blood lint .` are sufficient.
- **Code/lockfile bump** (whenever `package.lock` or `vendor/psychoscript/` code changes): require the full gate before landing:
  - `blood check .`
  - `blood lint .` (`src/*.blood` stays at 0 warnings and 0 advice)
  - `blood test 'hippocompass.' --engine native` (covers [`src/psychoscript_tests.blood`](../../src/psychoscript_tests.blood) running unmodified `scripts/proof/init.js` + `card.js` and [`src/perf_tests.blood`](../../src/perf_tests.blood))
  - When upstream `vendor/psychoscript/src/` changes, also run targeted upstream tests inside `vendor/psychoscript/`: `blood test 'ps.' -k '<changed-feature>' --engine native`
  - `blood build --dev` and `blood build --release`
  - `python3 .agents/skills/repo-checks/scripts/check_repo.py --root . --notes --diff-check` (after updating docs)
- **Post-bump doc sync** (current-fact files only; do not edit immutable `.agents/notes/implemented/**` entries or historical artifacts, and skip `.agents/notes/` decision notes for routine version bumps unless architectural or contract changes are needed):
  - [`docs/guides/upstream-updates.md`](upstream-updates.md): pinned tag/commit, `blood <ver>`, `store vintage`, and `refs/tags/<tag>`.
  - [`README.md`](../../README.md): Requirements (`vX.Y.Z+`) and Credits dependency pins.
  - [`docs/guides/development.md`](development.md): `pkg/ui` version note in Linux GUI setup (on Blood bumps).
  - [`docs/history/changelog.md`](../history/changelog.md): factual entry with version/store vintage/commit, notable release changes, exact passing test count, and verification results.
