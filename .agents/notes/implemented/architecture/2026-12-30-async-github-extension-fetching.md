---
status: implemented
category: architecture
topic: async non-blocking GitHub extension fetching
scope:
  - "src/extensions.blood"
  - "src/tools.blood"
  - "src/host.blood"
  - "src/script_bridge.blood"
  - "src/main.blood"
  - "scripts/extensions/extensions-manager/init.js"
decided: 2026-12-30
supersedes: []
---

# Async non-blocking GitHub extension fetching

## Problem

In `src/extensions.blood`, `ensure_github_extension` previously invoked synchronous `std.sys.Process.run` with a 15 s timeout directly on the main UI thread during `HostState.load` and `poll_watch_at` (200 ms cadence). A slow or unreachable GitHub repository stalled startup and frame input for up to 15 s (or up to 60 s across the 4-stage commit SHA fetch). Failures used a flat 30 s backoff with no explicit retry command and no live status surfaced in `scripts/extensions/extensions-manager/init.js`.

The user requested researching async extension fetching from OpenCode, LazyVim, and comparable editors, writing the research doc, proposing the design (pre-approved for immediate execution), and pushing each milestone.

## Decision

Research: [docs/references/async-extension-fetching-research.md](../../../../docs/references/async-extension-fetching-research.md). Builds on [2026-12-30-config-extensions.md](../../implemented/feature/2026-12-30-config-extensions.md).

Replaced synchronous `std.sys.Process.run` cloning with a split non-blocking OS subprocess design built on Blood's `std.sys.spawn_io` (`std.sys.IoChild`):

1. **Split `Discard` state vs. linear OS handles (`src/extensions.blood`, `src/main.blood`):** Because `std.sys.IoChild` holds an internal linear `guard` field in Blood v0.0.26, storing it inside `HostState` would break `Discard` across `ui.Scene.step_with` and `ui.app.Runner.next`. Mirroring `OpenCodeRuntime`, `ConfigExtensionsPipeline` stays strictly plain/`Discard` (holding `specs`, `pending_fetches`, `inflight_keys`, `active_tmp_dirs`, `fetch_states`, `status_json`, `status_revision`, `swept_cache_roots`), while a sibling 4-slot `pub linear struct GithubFetchRuntime` in `src/main.blood` owns the live `RunningGithubFetch` / `IoChild` handles with `defer fetch_rt.close()` and `fetch_rt.pump(mut state, host_clock_ms())`.
2. **Narrowed host capabilities:** Dropping synchronous `Process.run` from `config_extensions_load_or_reload` removed unused `std.sys.Process` from `HostState.load`, `HostState.poll_watch_at`, `HostState.poll_watch`, and `config_extensions_{add,toggle,remove,retry}`. Only `GithubFetchRuntime` demands `std.sys.Process`.
3. **Non-blocking hardened `git` lifecycle:** Spawns hardened non-interactive `git` (`core.symlinks=false`, `core.hooksPath=/dev/null`, `core.fsmonitor=false`, `submodule.recurse=false`, `protocol.allow=never`, `protocol.https.allow=always`, LFS disabled, `GIT_TERMINAL_PROMPT=0`, `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`) with `own_group: true`, `stdin: .Null`, `stdout: .Null`, `stderr: .Capture`. Polls `try_wait` and non-blocking `read_stderr_within(..., 0u64)` (sanitized, capped at 512 bytes) on each pump tick.
4. **Cache-first & working fallback:** Local extensions and ready cached GitHub extensions (`is_github_cache_ready`) mount immediately. Missing/fetching/failed GitHub extensions never block the UI, and an already-live unit remains mounted across transient failures.
5. **Snapshot clone optimization:** Uses `--quiet --depth 1 --no-tags --single-branch` (plus optional `--branch`) for branches/tags/default, and a 4-stage `init` / `remote add` / `fetch --depth 1 --no-tags` / `checkout --detach FETCH_HEAD` sequence for 7–40 hex commit SHAs.
6. **Single-flight, bounded concurrency, and staging:** Deduplicates jobs by `cache_key = "${norm_repo}@${ref_name}"`, caps parallel clones at `MAX_CONCURRENT_GITHUB_FETCHES = 4`, stages into unique per-job `.tmp-<dir_name>-<job_id>` directories, verifies `init.js`/`init.ts` + `.hippocompass-ready` before atomic rename, and sweeps orphaned `.tmp-*` entries once per `cache_root`.
7. **Cancellation, timeout, and shutdown:** Aborts running `IoChild` process groups via `IoChild.abort` and deletes `tmp_dir` on disable, remove, per-stage 15 s timeout, and host exit (`GithubFetchRuntime.close`).
8. **Exponential backoff & manual retry:** Tracks per-key `GithubFetchStatus` with exponential backoff (`10 s` -> `30 s` -> `60 s` -> `120 s` cap). Added studio-only `CMD_EXTENSIONS_RETRY` (`extensions.retry`, optional `id`) in `src/tools.blood`/`src/host.blood` to clear backoff and re-queue immediately.
9. **Session-only reactive status & UI:** Maintains in-memory `status_json` + `status_revision` (zero persistence in `state/workspace.json`, preserving the Day-0 blank invariant). Exposed read-only `config.extensionStatus()` in `src/script_bridge.blood` gated by `allow_studio` (returning `"{}"` in `WorkspaceApp`, `NodeVm`, and GitHub `ConfigExtension` VMs) and fired `config.changed` when status revisions change. Updated `scripts/extensions/extensions-manager/init.js` to render live status (`disabled`, `ready`, `queued…`, `fetching (<stage>)…`, `failed: <err>`) and a per-row `Retry` button (`ext.retry.<id>`).

## Alternatives considered

- **Storing `Option<std.sys.IoChild>` directly inside `ConfigExtensionsPipeline`:** Strongest case is keeping all fetch state in one struct without a sibling runtime. Rejected after `blood check .` confirmed `IoChild`'s linear `guard` field makes `HostState` linear and breaks `Discard` on `ui.Scene.step_with` and `ui.app.Runner.next`.
- **`std.sys.Thread.spawn` wrapping synchronous `Process.run`:** Strongest case is reusing the synchronous clone function verbatim on a worker thread. Rejected because it requires adding `.Threads` to `package.blood`, adds `linear struct Thread<T>` + `Channel<T>` plumbing, and leaves `Process.run` uninterruptible on disable/remove/shutdown.
- **Partial clones (`--filter=blob:none`, as in `lazy.nvim`):** Strongest case is fast history-preserving clones for `git log`/diffs/branch switching. Rejected because Hippocompass caches immutable `(repo, ref)` snapshots; `--depth 1 --no-tags --single-branch` avoids extra lazy-blob round-trips.
- **Persisting fetch status inside `state/workspace.json`:** Strongest case is remembering failure counts across restarts. Rejected because transient network status is session state and persisting it would violate the Day-0 blank workspace invariant.

## Consequences

Benefits:
- Startup and UI frames remain responsive even with slow or offline GitHub repositories.
- Zero new capabilities in `package.blood` (reuses `.Process`, `.Fs`, `.Clock`, `.Env`) and narrower `needs` rows on `HostState.{load,poll_watch_at,poll_watch}`.
- Immediate process-group termination on timeout, disable, remove, or app exit.
- Live fetch progress, failure diagnostics, and one-click retry inside Extensions Manager.

Costs / trade-offs:
- Splits fetch coordination between plain `ConfigExtensionsPipeline` and 4-slot linear `GithubFetchRuntime` in `src/main.blood`, polling child exit/stderr on the 200 ms cadence rather than waking on an epoll fd.
- 4-stage commit SHA fetches advance one stage per pump tick.
- `ConfigExtensionsPipeline.record_fetch_failure` is `pub` to allow direct failure-state seeding in `src/psychoscript_tests.blood`.

Verification:
- `7947d47` (research doc) and `d9bb1cf` (proposal note): `check_repo.py --root . --notes --verbose` passed.
- `61d7ecd` (core async fetcher): `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`), `blood test 'hippocompass.' --engine native` (`165/165` passed, including real `std.sys.spawn_io` / `IoChild.abort` / stderr drain / atomic staging / `GithubFetchRuntime.close`).
- Milestone 4 (UI + integration test + docs + note flip): `node --check scripts/extensions/extensions-manager/init.js` passed, `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`, only the 4 pre-existing `vendor/psychoscript/` `advice` items), `blood test 'hippocompass.' --engine native` (`166/166` passed, including `extensions-manager` failed status + `ext.retry.<id>` + retry dispatch).
