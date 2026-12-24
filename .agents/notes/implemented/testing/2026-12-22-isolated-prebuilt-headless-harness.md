---
status: implemented
category: testing
topic: isolated prebuilt-host fast headless harness
scope:
  - "scripts/dev/fast-content-check.py"
  - "scripts/proof/**"
  - "README.md"
  - "docs/roadmap.md"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# Isolated prebuilt-host fast headless harness

## Problem

Manual headless checks that rebuild through Cargo are slow compared with Rune's headless replay/tree/snapshot runs, and running scenarios against repository or user config/state/proof content can contaminate results. The repository needs a repeatable fast verification tier for content, native input, host UI, node/tool, and hook behavior while keeping the full Rust build/test gate separate. The historical wheel-zoom audit recorded this contrast: headless Rune checks took about 6-7s while full Cargo jobs took about 68-147s, and it proposed supporting a prebuilt-host headless fast path.

## Decision

`scripts/dev/fast-content-check.py` is a stdlib-only Python 3 harness that runs the already-built `hippocompass-host` binary through Rune's headless tooling against fresh per-scenario temporary workspaces rather than invoking Cargo or modifying repository/user files. Each scenario copies proof content and uses temporary config/state (and a temporary hooks root via `HIPPOCOMPASS_HOOKS` for hook scenarios), clearing inherited tool/hooks env; the prebuilt binary is resolved from `HIPPOCOMPASS_HOST_BIN`, `$CARGO_TARGET_DIR/debug/hippocompass-host`, or `<repo-root>/target/debug/hippocompass-host` (custom target triples use `HIPPOCOMPASS_HOST_BIN`). It supports `--list` without a binary and positional scenario selection.

The 15 scenarios are `baseline`, `press`, `config-reload`, `source-reload`, `native-wheel-zoom`, `native-wheel-cancel`, `native-middle-drag-pan`, `node-controller`, `scripted-tool`, `hold-left-menu`, `hook-pass-through`, `hook-handles`, `hook-stateful`, `hook-error-consumes`, and `hook-reload`. They cover proof baseline/press/config/source reload; native wheel zoom/cancellation and mouse middle-button pan with persisted state; the host hold-left menu with press suppression; `@app/nodes` controller commands and a consuming scripted tool; and hook pass-through, handling, state, error consumption, and live source reload. The harness never invokes Cargo or builds Rust; full build/test verification remains separate. See [README: fast checks](../../../../README.md#fast-content-native-input-host-menu-nodetool-and-hook-checks-prebuilt-host).

## Alternatives considered

- **Run checks through `cargo run`/`cargo test` on every verification pass** — strongest case: standard CLI and full Rust suite in one workflow. Not used for this fast tier: the harness explicitly targets the prebuilt binary without invoking Cargo, and the historical audit measured headless checks around 6-7s versus about 68-147s full Cargo jobs.
- **Use a shared repository workspace with default config/state/hooks** — strongest case: simpler setup with no per-scenario copying. Not used: the harness specifies fresh temporary workspaces with isolated config/state/hooks (and cleared inherited tool/hooks env) so scenarios never touch repository or user state.

## Consequences

- **Benefit:** fast, repeatable headless coverage of content, native input, host menu, node/tool, and hook behavior against the real prebuilt host without Cargo rebuilds or repository/user-state contamination; `--list` and scenario filtering support targeted runs.
- **Cost / trade-off:** scenarios require a prebuilt host binary (with explicit `HIPPOCOMPASS_HOST_BIN` for non-default target triples), the Python harness duplicates some setup/scenario fixtures and must be updated as behavior changes, and it is an additional verification tier alongside the in-process Rust suite rather than a replacement for the full build/test gate.
- **Evidence:** commits `6420458`, `dc5adb1`, `c15f753`, `4503784`, `2311af3`, and `37ab60b`; `scripts/dev/fast-content-check.py`; `README.md` fast checks section; historical [wheel zoom fix audit](../../../../docs/reports/wheel-zoom-fix-audit.html).
