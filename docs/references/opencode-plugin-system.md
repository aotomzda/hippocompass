# OpenCode plugin system research

Research gathered 2026-12-30 from the local OpenCode checkout (`~/.local/share/opencode/repos/github.com/anomalyco/opencode@v1.18.32`, Rust `cli-rs` crate) and the offline v1 docs (`~/.local/share/Trash/.../opencode_v1/md/plugins.md`), to inform Hippocompass's config-driven extensions feature.

## 1. Configuration surface

- Config key: **`plugin`** (v1 TS) / **`plugins`** (Rust `cli.json`), an array of entries.
- Each entry is either:
  - a **string** package specifier or path, or
  - an **object** `{ "package": "<spec>", "options": { ... } }` (Rust: `Plugin::Name` / `Plugin::Package`).
- Two config scopes with load order: global config, then project config.
- Local plugin directories auto-discovered (no config entry needed):
  - `.opencode/plugins/` (project-level)
  - `~/.config/opencode/plugins/` (global)
- Custom config directory via `OPENCODE_CONFIG_DIR` (searched like `.opencode`).

## 2. Package spec kinds (npm-package-arg semantics)

A spec resolves to one of:

1. **Registry package** — `name` or `name@version|range|tag` (e.g. `opencode-helicone-session`, `@my-org/custom-plugin`). Missing version defaults to `latest`.
2. **Git spec** — npm git spec forms (`github:user/repo`, `git+https://...`, `git+ssh://...`, SCP-style `git@github.com:user/repo`). Optionally `name@git-spec`.
3. **Local path** — relative (`./`, `../`) or absolute directory/file, or a directory containing a plugin manifest.
4. **Other** — URLs, aliases, file types (rejected by the Rust loader's `parse` as unclassified).

The Rust loader (`packages/cli-rs/crates/plugin/src/loader/npm.rs`) classifies via `npa` and computes a cache key:

- Registry: `sanitize(name@range)`.
- Git: `git-<slug>-<first 12 hex of SHA-256(spec)>`.
- Unclassified: `sanitize(spec)` (may have a cache key but is never joined to a cache path).

## 3. Installation and caching

- **npm plugins** are installed automatically with **Bun** at startup.
- Packages and dependencies are cached in `~/.cache/opencode/node_modules/` (TS docs) / the configured cache root (Rust).
- Cache layout: `<cache>/npm/<cache-key>/`, with the installed package under `node_modules/<name>/` (Rust `npm::resolve`).
- Generation directories: the cache may hold multiple generations per key; the highest-numbered generation wins.
- Git specs are fetched into the cache keyed by slug + spec hash, so a pinned spec is reproducible.
- Duplicate npm packages with the same name+version are loaded once. A local plugin and an npm plugin with similar names load separately.
- Local plugins are **not** installed; they are loaded directly from their directory. External npm dependencies for local plugins require a `package.json` in the config directory, installed via `bun install` at startup.

## 4. Load order

1. Global config (`~/.config/opencode/opencode.json` / `cli.json`)
2. Project config (`opencode.json` / `cli.json`)
3. Global plugin directory (`~/.config/opencode/plugins/`)
4. Project plugin directory (`.opencode/plugins/`)

## 5. Plugin module contract

A plugin is a JS/TS module exporting one or more plugin functions:

```ts
export const MyPlugin = async ({ project, client, $, directory, worktree }) => {
  return {
    "tool.execute.before": async (input, output) => { ... },
  }
}
```

Context provided: `project`, `directory`, `worktree`, `client` (OpenCode SDK), `$` (Bun shell).

TypeScript supported via `@opencode-ai/plugin` types. Plugins can import external npm packages from the config directory's `package.json`.

## 6. Hooks / events

Plugins subscribe to lifecycle events (non-exhaustive, from v1 docs):

- Command: `command.executed`
- File: `file.edited`, `file.watcher.updated`
- Installation: `installation.updated`
- LSP: `lsp.client.diagnostics`, `lsp.updated`
- Message: `message.part.removed`, `message.part.updated`, `message.removed`, `message.updated`
- Permission: `permission.asked`, `permission.replied`
- Server: `server.connected`
- Session: `session.created`, `session.compacted`, `session.deleted`, `session.diff`, `session.error`, `session.idle`, `session.status`, `session.updated`
- Tool: `tool.execute.before`, `tool.execute.after`

Plus catalog mutation events (`catalog.updated`) for coordinated multi-plugin edits (OpenCode Reloaded article).

## 7. Approval and safety (Rust CLI)

- Project-level (discovered) plugins require **user approval** before loading; global/config-named ones do not.
- A failed rebuild leaves the previously running plugin active (hot-reload safety).
- Native (`.so`/`.dylib`/`.dll`) plugins exist but are skipped by the TS carrier.
- Script plugins (directories with `plugin.toml` + `.js` entry) are type-checked with `tsc` and compiled.

## 8. Hot reload

OpenCode reloaded: config, MCP servers, and plugins all take effect without restart. Catalog mutations are coordinated via events rather than direct shared-state writes, so refresh timers in one plugin don't clobber another plugin's edits.

## Mapping to Hippocompass

Hippocompass's scripting tier is PsychoScript (pure Blood, `caps: []`), not Node, and its "extensions" are directories containing `init.js` with `exports.enter`. Parallels and differences:

| OpenCode concept | Hippocompass analog | Notes |
| --- | --- | --- |
| `plugin` config array | Proposed `extensions` config array | Reuse existing `UnitOrigin.Extension` + `ExtensionsPipeline` |
| Local plugin dir | Extension directory with `init.js` | Already supported via `--extensions DIR` (root scan) |
| npm package spec | Not applicable (no npm) | Could map to a git repo clone |
| Git spec (`github:user/repo`) | GitHub repo extension | Clone into `state/extensions-cache/<slug>-<hash>/` (git, shallow) |
| String or `{package, options}` entry | String path/spec or `{id, path/github, ref, props}` | `props` flows into `exports.enter(props)` like `scene.nodes` |
| Auto-discovered project/global dirs | Could add `.hippocompass/extensions/` and `~/.config/hippocompass/extensions/` | Optional; keep CLI `--extensions` |
| Approval for project plugins | Not needed (PsychoScript sandboxed, no caps) | Skip; sandbox is the safety boundary |
| Bun install of deps | Not applicable | PsychoScript has no external deps |
| Hot reload | Already supported (200 ms watch + transactional reload/rollback) | Config `extensions` would ride the same `poll_watch_at` path |
| Events/hooks | `@app/signals`, `@app/workspace` bus, `input.onLeaderChange` | Extension coordination via shared bus, not direct catalog writes |

## Change detection and safe loading (OpenCode + Hippocompass)

### How OpenCode auto-detects changes

- Uses OS file watchers (inotify on Linux, `notify` elsewhere) with a **50 ms debounce** (`local/src/watch.rs`, `DEBOUNCE`).
- Watches the target directory (non-recursive) and filters by file name; events for matching files reset a per-entry `due` timer; callback fires once the directory has been quiet for the debounce window.
- Treats **atomic saves** (write temp + rename) as a change via `MOVED_TO`/`CREATE`/`CLOSE_WRITE` events.
- Survives directory removal/recreation: re-arms the watch on a 250 ms interval; queue overflow triggers a full rescan (`due = now + debounce` for all entries).
- Config reload is separate: the TS side reads config on change events and keeps the previous good snapshot on parse failure.

### Hippocompass existing deterministic reload (develop upon this)

- `ExtensionsPipeline` (`src/extensions.blood`) scans a root dir, builds a fingerprint over sorted file paths + contents + sizes, and compares against `last_fingerprint`; reconcile only happens on mismatch or count change.
- `reconcile_origin_units` (`src/content.blood`) matches existing live/hibernated units by origin+id and by `dir`, fingerprint, props, bounds, lifecycle fields; unchanged units are left untouched; changed units reload via `mount_or_reload_unit` with transactional rollback; removed units unmount cleanly.
- Config changes flow through `ConfigStore.scan` in `poll_watch_at` (200 ms cadence), which keeps the last good snapshot on unreadable/invalid JSON.
- Therefore config-driven extensions should **reuse** `reconcile_origin_units` with a new origin (`UnitOrigin.ConfigExtension`) and a per-entry fingerprint, rather than inventing a new reload path.

### Avoiding loading a half-cloned or half-written extension

1. **Atomic clone**: clone GitHub repos into a temp directory, then `rename` (atomic on same filesystem) to the final cache path. Only treat an extension as available when the final directory exists and contains `init.js`.
2. **Ready marker**: write a small marker (e.g. `.hippocompass-ready`) as the last step of clone/copy; scan/reconcile ignores directories lacking the marker.
3. **Fingerprint stability (debounce)**: track the last-seen fingerprint per extension; only reconcile when the same fingerprint is observed in two consecutive polls (or after a quiet window), so in-progress writes don't trigger a reload that immediately fails and rolls back.
4. **Transactional safety net**: `mount_or_reload_unit` already rolls back failed reloads and keeps the previous unit alive; a half-written source yields a failed candidate, not a broken running extension.
5. **Config atomicity**: write `config.json` via temp+rename; `ConfigStore.scan` keeps the previous good config on parse failure.
6. **No partial reads across polls**: if a scan fails (`scan_source_dir` returns empty for a missing dir), keep the previous unit rather than unmounting; only unmount when an entry is explicitly removed from config.

## Open questions for Hippocompass

1. Should config `extensions` accept bare GitHub shorthand (`github:owner/repo`, `owner/repo`) plus an optional `ref`, or full git URLs? (OpenCode uses npm git specs; we can support a smaller subset.)
2. Cache invalidation: clone-if-missing only, or `git fetch` + reset on each poll? (Recommend clone-if-missing + manual cache wipe; fetch on explicit `--refresh-extensions` to avoid 200 ms stalls.)
3. Should config extensions reuse the existing root-scan semantics (a directory whose subdirs are extensions) or be one-extension-per-entry? (Recommend one per entry for explicit config, matching `scene.nodes`.)
4. Local discovery directories (`.hippocompass/extensions/`) — add now or defer? (Recommend defer to keep first slice minimal.)
EOF
echo written
