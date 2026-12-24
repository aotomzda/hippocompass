---
status: implemented
category: process
topic: bounded Cargo build resources
scope:
  - "Cargo.toml"
  - ".cargo/config.toml"
decided: 2026-12-24
supersedes: []
superseded_by: []
---

# Bounded Cargo build resources

## Problem

The user reported that working on the Rune host app makes the whole system laggy and unusable; for this request, "Rune app" means building and testing Hippocompass. The literal request is to stop Cargo builds/tests from starving the system. Allowed scope is repository build configuration only: cap default Cargo jobs and reduce dev/test debuginfo and link cost. Source behavior, dependency pins/features, linker configuration, and system-level settings (Btrfs, swap, target location) are out of scope.

Read-only measurements during an active plain `cargo test -p hippocompass-host` at decision time:

- The host has 32 logical CPUs (16 physical cores), 128 GB RAM, 8 GB zram swap (0 used, swappiness 1), and Btrfs `compress=zstd:1`; ~529 GiB was free on `target`, so disk-full was not a factor.
- No `.cargo/config.toml` or `[profile.*]` overrides existed, so Cargo used its default 32-job limit. The active build ran all 11 integration-test links concurrently: 11 `rustc --test -C debuginfo=2` processes and 11 `ld.lld` processes, each lld with 17 threads (~187 linker threads total) and ~2.6–4.2 GB RSS (~30–35 GB combined).
- Load average was ~172–180; I/O PSI reached ~80–88% `some avg10` while memory PSI was ~0, swap stayed unused, and `oom_kill` was 0. The lag came from CPU, thread, and I/O contention and linker memory pressure, not swap/OOM on this host; smaller-RAM machines would be at risk of thrashing.
- The linked host binary was 989,684,880 bytes (~944 MiB), its rlib was 311,213,624 bytes (~297 MiB), and the lockfile contained 172 packages, all under full debuginfo. `ld.lld` was already the active linker via GCC/Rust defaults; mold is not installed.
- Rune's own workspace at the pinned revision configures `debug = "line-tables-only"`, `split-debuginfo = "unpacked"`, and `debug = false` for non-workspace dependencies to keep rustc/rust-lld memory and target disk usage lower. Downstream workspaces do not inherit dependency profiles, so Hippocompass never received those settings.
- `scripts/dev/fast-content-check.py` already runs the prebuilt host without invoking Cargo; the full Cargo gate remains separate. This decision respects the [isolated prebuilt-host harness](../../implemented/testing/2026-12-22-isolated-prebuilt-headless-harness.md) and the [Rune lockstep pin](../../implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md); no existing note conflicts.

## Decision

Repository build configuration consists of:

- `.cargo/config.toml`:

  ```toml
  [build]
  jobs = 4
  ```

  This caps default parallel Cargo jobs at 4; `--jobs` and `CARGO_BUILD_JOBS` remain explicit per-invocation overrides.
- Root `Cargo.toml`:

  ```toml
  [profile.dev]
  debug = "line-tables-only"
  split-debuginfo = "unpacked"

  [profile.dev.package."*"]
  debug = false
  ```

  Cargo's built-in `test` profile inherits `dev`, and dependency crates are built with the `dev` profile during `cargo test`, so no separate `[profile.test]` block is needed. Workspace crates (the host library, binary, and integration tests) keep line-table debuginfo; non-workspace dependencies such as Rune get no debuginfo. `incremental` remains at its dev default (`true`), and no `opt-level`, `strip`, linker, lockfile, Rune pin/feature, or source changes are included.

## Alternatives considered

- **Keep repo defaults and rely on manual `CARGO_BUILD_JOBS`/`-j` or targeted `--test` runs only** — strongest case: no repo-wide slowdown and callers retain maximum parallelism. Rejected because plain `cargo test`/`cargo run` invocations from sessions, scripts, and the dev launcher otherwise repeat the observed 11-linker storm; the default needs to be safe.
- **Cap jobs at 2 instead of 4** — strongest case: strongest responsiveness, with at most two concurrent lld processes. Rejected for the default because cold builds of the 172-package Rune dependency graph would take noticeably longer; 4 balances build progress and system responsiveness, while callers can still use `-j 2` when needed.
- **Set `debug = 0` for dev/test** — strongest case: smallest artifacts and fastest links. Rejected because it removes file/line information from host backtraces; `line-tables-only` preserves line-level backtraces while stripping variable/type detail, and dependency crates still drop debuginfo entirely.
- **Apply settings under `[profile.test]` only** — strongest case: keeps full debuginfo for `cargo build`/`cargo run`. Rejected because those commands also link the ~944 MiB host binary, the dev launcher uses `cargo run`, and dependencies are already governed by the dev profile during tests.
- **Disable incremental compilation** — strongest case: lower incremental-cache disk writes and target-dir size. Rejected because local rebuild iteration would slow; incremental stays enabled and the debuginfo reduction addresses the main link/write cost.
- **Change linker configuration** — strongest case: faster or lower-memory linkers. Rejected because `ld.lld` is already active and mold is not installed; no linker config change is needed for the current bottleneck.
- **System-level Btrfs compression or target-dir relocation** — strongest case: directly reduces compressed-write I/O on the target filesystem. Rejected for this repo-only decision so the change remains portable and repository-scoped; revisit separately if lag persists after this configuration.
- **Trim Rune features or add test-profile `opt-level` changes** — strongest case: smaller dependency graph or faster test execution. Rejected for now because Rune's runtime/tooling/windowing feature requirements need a separate contract audit, dependency pins must remain in lockstep, and optimization changes are not justified for the lag problem.

## Consequences

- **Benefits:** at most four Cargo jobs link/compile at once instead of up to 11 linkers, reducing lld thread oversubscription (~187 threads toward ~68 or fewer) and CPU/I/O contention so the desktop stays responsive. Dropping dependency debuginfo and limiting workspace debuginfo to line tables sharply reduces link inputs, binary size, lld RSS, and target writes; incremental rebuild speed is retained. The settings cover `cargo build`, `cargo run`, and `cargo test` without changing runtime behavior.
- **Costs/trade-offs:** cold builds, especially first-time Rune dependency compilation, are slower with four jobs; `-j`/`CARGO_BUILD_JOBS` can raise or lower it for a specific run. Host/debug backtraces keep file/line information but lose variable/type detail, and backtraces inside stripped Rune dependencies lose debuginfo. `split-debuginfo = "unpacked"` moves host debug info out of the final binary into side artifacts rather than eliminating it, so target layout gains split-debuginfo files even though total debug volume drops.
- **Unchanged:** `Cargo.lock`, the Rune dependency pin/features, source and runtime behavior, durable config/state, the fast prebuilt-host harness, and system/Btrfs settings.
- **Verification and remaining measurement:** authoritative `cargo test -p hippocompass-host` passes all 122 tests across 13 test binaries under the bounded profile. Executor proof observed `build.jobs = 4`, at most four concurrent `rustc` and three `ld.lld` processes, `cargo metadata` exit 0, and a ~213 MiB host binary. No controlled before/after benchmark has been run yet; post-integration build/link timing, target size, link RSS, load, and I/O PSI remain to be measured before claiming quantitative gains.
