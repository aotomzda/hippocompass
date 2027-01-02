---
status: implemented
category: process
topic: blood v0.0.30 and psychoscript main upgrade
scope:
  - "package.lock"
  - "vendor/psychoscript/**"
  - "README.md"
  - "docs/guides/upstream-updates.md"
  - "docs/guides/development.md"
  - "docs/history/changelog.md"
decided: 2027-01-02
supersedes: []
---

# Upgrade Blood to `v0.0.30` and vendored PsychoScript to `main`

## Problem

Hippocompass on `blood` was pinned to Blood `v0.0.26` (`#9278c48e`, store vintage `#33f2e756`, commit `5e39bf1df33b6f948a10ad29dc8060682bf0233d`) and vendored PsychoScript `v0.22.0` (`aebf7d674d4c1467d543d125d1b00e3827797ac8`). Upstream Blood moved to `v0.0.30` (`c28f09053cb2fdabfd3bd6ee6aa8222ad3614309`), and upstream PsychoScript shipped `v0.23.0` (`f82621369f69db0b1a26f044402d7e90064b77fc`) plus six Blood VM bug fixes on `main` (`1a770354ec1c767c6d02c56470c154ce85a89fe9`).

The user requested upgrading both dependencies, tracking PsychoScript directly at `main` rather than a tagged release, recording a proposal note, landing verified commits, and pushing to `origin blood` without waiting for further approval.

## Decision

Landed the upgrade as two separate verified commits on `blood`, matching [docs/guides/upstream-updates.md](../../../../docs/guides/upstream-updates.md):

1. **Blood `v0.0.26 -> v0.0.30` (commit `66bf145`):**
   - Installed Blood `0.0.30` (`#b47e811c`, store vintage `#0a10e4f8`) as the default toolchain.
   - Ran `blood pkg update` to update all 14 locked deps in `package.lock` to commit `c28f09053cb2fdabfd3bd6ee6aa8222ad3614309` (`refs/tags/v0.0.30` for direct deps).
   - Previewed `blood rewrite --to 0.0.30 --from 0.0.26` (`0 files would change, 4 notes` for `regex.PcreOptions.script_extensions` default `true` in `vendor/psychoscript/`).
   - Rebuilt the local store cache (`blood load .`) after backing up the incompatible `0.0.26` `k2` store (`DiskFault.Corrupt` across `v0.0.29`'s `store_v2` format bump).
   - Verified `pkg/ui` `v0.0.30` Linux shells (`wayland_linux.c`, `x11_linux.c`) still drop horizontal scroll.
   - Required zero `src/*.blood` edits. Synced `README.md`, `docs/guides/upstream-updates.md`, `docs/guides/development.md`, and `docs/history/changelog.md`.
2. **Vendored PsychoScript `v0.22.0 -> main` (`1a770354ec1c767c6d02c56470c154ce85a89fe9`):**
   - Synced `blood/psychoscript/` and `LICENSE` from upstream `main` into `vendor/psychoscript/` (pulling in `v0.23.0` persistent REPL sessions, bounded snapshots, exported diagnostic kinds, per-turn full-heap mark removal and dead closure cell reclamation `#572`, `runId`/concurrency guard `#573`, and parse-error code frame fix `#421`, plus six post-`v0.23.0` `fix(blood):` commits `#574`–`#581` for GC rooting, `max_heap_bytes` accounting, and PSB1 `global_obj` own-property preservation).
   - Re-applied only the two documented minimal local patches: `source: .Blood` on `regex` in `vendor/psychoscript/package.blood`, and `use_blood_host` / `rt_enable_blood_host` / `rt_register_blood_fn` (plus `vm.use_blood_host = rt.use_blood_host` in `rt_boot_vm`) in `vendor/psychoscript/src/runtime.blood`.
   - Synced `README.md`, `docs/guides/upstream-updates.md` (5-item upstream lint baseline with updated line numbers), and `docs/history/changelog.md`, and promoted this note to `implemented/`.

## Alternatives considered

- **Stay on Blood `v0.0.26` and PsychoScript `v0.22.0`:** avoids upgrade churn, but misses Blood's scoped workspace builds/tests, `CACHE_FORMAT` 52 / `blood.sig.v18` updates, `ui` fixes, PsychoScript `v0.23.0`'s per-turn full-heap mark fix (#572) and dead closure cell reclamation, and the six post-`v0.23.0` GC rooting, `max_heap_bytes`, and PSB1 snapshot fixes. Rejected because the user requested upgrading.
- **Pin PsychoScript to tagged `v0.23.0` instead of `main`:** provides a cleaner semantic-version release pin, but omits the six post-`v0.23.0` `fix(blood):` commits (#574–#581). Rejected because the user explicitly chose `main`.
- **Upgrade Blood to `main` instead of released `v0.0.30`:** picks up unreleased compiler commits, but adds churn without a SHA-256-verified release archive, stable store vintage, or `api-diff.txt` / `UPGRADE.md`. Rejected in favor of the latest released tag `v0.0.30`.

## Consequences

- **Benefits:**
  - Blood `v0.0.30` builds, checks, lints, and passes all tests with zero `src/*.blood` changes.
  - PsychoScript `main` (`1a770354`) adds GC efficiency improvements, bounded snapshots, persistent REPL sessions, and stronger `max_heap_bytes`/GC rooting guarantees while keeping both local patches minimal.
  - Separate commits keep Blood and PsychoScript bisectable.
- **Costs and trade-offs:**
  - PsychoScript tracks an untagged `main` commit until a `v0.23.1+` tag supersedes it.
  - `vendor/psychoscript/` remains required because upstream `package.blood` still omits `source: .Blood` and `runtime.blood` still lacks pure-Blood `ps.Host` registration.
  - Upstream `blood lint .` baseline under `vendor/psychoscript/` grew from 4 to 5 `advice` items (new `bool_param_flag` in `vendor/psychoscript/src/compiler/compiled.blood:31`, plus `runtime.blood:605` ×2, `vm.blood:110`, and `vm.blood:8766`); `src/*.blood` remains at 0 warnings and 0 advice.
  - Local `0.0.26` compiler store (`k2`) was incompatible with `0.0.30` and had to be rebuilt via `blood load .`.
- **Verification:**
  - **Commit 1 (Blood `v0.0.30`):** `blood load .` (`ok: load`), `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; 5 upstream `advice` items in `vendor/psychoscript/`), `blood test 'hippocompass.' --engine native` (`140/140`), `blood build --dev`, `blood build --release`, `check_repo.py --root . --notes --diff-check` (`OK`).
  - **Commit 2 (PsychoScript `main` `1a770354`):** `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; 5 upstream `advice` items in `vendor/psychoscript/`), `blood test 'hippocompass.' --engine native` (`140/140`), `blood test 'ps.' -k 'repl:' --engine native` (`12/12`), `blood test 'ps.' -k 'runtime:' --engine native` (`30/30`), `blood build --dev`, `blood build --release`.
