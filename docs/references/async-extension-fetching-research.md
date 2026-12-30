# Async extension fetching research

Research gathered 2026-12-30 across OpenCode (`anomalyco/opencode`), LazyVim / `lazy.nvim`, Zed (`ExtensionStore` / GPUI), VS Code (Extension Gallery / Shared Process), and Neovim 0.12 `vim.pack` (`mini.deps` / `paq-nvim`) to guide moving Hippocompass's GitHub config-extension fetcher off synchronous `std.sys.Process.run`.

Related docs:
- [OpenCode plugin system](opencode-plugin-system.md) — config surface, package spec kinds, cache layout, and load order.
- [OpenCode Reloaded](opencode-reloaded.md) — composable hot-reload state transitions.
- [Extension development guide](../guides/extensions.md) — authoring, caching, and troubleshooting extensions.

## 1. OpenCode (`anomalyco/opencode`)

- **Cache-first startup:** Local plugins and already-cached package plugins load immediately at startup so the UI/server never blocks on the network.
- **Background fetching:** Missing packages and unpinned dependencies install asynchronously in the background (via Bun in the TS carrier) into spec-hashed cache directories (`<cache>/npm/<cache-key>/` or `git-<slug>-<sha256-prefix>`).
- **Pinned vs. unpinned updates:** Unpinned npm/Git specs are checked for updates on a 24-hour cadence; exact pinned versions/commits are skipped.
- **Stale/working fallback:** When a newly fetched or updated version fails to load, the previously running working version stays active instead of crashing or unmounting the user's session.
- **Hot reload without restart:** Config, MCP servers, and plugins reconcile reactively once ready.

## 2. LazyVim / `lazy.nvim`

- **Non-blocking OS subprocesses (`lua/lazy/manage/process.lua`):** Never invokes synchronous shell commands (`vim.fn.system`). Spawns `git` through Neovim's libuv layer (`vim.uv.spawn`) with piped `stdout`/`stderr`, streaming output lines back to the UI while the main loop stays responsive.
- **Task runner state machine (`lua/lazy/manage/runner.lua`, `task.lua`):** Models installs/updates/builds as discrete tasks moving through `pending` -> `running` -> `done` / `error`. The runner drains the queue on completion callbacks without blocking frames.
- **Bounded concurrency & throttling:** Caps parallel `git` subprocesses via `concurrency` (preventing descriptor exhaustion, CPU/disk thrashing, and GitHub rate limits) and optionally rate-limits network operations via `git.throttle` (`rate` ops per `duration` ms).
- **Timeouts, termination, and non-interactive env:** Configures per-process `git.timeout` (default 120 s) to kill hung subprocesses cleanly, and relies on `GIT_TERMINAL_PROMPT=0` so auth errors fail fast instead of hanging waiting for stdin.
- **Partial clone vs. shallow clone trade-off:** `lazy.nvim` uses `--filter=blob:none` partial clones because plugin managers keep full commit history for `:Lazy log`, diffing, and branch switching/rollback. By contrast, Hippocompass treats cached `(repo, ref)` directories as immutable single-snapshot bundles with no `git log` or in-place updates; `--depth 1 --no-tags --single-branch` avoids extra lazy-blob round-trips while keeping clone size minimal.
- **Atomic lockfile (`lazy-lock.json`):** Reads once into memory, reconciles specs against pinned commits, and writes atomically on update/restore.

## 3. Zed (`ExtensionStore` / GPUI `BackgroundExecutor`)

- **Git-backed extensions & off-thread work:** Extensions are Git repositories/archives fetched and prepared off the UI thread on GPUI's `BackgroundExecutor`, keeping the 120 Hz frame loop unblocked.
- **Explicit status state machine:** Tracks per-extension lifecycle (`Not Installed` -> `Queued` -> `Downloading` -> `Installing` -> `Installed` / `Failed`) inside `ExtensionStore` and emits `cx.notify()` on transitions so UI views re-render reactively.
- **Atomic staging:** Extracts/prepares extension contents in staging storage, validates the manifest (`extension.toml`), and swaps into `installed/` only after validation succeeds.

## 4. VS Code (Extension Gallery / Shared Process)

- **Cooperative cancellation (`CancellationToken`):** Passes cancellation down into active downloads and extractions so closing a view, disabling, or removing an extension aborts in-flight work before mutating disk.
- **Isolated staging (`.vsctmp`) & atomic rename:** Never downloads or unpacks directly into the final extension directory; prepares an isolated staging path and renames into place once complete.
- **Orphan / `.obsolete` cleanup:** Interrupted updates leave staging leftovers or locked old directories; VS Code tracks them and sweeps stale directories on restart/reconcile so half-written extensions never shadow valid installs.

## 5. Neovim 0.12 `vim.pack` (`mini.deps` / `paq-nvim`)

- **Thin core wrapper over system `git`:** Reuses the OS `git` binary with asynchronous job control instead of building a background daemon or custom network stack.
- **Declarative specs & lockfile:** Keeps configuration small and explicit (`src`, `version`/`ref`), persisting resolved commits in `nvim-pack-lock.json` (evolving from `mini.deps` snapshots and `paq-nvim`'s minimal async job queue).

## 6. Cross-system comparison

| Mechanism | OpenCode | `lazy.nvim` | Zed | VS Code | `vim.pack` |
| --- | --- | --- | --- | --- | --- |
| Non-blocking I/O | Async Bun background install | `vim.uv.spawn` subprocess + pipes | GPUI `BackgroundExecutor` | Async Shared Process | Core async job control |
| Startup behavior | Mount cached/local immediately | Load installed; queue missing | Render UI; fetch in background | Immediate UI; async gallery | Declarative spec + async jobs |
| Concurrency control | Deduplicated by cache key | `concurrency` cap + `git.throttle` | Executor pool | Queue per operation | Async job batching |
| Timeout / cancel | Fallback to active version | `git.timeout` + process kill | Error transition + retry | `CancellationToken` abort | Process exit handling |
| Staging / atomicity | Generation dirs under cache | Repo dir + lockfile atomic write | Staging + manifest check + swap | `.vsctmp` + rename + `.obsolete` | Temp/git checkout + lockfile |
| Clone strategy | Cache-keyed git/npm | `--filter=blob:none` (keeps history) | Archive / git download | VSIX tarball extract | System `git` clone/checkout |
| Failure fallback | Previous version stays live | Error state in `:Lazy` UI | `Failed` status + retry | Discard staging, keep old | Keep prior checkout |

## 7. Mapping to Hippocompass and Blood v0.0.26

### Current state (baseline before async change)
- `src/extensions.blood` calls synchronous `std.sys.Process.run(cmd)` with a 15 s timeout inside `ensure_github_extension`, which runs on the main UI thread during `HostState.load` and `poll_watch_at` (200 ms cadence).
- A single slow/unreachable GitHub repo stalls startup and UI input for up to 15 s (or up to 60 s for a 4-step commit SHA fetch).
- Transient failures already keep an already-live unit running and use a flat 30 s backoff, and successful clones already verify `.hippocompass-ready` + `init.js`/`init.ts` before renaming into place.

### Blood v0.0.26 primitives evaluated

| Option | Capabilities | Interruptibility / shutdown | Host state ownership |
| --- | --- | --- | --- |
| `std.sys.spawn_io` (`std.sys.IoChild`) | Reuses existing `.Process` (zero new caps) | `own_group: true`, `try_wait`, `read_stderr_within(..., 0)`, `IoChild.abort` kills process group immediately | `IoChild` holds a linear `guard` field, so live handles live in a sibling 4-slot `linear struct GithubFetchRuntime` (matching `OpenCodeRuntime`), keeping `ConfigExtensionsPipeline` and `HostState` strictly `Discard` |
| `std.sys.Thread.spawn` + `Process.run` | Requires adding `.Threads` to `package.blood` | `Process.run` is blocking inside the worker thread; shutdown must wait up to timeout or detach | Requires `linear struct Thread<T>` + `Channel<T>` plumbing and explicit thread lifecycle management |

### Recommended architecture
Adopt the **`lazy.nvim` / `vim.pack` non-blocking OS subprocess state machine** built on Blood's `std.sys.spawn_io` (`IoChild`), combined with OpenCode's cache-first/fallback policy, Zed's reactive status transitions, and VS Code's cancellation + orphan staging sweep:

1. **Zero new capabilities:** Reuse `.Process`, `.Fs`, `.Clock`, and `.Env` already in `package.blood`.
2. **Cache-first & live fallback:** Local extensions and ready cached GitHub extensions (`is_github_cache_ready`) mount immediately on startup; missing/fetching/failed GitHub extensions never block the UI, and an already-live unit remains mounted during reload/failure.
3. **Single-flight + bounded concurrency:** Deduplicate jobs by `cache_key = "${norm_repo}@${ref_name}"`, cap concurrent subprocesses at `MAX_CONCURRENT_GITHUB_FETCHES = 4`, and keep a hardened non-interactive `git` prefix/env (`GIT_TERMINAL_PROMPT=0`, no hooks/symlinks/submodules/LFS, `https://` only).
4. **Snapshot clone optimization:** Use `--quiet --depth 1 --no-tags --single-branch` for branches/tags/default (and 4-stage `init` / `remote add` / `fetch --depth 1 --no-tags` / `checkout --detach FETCH_HEAD` for 7–40 hex SHAs) instead of `--filter=blob:none`.
5. **Cancellation, timeout, and orphan sweep:** Poll `try_wait` and `read_stderr_within(..., 0u64)` on the 200 ms `poll_watch_at` tick; cancel via `IoChild.abort` on disable, remove, timeout, or app exit (`main.blood`); use unique per-job `.tmp-<dir>-<job_id>` staging directories and sweep stale `.tmp-*` entries once per `cache_root`.
6. **Exponential backoff + explicit retry:** Back off failed `(repo, ref)` keys exponentially (10 s -> 30 s -> 60 s -> 120 s cap) and expose `extensions.retry` (`CMD_EXTENSIONS_RETRY`, studio-only) to clear backoff and re-queue immediately.
7. **Session-only reactive status:** Maintain `status_json` + `status_revision` in memory (never written to `state/workspace.json`, preserving the Day-0 blank invariant). Expose read-only `config.extensionStatus()` gated by `allow_studio` (denied in `WorkspaceApp`, `NodeVm`, and GitHub `ConfigExtension` VMs) and fire `config.changed` when status revisions change so `extensions-manager` updates reactively.
