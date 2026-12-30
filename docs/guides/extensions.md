# Extension development guide

Guide for authoring, testing, and shipping PsychoScript extensions for Hippocompass. For host build/run/diagnostics see [Development](development.md); for the scripting contract see [Scripting spec](../specs/scripting.md).

## Where extensions live

- Opt-in reference extensions: `scripts/extensions/<name>/init.js`.
- Config-driven extensions: declared in `config.json` under the top-level `extensions` array (local directory or GitHub repo). GitHub entries fetch asynchronously in the background (up to 4 concurrent `git` clones via `GithubFetchRuntime`), mount cached entries immediately, back off exponentially on failure (`10 s` -> `30 s` -> `60 s` -> `120 s`), and expose status + `Retry` inside Extensions Manager (`config.extensionStatus()` / `extensions.retry`).
- Scene nodes (`scene.nodes`) are separate: each entry is its own `Content` node with an isolated VM.

## Authoring rules

- Entry file is `init.js` (or `init.ts`); additional `.js`/`.ts`/`.jsx`/`.tsx`/`.json`/`.svg` files are loaded recursively.
- Keep `caps: []` (PsychoScript has no fs/net/process access); use `@app/*` capabilities only.
- Implement `exports.enter(props)`; call `exports.exit()` for cleanup. Implement `saveHotState`/`loadHotState` so state survives hot reload.
- Register commands via `@app/commands`, contribute UI via `@app/slots` and `@app/overlays`.
- Write sources atomically (temp + rename) so the 200 ms scan never sees partial files.

## Testing before claiming it works

1. **Syntax/load smoke**: check syntax with `node --check <path>/init.js`, mount with `--tool <single-ext-dir>` (or `--extensions <parent-dir>` / a `config.json` entry), and run headless:
   ```bash
   HIPPOCOMPASS_CONFIG=./config.json blood run --release -- --tool scripts/extensions/<name> --headless-render /tmp/out.png --frames 10
   ```
   Check the PNG (and `Content error` in the image) before assuming success.
2. **Playground staging**: for agent-authored extensions, stage under `state/playground/<draft>/` and validate before publishing (see `src/playground.blood` and the canvas studio note). Do not publish unvalidated scripts.
3. **Unit tests**: add PsychoScript tests in `src/psychoscript_tests.blood` when the extension changes host-visible behavior.
4. **Host gates**: `blood check .`, `blood lint .` (0 findings in `src/*.blood`), `blood test 'hippocompass.' --engine native`, `blood build --dev`.

## Hot reload

- Extensions reload on the 200 ms watch cadence via fingerprint comparison; unchanged units are untouched.
- Reloads are transactional: a failed candidate keeps the last-good VM.
- Avoid temporary auto-open/debug logging in committed code; revert before landing.

## Common pitfalls

- Script paths in `scene.nodes` and local `extensions` must be **relative** and safe (absolute paths, drive prefixes, `.`, and `..` segments are rejected).
- `exports.onToggle` is a function expression, not hoisted; call `exports.onToggle()` (or define a local function) inside `enter`.
- Do not leave trailing shell artifacts (`EOF`, `echo`) in script files.
- `ui.box` with `w: "fill"` may collapse inside `ui.morphPanel` bodies; use a derived width (`panelWidth - 2 * padX`) instead.
- Test the actual script in a runnable host before writing docs or changelog entries.

## DX checklist for new agents

1. Copy `scripts/extensions/_template/` (automatically skipped by `--extensions`) to start.
2. Run `node --check scripts/extensions/<name>/init.js`.
3. Render with `scripts/dev/render-extension.sh scripts/extensions/<name>` (auto-selects `--tool` for single extensions, `--extensions` for parent dirs) and inspect the PNG.
4. Stage agent-authored scripts under `state/playground/<draft>/` before publishing.
5. Prefer service-free host entry points (pending-operation queues) to avoid invasive `provide` changes.
6. Record verification evidence before flipping a note to `implemented`.
