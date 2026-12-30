---
status: proposed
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

In `src/extensions.blood`, `ensure_github_extension` invokes synchronous `std.sys.Process.run` with a 15 s timeout directly on the main UI thread during `HostState.load` and `poll_watch_at` (200 ms cadence). A slow or unreachable GitHub repository stalls startup and frame input for up to 15 s (or up to 60 s across the 4-stage commit SHA fetch). Meanwhile, failures use a flat 30 s backoff with no explicit retry command and no live status surfaced in `scripts/extensions/extensions-manager/init.js`.

The user requested researching async extension fetching from OpenCode, LazyVim, and comparable editors, writing the research doc, proposing the design (pre-approved for immediate execution), and pushing each milestone. Allowed scope: host async GitHub fetch pipeline, studio-gated `config.extensionStatus()` + `extensions.retry`, shutdown abort hook, Extensions Manager UI status/retry display, tests, and synced docs.

## Decision

Research: [docs/references/async-extension-fetching-research.md](../../../../docs/references/async-extension-fetching-research.md). Builds on [2026-12-30-config-extensions.md](../../implemented/feature/2026-12-30-config-extensions.md).

Replace synchronous `std.sys.Process.run` cloning with a non-blocking OS subprocess state machine built on Blood's `std.sys.spawn_io` (`std.sys.IoChild`) inside `ConfigExtensionsPipeline`:

1. **Non-blocking subprocess lifecycle:** Spawn hardened non-interactive `git` (`core.symlinks=false`, `core.hooksPath=/dev/null`, `core.fsmonitor=false`, `submodule.recurse=false`, `protocol.allow=never`, `protocol.https.allow=always`, LFS disabled, `GIT_TERMINAL_PROMPT=0`, `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`) with `own_group: true`, `stdin: .Null`, `stdout: .Null`, `stderr: .Capture`. Poll `try_wait` and non-blocking `read_stderr_within(..., 0u64)` on `poll_watch_at`.
2. **Cache-first & working fallback:** Local extensions and already-ready cached GitHub extensions (`is_github_cache_ready`) mount immediately. Missing/fetching/failed GitHub extensions never block the UI, and an already-live unit remains mounted across transient failures.
3. **Snapshot clone optimization:** Use `--quiet --depth 1 --no-tags --single-branch` (plus optional `--branch`) for branches/tags/default, and a 4-stage `init` / `remote add` / `fetch --depth 1 --no-tags` / `checkout --detach FETCH_HEAD` sequence for 7–40 hex commit SHAs.
4. **Single-flight, bounded concurrency, and staging:** Deduplicate in-flight jobs by `cache_key = "${norm_repo}@${ref_name}"`, cap parallel clones at `MAX_CONCURRENT_GITHUB_FETCHES = 4`, stage into unique per-job `.tmp-<dir_name>-<job_id>` directories, verify `init.js`/`init.ts` + `.hippocompass-ready` before atomic rename, and sweep orphaned `.tmp-*` entries once per `cache_root`.
5. **Cancellation, timeout, and shutdown:** Abort running `IoChild` process groups via `IoChild.abort` and delete `tmp_dir` on disable, remove, per-stage 15 s timeout, and host exit (`src/main.blood`).
6. **Exponential backoff & manual retry:** Replace the flat 30 s backoff map with per-key `GithubFetchStatus` tracking exponential backoff (`10 s` -> `30 s` -> `60 s` -> `120 s` cap). Add studio-only `CMD_EXTENSIONS_RETRY` (`extensions.retry`, optional `id`) to clear backoff and re-queue immediately.
7. **Session-only reactive status:** Maintain in-memory `status_json` + `status_revision` (zero persistence in `state/workspace.json`, preserving the Day-0 blank invariant). Expose read-only `config.extensionStatus()` gated by `allow_studio` (returning `"{}"` in `WorkspaceApp`, `NodeVm`, and GitHub `ConfigExtension` VMs) and fire `config.changed` when status revisions change. Render live state and a `Retry` button per failed GitHub row in `scripts/extensions/extensions-manager/init.js`.

## Alternatives considered

- **`std.sys.Thread.spawn` wrapping synchronous `Process.run`:** Strongest case is reusing the existing synchronous `ensure_github_extension` body verbatim on a background thread. Rejected because it requires adding `.Threads` to `package.blood`, introduces `linear struct Thread<T>` + `Channel<T>` lifecycle plumbing, and leaves `Process.run` uninterruptible inside the worker thread during disable/remove/shutdown.
- **Partial clones (`--filter=blob:none`, as in `lazy.nvim`):** Strongest case is fast history-preserving clones when supporting `git log`, diffs, and branch switching. Rejected because Hippocompass caches immutable `(repo, ref)` snapshots with no git history operations; `--depth 1 --no-tags --single-branch` avoids extra lazy-blob round-trips.
- **Persisting fetch status inside `state/workspace.json`:** Strongest case is remembering failure counts across restarts. Rejected because transient network status is session state and persisting it would break the Day-0 blank workspace invariant and add unnecessary schema churn.

## Consequences

Benefits:
- Startup and UI frames remain responsive even with slow/offline GitHub repositories.
- Zero new capabilities in `package.blood` (reuses `.Process`, `.Fs`, `.Clock`, `.Env`).
- Immediate process-group termination on timeout, disable, remove, or app exit.
- Live fetch progress, failure diagnostics, and one-click retry inside Extensions Manager.

Costs / trade-offs:
- `ConfigExtensionsPipeline` holds a small non-blocking state machine (`fetch_jobs`, `fetch_states`, `status_json`, `status_revision`) and polls child exit/stderr on the 200 ms watch cadence instead of waking instantly on an epoll fd.
- 4-stage commit SHA fetches advance one stage per poll tick (up to ~600 ms overhead when cached locally, negligible relative to network latency).
- Unit tests cover state transitions, backoff, dedup, cancellation, orphan sweep, and real `std.sys.spawn_io` / `IoChild.abort` / stderr draining locally without hitting live GitHub over the network.
