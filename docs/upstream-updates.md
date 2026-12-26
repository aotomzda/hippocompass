# Upstream updates

Guide for checking, upgrading, and verifying the two fast-moving upstream dependencies on the `blood` branch: [Blood](https://github.com/anomalyco/blood) and [PsychoScript](https://github.com/anomalyco/psychoscript).

## Current upstream pins

- **Blood (`anomalyco/blood`):** compiler `v0.0.23` (`blood 0.0.23`, `#304e45c1`, store vintage `#ce5d0f30`). In [`package.blood`](../package.blood), `ui`, `ui.app`, and `ui.tokens` (along with their transitive `ui.*`/`abi` workspace siblings in [`package.lock`](../package.lock)) are pinned via `.Git` to commit `5e1ab940b1607077914d928e74143f8160cd11f0` (43 commits past `v0.0.23`) for cross-host mouse button identity on `EV_DOWN`/`EV_UP` (`#299`, macOS/Wayland/X11/Windows). `regex` in [`vendor/psychoscript/package.blood`](../vendor/psychoscript/package.blood) remains on `source: .Blood` (`refs/tags/v0.0.23`). Revert `ui`, `ui.app`, and `ui.tokens` back to `source: .Blood` once `v0.0.24` ships.
- **PsychoScript (`anomalyco/psychoscript`):** `vendor/psychoscript/` is vendored from `blood/psychoscript` plus `LICENSE` at commit `a3de80e8f9aaf2bb175ae9dda288ba17108228ab` (MIT, `caps: []`, zero FFI) and wired into the root [`workspace.blood`](../workspace.blood) (`members: [".", "vendor/psychoscript"]`).

## Checking for updates

These read-only commands work without `gh` authentication:

```bash
# Blood tagged releases and recent main commits
git ls-remote --tags --refs https://github.com/anomalyco/blood.git | awk '{print $2 "\t" $1}' | sort -V | tail -n 10
curl -s https://api.github.com/repos/anomalyco/blood/releases/latest \
  | python3 -c "import sys,json; r=json.load(sys.stdin); print(r.get('tag_name'), r.get('published_at'), r.get('html_url'))"
curl -s 'https://api.github.com/repos/anomalyco/blood/commits?per_page=5' \
  | python3 -c "import sys,json; d=json.load(sys.stdin); print('\n'.join(f\"{c['sha'][:8]} {c['commit']['committer']['date']} {c['commit']['message'].splitlines()[0]}\" for c in d))"

# PsychoScript HEAD and recent blood/psychoscript commits
git ls-remote https://github.com/anomalyco/psychoscript.git HEAD
curl -s 'https://api.github.com/repos/anomalyco/psychoscript/commits?path=blood/psychoscript&per_page=10' \
  | python3 -c "import sys,json; d=json.load(sys.stdin); print('\n'.join(f\"{c['sha'][:8]} {c['commit']['committer']['date']} {c['commit']['message'].splitlines()[0]}\" for c in d))"
```

## Upgrading Blood (compiler and `.Blood` packages)

All `.Blood` dependencies (`ui`, `ui.app`, `ui.tokens`, and `regex`) resolve together in [`package.lock`](../package.lock) against the installed Blood release tag.

1. Upgrade the `blood` toolchain to the target release tag.
2. Refresh the lockfile and verify from the repo root:

   ```bash
   blood pkg lock
   blood check .
   blood lint .
   blood test 'hippocompass.' --engine native
   blood build --dev
   blood build --release
   ```

3. Keep the upgrade in its own commit (separate from feature work and, when possible, separate from PsychoScript bumps).
4. Watch for version skew: upstream [`vendor/psychoscript/deps.sh`](../vendor/psychoscript/deps.sh) can pin an older Blood release (for example `v0.0.19` while this repo locks `v0.0.23`). If a new Blood release breaks `vendor/psychoscript/`, either bump PsychoScript in tandem or stay on the previous Blood release until upstream catches up.

## Upgrading vendored `vendor/psychoscript/`

Hippocompass vendors `blood/psychoscript` in-repo because upstream `blood/psychoscript/package.blood` declares `regex` without a root `workspace.blood`, which `blood pkg lock` cannot consume directly as a `.Git` dependency.

1. Replace `vendor/psychoscript/` with upstream `blood/psychoscript/` plus `LICENSE` from the target `anomalyco/psychoscript` commit.
2. Re-apply the two minimal local patches:
   - [`vendor/psychoscript/package.blood`](../vendor/psychoscript/package.blood): set `Dep { name: "regex", source: .Blood, caps: [] }`.
   - [`vendor/psychoscript/src/runtime.blood`](../vendor/psychoscript/src/runtime.blood):
     - Add `priv use_blood_host: bool = false` to `pub struct Runtime`.
     - Add `pub fn rt_enable_blood_host(mut rt: Runtime)` and `pub fn rt_register_blood_fn(mut rt: Runtime, name: str)`.
     - Propagate `vm.use_blood_host = rt.use_blood_host` in `rt_boot_vm`.
3. Keep all Hippocompass host and bridge logic outside `vendor/psychoscript/` (in `src/script_bridge.blood`, `src/content.blood`, `src/node_runtime.blood`, and `src/input_hooks.blood`).
4. Run the verification gate below.

### Upstream lint baseline

Because [`workspace.blood`](../workspace.blood) includes both `.` and `vendor/psychoscript`, `blood lint .` checks the vendored crate as well. `src/*.blood` currently has **0 warnings and 0 advice**; `vendor/psychoscript/` carries 4 upstream `advice` items left untouched to minimize the local diff:

- [`vendor/psychoscript/src/runtime.blood`](../vendor/psychoscript/src/runtime.blood) (`rt_boot_vm`, line 565): 2× `advice lint[needless_clone]` on `rt.host_fns.clone()` and `rt.host_nss.clone()`.
- [`vendor/psychoscript/src/vm.blood`](../vendor/psychoscript/src/vm.blood) (`priv struct Frame`, line 110): `advice lint[large_copy_struct]` (72 bytes).
- [`vendor/psychoscript/src/vm.blood`](../vendor/psychoscript/src/vm.blood) (`priv struct TvCache`, line 8446): `advice lint[large_copy_struct]` (88 bytes).

### Condition for retiring `vendor/psychoscript/`

`vendor/psychoscript/` and the extra workspace member in [`workspace.blood`](../workspace.blood) can be removed once upstream `anomalyco/psychoscript` both:

1. Exposes pure-Blood `ps.Host` registration on `Runtime` (replacing `rt_enable_blood_host` and `rt_register_blood_fn`).
2. Structures `blood/psychoscript` so `blood pkg lock` can fetch and lock it directly as a `.Git` dependency.

## Verification gate and upgrade hygiene

- Run every bump in a dedicated commit; bump Blood and PsychoScript separately when possible so regressions are straightforward to bisect.
- Require the full check, lint, native test suite, and both builds before landing a bump:
  - `blood check .`
  - `blood lint .` (`src/*.blood` stays at 0 warnings and 0 advice)
  - `blood test 'hippocompass.' --engine native` (currently 26 tests, including [`src/psychoscript_tests.blood`](../src/psychoscript_tests.blood) running unmodified `scripts/proof/init.js` + `card.js` and [`src/perf_tests.blood`](../src/perf_tests.blood))
  - `blood build --dev` and `blood build --release`
- After landing a bump, update the pinned refs in this document and add an entry to [Changelog](changelog.md).
