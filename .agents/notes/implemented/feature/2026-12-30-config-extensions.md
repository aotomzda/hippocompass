---
status: implemented
category: feature
topic: config-driven extensions (local directories and GitHub repos)
scope:
  - "config.json"
  - "src/extensions.blood"
  - "src/content.blood"
  - "src/main.blood"
  - "package.blood"
decided: 2026-12-30
supersedes: []
---

# Config-driven extensions (local directories and GitHub repos))

## Problem
Hippocompass currently mounts PsychoScript units only via CLI flags (`--tool`, `--extensions`) or declarative `scene.nodes` entries in `config.json`. OpenCode-style extensions are mounted from config (`extensions: [...]`) with local directories and npm/GitHub packages, installed/cached automatically. The user requests the same UX: add extensions in `config.json` as local "directories" and GitHub repositories for remote ones, so a workspace can be shared/reproduced without CLI flags and remote extensions can be fetched.

## Decision
Research: [docs/references/opencode-plugin-system.md](../../../../docs/references/opencode-plugin-system.md).

Add an `extensions` array to `config.json` (top-level `extensions`, mirroring `scene.nodes` shape but extension-oriented) with entries:

- `id` (required, valid id)
- `source` (required): `"local"` or `"github"`
- `path` (for local): relative directory containing `init.js` (validated like scene script paths)
- `repo` (for github): `owner/repo` or full URL, optional `ref` (branch/tag/commit, default `main`)
- `enabled`, `props`, `bounds`, `keepAlive`, `hidden`, `suspended`, `hibernateMs` (reuse `UnitSpec` lifecycle fields)

Behavior:

1. Local extensions reconcile through the existing pipeline machinery but with a distinct origin (`UnitOrigin.ConfigExtension`, node key `editor.ext.<id>`) so CLI `--extensions` and config entries don't clobber each other.
2. GitHub extensions are cloned/fetched into a cache directory (`$HIPPOCOMPASS_PLUGIN_CACHE` or `state/extensions/<owner>/<repo>@<ref>`) on first use and on fingerprint mismatch, then reconciled like local extensions. Use `git` via `std.sys.Process` (add `.Process` cap) with shallow clone and pinned ref; log failures and keep previous extension.
3. Hot reload: poll config + source fingerprints on the existing 200 ms watch cadence; transactional reload/rollback per unit.
4. Keep `--extensions` and `scene.nodes` working; extensions are additive.
5. Document in README and `docs/specs/scripting.md`.

## Alternatives considered
- Reuse `scene.nodes` only: strongest case is zero new pipeline; rejected because extensions need remote fetch/cache and a distinct config contract, and mixing remote fetch into scene.nodes would blur ownership.
- Use `--extensions` only: strongest case is existing pipeline; rejected because user wants config-driven, no CLI flags, and reproducible workspaces.
- Fetch GitHub tarballs over HTTP instead of git: strongest case is no `.Process` cap; rejected because tar extraction in Blood is heavy and git is already available; add `.Process` cap (cost: broader capability surface).

## Consequences
Benefits: reproducible, shareable workspaces; remote extension ecosystem; consistent with OpenCode UX.
Costs: new pipeline + cache dir + network/process dependency; security (arbitrary code execution) already accepted for PsychoScript; adds `.Process` cap to package.
Verification: `blood check .` passed; `blood lint .` reported 0 findings in `src/*.blood`; `blood test 'hippocompass.' --engine native`: 153/153 passed; `blood build --dev` succeeded; manual smoke: local config extension loaded via temp config without crash.
