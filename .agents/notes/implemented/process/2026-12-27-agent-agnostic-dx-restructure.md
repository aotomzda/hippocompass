---
status: implemented
category: process
topic: Agent-agnostic DX restructure, slim AGENTS.md and README.md, Blood packaging, and legacy harness removal
scope:
  - "AGENTS.md"
  - "README.md"
  - "docs/development.md"
  - "docs/references/codemode.md"
  - "docs/index.md"
  - "docs/problems.md"
  - "docs/roadmap.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
  - "packaging/**"
  - "scripts/dev/**"
  - ".opencode/**"
decided: 2026-12-27
supersedes: []
superseded_by: []
---

# Agent-agnostic DX restructure, slim AGENTS.md and README.md, Blood packaging, and legacy harness removal

## Problem

`AGENTS.md` (17.8 KB) and `README.md` (12.8 KB) had grown bloated with duplicated architecture/operational details, `.opencode/` tied reference docs to a single agent tool, `packaging/` still targeted `Cargo.toml`/`cargo run -p hippocompass-host`, and `scripts/dev/fast-content-check.py` was a retired Rust/Rune CLI harness incompatible with the native Blood host.

## Decision

1. **Slim `AGENTS.md` and `README.md` + new `docs/development.md`:**
   - Trimmed `AGENTS.md` to concise, agent-agnostic always-on rules (scope/approval gate, `agent-notes`, mechanical doc alignment, testing boundary, high-level invariants linking to `docs/architecture.md`/`docs/scripting.md`, build/test commands, and skills/docs pointers).
   - Trimmed `README.md` to overview, quick start (`blood run`, `--tool`, `--extensions`), hot reload/config summary, build/test commands, docs map, credits, and license.
   - Extracted Linux GUI (`wgpu-native` + `-dev` packages) setup, desktop launcher instructions, env/CLI reference, `HIPPOCOMPASS_DRAW_LOG`, `HIPPOCOMPASS_PERF_PROBE`, and `HIPPOCOMPASS_SEED_STROKES` into `docs/development.md`.
2. **Agent-agnostic DX (removed `.opencode/`):**
   - Moved `.opencode/references/codemode/README.md` to `docs/references/codemode.md` (linked from `docs/index.md` and `README.md` credits) and removed `.opencode/`.
   - Replaced live-doc "OpenCode capability" wording in `AGENTS.md`, `docs/roadmap.md`, and `docs/scripting.md` with generic "coding-agent capability" while leaving historical artifacts byte-identical.
3. **Updated `packaging/` for Blood:**
   - Updated `packaging/install-dev-desktop.sh`, `packaging/hippocompass-dev-launch`, and `packaging/hippocompass-dev.desktop` to check `package.blood`/`workspace.blood` and launch via `blood run --release` (falling back to `$HIPPOCOMPASS_HOST_BIN` or `$ROOT/hippocompass`).
4. **Removed `scripts/dev/fast-content-check.py`:**
   - Deleted `scripts/dev/fast-content-check.py` (and `scripts/dev/`), relying on Blood's native headless test suite (`blood test 'hippocompass.' --engine native`).
   - Removed the resolved headless CLI flags entry from `docs/problems.md` and updated `docs/index.md` and `docs/changelog.md`.

## Alternatives considered

- **Keep `.opencode/opencode.jsonc` updated alongside `.agents/`** — strongest case: preserves OpenCode-specific reference metadata. Rejected because the DX is now agent-agnostic across coding agents, with references captured in `README.md` and `docs/references/codemode.md`.
- **Remove `packaging/` instead of updating it** — strongest case: less shell code to maintain. Rejected because the user chose to keep and update the per-user Linux desktop launcher for Blood.
- **Port `scripts/dev/fast-content-check.py` to Blood CLI flags** — strongest case: preserves the external Python harness. Rejected because Blood's in-process headless `ui.Scene` tests already cover the same flows faster without an external harness.

## Consequences

- **Benefit:** `AGENTS.md` and `README.md` are compact (~3 KB each) and cheap to load into any agent's context; DX is agent-agnostic; `packaging/` works on the `blood` branch; and obsolete Rust/Rune harness code is gone.
- **Cost / trade-off:** Operational setup/diagnostics/profiling details live one click deeper in `docs/development.md`, and the legacy external Python harness is retired in favor of native Blood tests.
- **Verification:** `check_repo.py --root . --notes --diff-check` and `bash -n packaging/install-dev-desktop.sh packaging/hippocompass-dev-launch` pass.
