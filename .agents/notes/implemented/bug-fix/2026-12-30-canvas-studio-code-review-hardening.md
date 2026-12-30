---
status: implemented
category: bug-fix
topic: canvas studio code review hardening
scope:
  - "src/*.blood"
  - "scripts/extensions/**"
  - "scripts/nodes/**"
  - "scripts/dev/**"
  - "docs/**"
  - "AGENTS.md"
decided: 2026-12-30
supersedes: []
---

# Code review audit and hardening on `exp/opencode-canvas-studio`

## Problem

A full code review of `exp/opencode-canvas-studio` relative to `blood` (9,376 insertions across host Blood modules, bundled scripts, dev tooling, tests, and docs) uncovered critical security, sandbox-escape, data-loss, UI-freeze, protocol, rendering, script-UI, and documentation-drift bugs despite passing `blood check .`, `blood lint .`, and `160/160` existing tests.

## Decision

Audited every finding and fixed all sound issues across four verified, pushed commits while keeping `vendor/psychoscript/` untouched (`caps: []`) and leaving protected historical artifacts byte-identical:

1. **Security, persistence & sandbox (`ee1e373`):** separated `WorkspaceApp` hot state onto `WorkspaceSnapshot` (removing `.WorkspaceApp` from `snap.scenes` and skipping app IDs in `mount_persisted_extra_scenes`), added shape decode caps/`MAX_U64_ID`/duplicate guards and `f64` `parse_bounds_obj_d`, added `SketchArchive.restore_persisted`, restricted `scan_dir_walk` to `std.sys.FileKind.File`, hardened `git` clone flags + minimal env, rejected `.`/drive paths in `is_safe_scene_script_path`, skipped `_`-prefixed directories in `extensions_load_or_reload`, made `random_hex_token` fail closed with `is_safe_opencode_id` and strict `act_s == "mcp"` `permission.asked` matching, made `unit_allows_studio` fail closed (excluding GitHub `ConfigExtension`s and restricting `!allow_studio` commands and `NodeVm` bus subscriptions), and moved `playground_publish` staging/backup paths to hidden `.stage-`/`.bak-` directories.
2. **Runtime stability, OpenCode protocol, playground & `wake_on_event` (`4b68632`):** split `HostMsg.OpenCodePump` from `FrameTick` and unregistered MCP on early exit, added `dispatch_agent_event_listeners_at_depth`, implemented `WorkspaceBus.rebind_owner_generation` + `rehydrate_script_unit_forced` + multi-round bus drain, fixed post-clone 30 s GitHub backoff, live-unit preservation on clone failure/backoff, `NAME_MAX`-safe cache dir truncation, commit SHA fetch/checkout, `ConfigStore.last_valid` + pretty-print persistence + scan-before-ops ordering, OpenCode outbox ordering (`set_instructions` before `prompt`), stale job cleanup, byte-buffered HTTP/SSE/MCP framing, incremental chunked SSE decoding, MCP timeout/`413`, SSE reconnect backoff, and `playground` depth/draft caps, single-snapshot validation (failing on render/`NodeVm` errors), lifecycle preservation, and rollback.
3. **Shapes, workspace bus, host dispatch, rendering & CLI flags (`9485dfc`):** added `sanitize_shape`, NaN-safe `rects_d_intersect`/`point_to_rectd_dist`, `hit_test_d` positive `stroke_width` guard, duplicate/`MAX_U64_ID` guards, O(N) `Set<u64>` bundle lookup, two-pass `find_arrow_endpoint_target`, non-duplicate final SVG `L`, `WorkspaceBus` invalid-payload rejection + per-owner cap + `ResourceChanged` coalescing + `upsert_app` validation, `onOutsidePress` active re-check, `CMD_INK_SELECT`/`CMD_SHAPE_DELETE`/screen-pixel marquee/`Eraser` replay/`select_at_d`/`begin_tx`/`CMD_EXTENSIONS_*` fixes, `@app/agent`/`@app/shapes`/`@app/workspace`/overlay-wrapper hardening, `f64` shape projection + Liang-Barsky clipping + `draw_element_node` culling, and `paths.blood` case-insensitive env + `--opencode-service` enabling + 3-state `DirArgOverride`.
4. **Scripts, dev helper, regression tests & docs (this commit):** fixed `justify: "between"`, sRGB `normalizeHex`, `saveHotState`/`loadHotState`, busy guard, `editingAppId` clearing, `beamVariant` sync, and narrow viewport clamping in `scripts/extensions/agent-studio/init.js`; fixed `justify: "between"`, deferred `loadHotState`, and `exit()` cleanup in `scripts/nodes/help-button/init.js`; added client-side validation, `config.changed` status clearing, responsive layout, and malformed-entry guards in `scripts/extensions/extensions-manager/init.js`; fixed `viewportChanged` disconnect and `propAutoCloseNarrow` in `scripts/nodes/menu-button/init.js`; fixed `scripts/extensions/_template/init.js` and `scripts/dev/render-extension.sh`; strengthened/added regression tests across `src/*.blood`; and synced `AGENTS.md`, `docs/specs/{architecture,scripting}.md`, `docs/guides/{development,extensions}.md`, and `docs/history/changelog.md`.

## Alternatives considered

- **Single monolithic commit:** rejected in favor of 4 independently verified, bisectable domain commits.
- **Keep `ConfigExtension` studio-privileged or loosen `WorkspaceApp` commands:** rejected to preserve the security boundary for untrusted remote extensions and AI-generated mini-apps.
- **Rewrite `git clone` asynchronously on a worker thread now:** deferred to keep the fix scoped; post-clone backoff + live-unit preservation eliminates the permanent 15 s freeze loop without introducing thread/channel plumbing.

## Consequences

- **Benefits:** closes verified privilege-escalation, symlink-read, permission-bypass, data-loss, UI-freeze, protocol, rendering, and script-UI defects; adds targeted regression coverage; and aligns living docs and `AGENTS.md` with the branch implementation.
- **Costs/trade-offs:** GitHub-sourced `ConfigExtension`s no longer receive studio-only capabilities (`@app/agent`, `@app/shapes`, `extensions.{add,remove,toggle}`), and `HostMsg` gains `OpenCodePump`.
- **Verification:** `blood check .`, `blood lint .` (0 findings in `src/*.blood`), `blood test 'hippocompass.' --engine native`, `node --check` on all edited `.js` files, `bash -n scripts/dev/render-extension.sh`, and `python3 .agents/skills/repo-checks/scripts/check_repo.py --root . --notes`.
