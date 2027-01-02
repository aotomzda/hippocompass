---
status: implemented
category: process
topic: integrate exp/opencode-canvas-studio, feat/config-plugins, and exp/stage3-camera-rebasing onto blood
scope:
  - "package.blood"
  - "src/**"
  - "scripts/**"
  - "docs/**"
  - "README.md"
  - "AGENTS.md"
  - ".agents/skills/**"
decided: 2027-01-02
supersedes: []
---

# Integrate newer remote branches linearly onto `blood`

## Problem

Three newer remote branches diverged from `blood` at `4da7e3a`, before the Blood `v0.0.30` and PsychoScript `main` (`1a770354`) upgrades (`66bf145`, `48836d8`):

- `origin/exp/opencode-canvas-studio` (`0a5c077`): 17 non-merge commits ahead of `4da7e3a`, adding Canvas Studio, OpenCode MCP bridge, config-driven local/GitHub extensions, Quick Help, narrow-window menu auto-close, 4 hardening commits, and non-blocking async GitHub extension fetching (`GithubFetchRuntime` + `IoChild`).
- `origin/feat/config-plugins` (`ad5bef9`): shares the first 8 commits, adding 1 DX/docs commit referencing `docs/references/` and recording the proposed independent `agent-dx` bootstrap repo note.
- `origin/exp/stage3-camera-rebasing` (`d98414a`): stacked on `ad5bef9`, adding 3 commits narrowing the Stage 3 ZUI proposal (superseding `2026-12-28-unlimited-zoom-and-screen-size-lod.md`) and adding `camera.zoomToFit`, `camera.zoomToSelection`, and `camera.jumpToRoot`.

The user requested linearly rebasing/integrating all three onto `blood`, reviewing and testing them thoroughly against Blood `v0.0.30` and PsychoScript `main`, fixing review/compatibility findings, following the proposal/doc process with auto-approval, fast-forwarding `blood`, and pushing to `origin blood`.

## Decision

Integrated all three branches linearly onto `blood` (`48836d8`) via staging branch `integrate/rebase-all`, verified against Blood `v0.0.30` and PsychoScript `main` (`1a770354`), and landed review/hardening fixes in a dedicated follow-up commit:

1. **Replayed 21 non-merge commits cleanly (`219fed7..966ba8d`):**
   - `exp/opencode-canvas-studio` (17 commits, skipping redundant merge `f792c9d`): `219fed7..a2fdef8` (resolved minor doc conflict in `docs/history/changelog.md`).
   - `feat/config-plugins` (1 commit): `af0658f` (applied cleanly).
   - `exp/stage3-camera-rebasing` (3 commits): `5e57760..966ba8d` (resolved minor doc conflict in `docs/index.md`).
   - Blood `v0.0.30` / PsychoScript `main` (`1a770354`) pins and `package.lock` remained intact; initial `blood check .`, `blood lint .` (0 findings in `src/*.blood`), and `blood test 'hippocompass.' --engine native` (`166/166`) passed immediately.
2. **Review and hardening fixes (follow-up commit):**
   - `src/extensions.blood` (`pump_fetch_slot`): replaced `check_ms >= started_ms + timeout_ms` with overflow-safe `check_ms >= started_ms && check_ms - started_ms >= timeout_ms`, and added a final `drain_child_stderr_tail(mut child, mut stderr_tail)` inside `.Some(exit) =>` before `std.sys.IoChild.close_exit` so trailing stderr written right before exit is captured.
   - `src/camera.blood`: added `CameraController.fit_bounds_d` for full `f64` bounds fitting (handling zero-width/zero-height lines and single-point bounds while preserving `log_zoom_f64` precision), removed the stray trailing blank line introduced by `6fb34ae`, and added unit test coverage (using `1.0e-6` tolerance on `log_zoom_f64` round-trip to `MAX_ZOOM_F64`, matching existing tests).
   - `src/scene.blood`: added `RootScene.visible_element_world_bounds_d`, skipping `.Controller`, `Hidden`/`Suspended` `.Content` subtrees, and hidden/culled/hibernated `.Element` subtrees.
   - `src/drawing.blood`: added `DrawingDocument.selected_stroke_bounds_d` to preserve `f64` precision on selected-stroke fitting.
   - `src/host.blood`: updated `CMD_CAMERA_ZOOM_TO_FIT` and `CMD_CAMERA_ZOOM_TO_SELECTION` to union/resolve ink strokes, shapes, and visible `RootScene` `Element`s in `f64` via `fit_bounds_d`, moved the camera test cleanly out of the middle of the `history_drop_core` comment block, and expanded tests to cover empty-workspace reset, single vertical line strokes, shapes, visible vs. hidden `Element`s, empty-selection no-op, selected stroke/shape/`Element`, and `jumpToRoot`.
   - `docs/planning/roadmap.md`: fixed the Stage 3 bullet link label to link both the proposed Stage 3 note and the rejected unlimited-zoom note.
   - `docs/history/changelog.md`: recorded the integration under `## 2027-01-02`.

## Alternatives considered

- **Merge each branch with merge commits:** preserves exact branch topology, but creates a tangled graph with redundant PR #1 merge commit `f792c9d` and duplicates the 8 shared base commits across branches. Rejected in favor of a clean linear history.
- **Rebase and force-push each remote feature branch individually while leaving `blood` at `48836d8`:** avoids changing `blood`, but leaves the three branches diverged without combining hardening fixes, async fetching, DX docs, and camera commands. Rejected because the user selected integrating all three onto `blood`.
- **Integrate without hardening `camera.zoomToFit`/`camera.zoomToSelection` and `pump_fetch_slot`:** smaller diff, but leaves `f32` precision loss, missing `RootScene` `Element` coverage, line/point no-ops, stderr exit drain race, and `u64` timeout overflow unaddressed. Rejected because the user asked for thorough review and testing before landing on `blood`.

## Consequences

- **Benefits:**
  - Combines Canvas Studio, OpenCode MCP bridge, config-driven extensions, async non-blocking GitHub fetching, PR #1 + review hardening, DX doc alignment, and Stage 3 camera navigation commands on top of Blood `v0.0.30` and PsychoScript `main` (`1a770354`).
  - Clean, bisectable linear history with zero `src/*.blood` lint findings and hardened `f64` camera navigation and async subprocess handling.
- **Costs and trade-offs:**
  - Root host package capabilities expanded from `[.Env, .Fs, .Stdio, .Clock]` to `[.Env, .Fs, .Stdio, .Clock, .Net, .Random, .Process]` (for opt-in OpenCode loopback bridge and async `git` fetching).
  - The three source remote branches remain at their original pre-`v0.0.30` SHAs unless later retired or fast-forwarded separately.
  - Note: `5e57760` (from `b293823`) updates 3 lines in older `.agents/notes/implemented/*` notes to repair links from `proposed/` to `rejected/` for the superseded `2026-12-28-unlimited-zoom-and-screen-size-lod.md` proposal so `check_repo.py --notes` stays green.
- **Verification:**
  - Pre-fix check on rebased tip (`966ba8d`): `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; 5 unchanged upstream `advice` items in `vendor/psychoscript/`), `blood test 'hippocompass.' --engine native` (`166/166`).
  - Post-fix full gate: `blood check .` (`ok: check`), `blood lint .` (0 findings in `src/*.blood`; 5 unchanged upstream `advice` items in `vendor/psychoscript/`), `blood test 'hippocompass.' --engine native` (`168/168`), `blood build --dev` (`ok`), `blood build --release` (`ok`), `check_repo.py --root . --notes --diff-check` (`OK`).
