---
status: implemented
category: architecture
topic: agent composer custom opencode server and tool search
scope:
  - "src/input.blood"
  - "src/host.blood"
  - "src/opencode.blood"
  - "scripts/nodes/agent-composer/init.js"
  - "config.json"
  - "src/psychoscript_tests.blood"
  - "docs/references/custom-opencode-tool-search-research.md"
  - "docs/internals/input-pipeline.md"
  - "docs/specs/architecture.md"
  - "docs/history/changelog.md"
decided: 2027-01-02
supersedes: []
---

# Double-click Agent Composer, managed custom local OpenCode server, and BM25 tool search

## Problem

The user requested:
- Double-clicking on the canvas opens an **Agent Composer** directly in the interface.
- By default, it runs against the **local OpenCode server on this machine** (never direct cloud API calls).
- By default, the agent writes **PsychoScript** mini-apps/elements to satisfy the request (e.g. a note-taker), and can also control and diagnose the app.
- Run a **custom local OpenCode server** with Hippocompass's own system prompt, restricted tools, and PsychoScript/app context.
- Adopt OpenCode's **tool search** pattern so the agent gets a compact pinned tool list plus dynamic discovery (`tool_search` + `tool_call`) instead of a long upfront schema dump.

## Decision

1. **Layer-1/Layer-2 double-click gesture (`src/input.blood`, `src/host.blood`):**
   - Added `PointerAction.DoubleClick { button, screen }` and `PointerGestureRecognizer.on_up_at(..., now_ms)` (`DOUBLE_CLICK_MAX_INTERVAL_MS = 380 ms`, `DOUBLE_CLICK_MAX_DIST_PX = 8.0 px`). `on_up` became `priv fn` delegating with `0u64`.
   - Updated `handle_pointer_down_at` to keep `.dblclick`-bound buttons in the `.Managed` lane, added `handle_double_click` falling back to `handle_click` when unbound, and bound `primary.dblclick` -> `agentComposer.open` in `config.json`.
2. **Managed custom local OpenCode v2.7.0 server (`src/opencode.blood`, `src/host.blood`):**
   - Added `managed: bool = true` / `managed_ready: bool = false` on `OpenCodeBridgeState` (configured via `opencode.managed` in `config.json`; attach mode activates automatically when `--opencode-url` / `--opencode-service` is passed or `managed: false`).
   - `OpenCodeRuntime.start` binds the loopback MCP listener first, writes an isolated `<workspace_parent>/opencode-server/xdg_config/opencode/opencode.json` configuring `default_agent: "hippocompass"`, custom `system: HIPPOCOMPASS_AGENT_GUIDE`, denied built-in coding tools (`shell`, `read`, `write`, `edit`, `glob`, `grep`, `webfetch`, `websearch`), remote loopback MCP `hippocompass` (`codemode: true`), and `experimental.full_codemode: true`.
   - Spawns `opencode serve --hostname 127.0.0.1 --port 0` non-blockingly via `std.sys.spawn_io`, parses `server listening on ...` and `server password ...` from stdout in `pump()` (`put_managed_server` linear slot), falls back to `discover_opencode_service` if spawn fails, and aborts the child cleanly in `OpenCodeRuntime.close`.
3. **Deferred BM25 `tool_search` + `tool_call` catalog (28 tools):**
   - `tools/list` exposes only **7 pinned core tools**: `tool_search`, `tool_call`, `canvas_get_sketch`, `playground_create`, `playground_write_file`, `playground_validate`, `playground_publish`.
   - **21 deferred tools** cover `playground_discard`, app inspect/remove (`canvas_{get_view,list_apps,read_app,remove_app}`), sketch archives (`sketch_{list_archives,restore}`), node control (`nodes_{list,set_lifecycle,move_resize}`), camera (`camera_{focus_bounds,zoom_to_fit,reset}`), workspace bus/resources (`workspace_{list_resources,get_resource,set_resource,publish_event}`), and diagnostics (`diag_{get_logs,inspect_unit,health,eval_psychoscript}`).
   - `tool_search` runs field-weighted BM25 (`name`: 4.0, `category`/`tags`: 2.5, `description`: 1.0, `k1=1.2, b=0.75`). `tool_call` dispatches discovered tools with a recursion guard blocking `tool_call` calling itself. `diag_eval_psychoscript` runs inside an ephemeral `caps: []` sandboxed VM (`ps.NoHost`, `ps.NoOs`, `ps.NoCodeStore`).
4. **Double-click Agent Composer UI (`scripts/nodes/agent-composer/init.js` + `config.json`):**
   - Floating studio-dark panel clamped inside the viewport with live status pill (`Local Server` / `Starting…` / `Attach` / `Offline`), free-model selector (`Beam` / `Iceman` + Beam variant), starter chips (`Note Taker`, `Diagnose`, `Todo List`, `Timer`), `Include sketch` toggle, `[Canvas Context]` placement footer using double-clicked `targetWorld`, live SSE activity feed, and `onOutsidePress` dismissal when idle.

## Alternatives considered

- **Attach-only to the global OpenCode daemon:** Strong case is zero subprocess lifecycle. Rejected because the global daemon uses default OpenCode coding prompts and enables built-in `shell`/`edit`/`read` tools; isolating `XDG_CONFIG_HOME` in a managed loopback `opencode serve` lets us enforce our own `hippocompass` agent prompt and tool policy without altering the user's global OpenCode config.
- **Direct cloud LLM HTTP calls from Hippocompass:** Strong case is full control over wire payloads. Rejected explicitly by the user and conflicts with the local-only loopback security invariant.
- **Expose all 28 MCP tools eagerly in `tools/list`:** Strong case is single-step invocation. Rejected because upfront schema bloat degrades accuracy and violates the requested OpenCode `tool_search` pattern.

## Consequences

- **Benefits:** Zero-friction double-click agent creation inside Hippocompass; isolated custom local OpenCode server with PsychoScript-first instructions and stripped coding tools; compact 7-tool pinned surface with BM25 discovery over 28 control/diagnostic/workspace tools; full `caps: []` safety for `diag_eval_psychoscript`.
- **Costs/trade-offs:** Spawning a managed `opencode serve` subprocess adds ~200 ms cold start when `opencode.enabled` is true; adds `std.sys.Process` to `OpenCodeRuntime.{start,pump,close}` and 21 deferred MCP dispatch handlers in `src/opencode.blood`.
- **Verification:**
  - `node --check scripts/nodes/agent-composer/init.js`: passed
  - `blood check .`: `ok: check`
  - `blood lint .`: 0 findings in `src/*.blood` (5 pre-existing upstream `advice` items in `vendor/psychoscript/`)
  - `blood test 'hippocompass.' --engine native`: `ok listed=0 picked=197 executed=197 passed=197 failed=0 skipped=0 refused=0` (4 new tests: double-click recognition, `primary.dblclick` dispatch, custom OpenCode config + stdout parser + pinned `tools/list` + BM25 `tool_search` + deferred `tool_call`/eval, and `agent-composer` double-click integration test)
