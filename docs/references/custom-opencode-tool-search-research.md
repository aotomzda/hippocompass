# Custom Local OpenCode v2.7.0 Server & Dynamic Tool Search Research

Research conducted on `2027-01-02` against the local `opencode v2.7.0` binary (`/root/.opencode/bin/opencode`) and OpenCode's public Code Mode design notes ([codemode.md](codemode.md), [opencode-reloaded.md](opencode-reloaded.md)) to back Hippocompass's double-click **Agent Composer**.

## 1. Managed Local Custom Server (`opencode serve`)

Live probes against `opencode v2.7.0` verified the following contracts:

| Capability | Verified behavior |
| --- | --- |
| **Loopback spawn** | `opencode serve --hostname 127.0.0.1 --port 0` binds an ephemeral loopback port in ~200 ms and prints `server listening on http://127.0.0.1:<port>` and `server password <pw>` on stdout. |
| **Authentication** | HTTP Basic auth `Authorization: Basic base64("opencode:" + password)` works on all `/api/*` endpoints (bare requests return `401`). |
| **Config/state isolation** | Setting `XDG_CONFIG_HOME=<abs>/xdg_config` and `XDG_STATE_HOME=<abs>/xdg_state` isolates `opencode.json` and `service.json` per workspace while sharing `$HOME/.local/share/opencode` local credentials/model auth. |
| **Custom agent prompt** | `opencode.json` accepts `default_agent: "hippocompass"` and `agents.hippocompass.{description,mode,system,permissions}`. Verified via `opencode --standalone debug agents` — the custom `system` field is returned verbatim on the `hippocompass` agent record. |
| **Disabling built-in tools** | `agents.<id>.permissions: [{ action: "*", resource: "*", effect: "deny" }, { action: "mcp", resource: "hippocompass*", effect: "allow" }]` plus top-level `policies` denying `tool.use` for `shell`, `read`, `write`, `edit`, `glob`, `grep`, `webfetch`, `websearch` strips coding-harness tools so the agent operates exclusively through Hippocompass's MCP sandbox. |
| **Remote MCP & Code Mode** | `mcp.servers.hippocompass` supports `{ type: "remote", url, headers: { Authorization: "Bearer ..." }, codemode: true, protocol: "legacy" }`, and `experimental.full_codemode: true` enables Code Mode. |
| **Session targeting & instruction entries** | `POST /api/session` accepts `agent: "hippocompass"`; `PUT /api/experimental/session/{id}/instructions/entries/{key}` attaches durable session instructions (also used as fallback in attach mode). |

**Note on base harness prompt:** OpenCode v2.7.0 always prepends a small (~267-token) `core/system` harness framing block and ~23-token `plugin/identity` block on `/api/experimental/session/{id}/context/raw`. Defining a dedicated `hippocompass` agent supplies our own domain `system` prompt without modifying OpenCode itself, and denying built-in tools ensures the model cannot touch the host filesystem or shell.

## 2. How OpenCode Does Dynamic Tool Search (Code Mode)

Synthesized from [codemode.md](codemode.md) and OpenCode's public catalog/pinning issues:

1. **Upfront context bloat:** Passing dozens of full MCP tool JSON schemas on every turn consumes thousands of tokens and lowers tool-selection accuracy on smaller/open models.
2. **Code Mode catalog & `INLINE_BUDGET`:** OpenCode summarizes MCP tool definitions inside an `INLINE_BUDGET` (~2,000 tokens). When tools exceed that budget, the catalog is partial and instructs the model to call `search(query)` inside `execute` to lazily discover exact tool names and parameter schemas.
3. **Field-weighted BM25 ranking:** Naive substring matching performs poorly on common verbs (e.g. `list`, `get`, `note`, `debug`). OpenCode uses **field-weighted BM25** over tool names, namespaces/categories, tags, and descriptions.
4. **Pinning critical entry points:** Because truncation/budgeting can drop essential workflow tools, OpenCode supports **pinning** critical tools so they are always present in the initial manifest before deferred tools are searched.

## 3. Mapping to Hippocompass

Even when Hippocompass has 28 tools (fitting near or below OpenCode's 2,000-token `INLINE_BUDGET`), exposing all 28 schemas eagerly wastes prompt tokens on every turn and invites misuse of rare diagnostic tools. Therefore Hippocompass applies the **same pinned + BM25 `tool_search` pattern at the MCP layer itself**:

- **7 pinned core tools** returned by `tools/list`:
  - `tool_search` (field-weighted BM25 discovery across all 28 tools, with category filter & empty-query directory)
  - `tool_call` (invokes any discovered tool by name + arguments)
  - `canvas_get_sketch`, `playground_create`, `playground_write_file`, `playground_validate`, `playground_publish`
- **21 deferred tools** (hidden from `tools/list`, discovered via `tool_search`, executed via `tool_call` or direct `tools/call`):
  - **Playground:** `playground_discard`
  - **Canvas & apps:** `canvas_get_view`, `canvas_list_apps`, `canvas_read_app`, `canvas_remove_app`
  - **Archives:** `sketch_list_archives`, `sketch_restore`
  - **Nodes & control:** `nodes_list`, `nodes_set_lifecycle`, `nodes_move_resize`
  - **Camera:** `camera_focus_bounds`, `camera_zoom_to_fit`, `camera_reset`
  - **Workspace bus/resources:** `workspace_list_resources`, `workspace_get_resource`, `workspace_set_resource`, `workspace_publish_event`
  - **Diagnostics:** `diag_get_logs`, `diag_inspect_unit`, `diag_health`, `diag_eval_psychoscript` (ephemeral `caps: []` sandbox evaluation)

This gives models like `opencode-go/beam-contributor` and `opencode-go/iceman-contributor-free` a minimal upfront tool surface (~7 schemas), full dynamic discoverability for control and diagnostics, and zero reliance on cloud API keys outside the user's local OpenCode server.
