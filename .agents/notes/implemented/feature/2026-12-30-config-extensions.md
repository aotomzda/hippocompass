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

# Config-driven extensions (local directories and GitHub repos)

## Problem
Hippocompass currently mounts PsychoScript units only via CLI flags (`--tool`, `--extensions`) or declarative `scene.nodes` entries in `config.json`. OpenCode-style extensions are mounted from config (`extensions: [...]`) with local directories and npm/GitHub packages, installed/cached automatically. The user requests the same UX: add extensions in `config.json` as local "directories" and GitHub repositories for remote ones, so a workspace can be shared/reproduced without CLI flags and remote extensions can be fetched.

## Decision
Research: [docs/references/opencode-plugin-system.md](../../../../docs/references/opencode-plugin-system.md).

Add an `extensions` array to `config.json` (top-level `extensions`, mirroring `scene.nodes` shape but extension-oriented) with entries:

- `id` (required, valid id)
- `source` (required): `"local"` or `"github"`
- `path` (for local): relative directory containing `init.js` (validated like scene script paths)
- `repo` (for github): `<owner>/<repo>` or `https://github.com/<owner>/<repo>[.git]`, optional `ref` (branch/tag/commit, default `main`; rejects option-like refs, traversal, control chars, and non-GitHub schemes)
- `enabled`, `props`, `bounds`, `keepAlive`, `hidden`, `suspended`, `hibernateMs` (reuse `UnitSpec` lifecycle fields)

Behavior:

1. Local extensions reconcile through the existing pipeline machinery but with a distinct origin (`UnitOrigin.ConfigExtension`, node key `editor.cfgext.<id>`) so CLI `--extensions` (`editor.ext.<id>`) and config entries don't clobber each other.
2. GitHub extensions are cloned into a cache directory (`$HIPPOCOMPASS_EXTENSION_CACHE` or `<workspace-dir>/extensions-cache/<slug>@<ref_slug>@<hash>`, hashing both `repo` and `ref`) on first use and reconciled like local extensions. Uses `git` via `std.sys.Process` (`.Process` cap) with non-interactive credential flags, `15 s` timeout, shallow clone, pinned ref, temp+rename finalization, and `.hippocompass-ready` + `init.js`/`init.ts` validation before rename; failures back off per `(repo, ref)` and keep previous extensions.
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
Verification: `blood check .` passed; `blood lint .` reported 0 findings in `src/*.blood`; `blood test 'hippocompass.' --engine native`: 158/158 passed; `blood build --dev` succeeded; manual smoke: local config extension loaded via temp config without crash.
