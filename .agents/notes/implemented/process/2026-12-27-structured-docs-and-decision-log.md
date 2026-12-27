---
status: implemented
category: process
topic: Structured docs tree with internals and append-only decision log
scope:
  - "docs/**"
  - "AGENTS.md"
  - "README.md"
  - ".agents/skills/agent-notes/**"
  - ".agents/notes/**"
decided: 2026-12-27
supersedes: []
---

# Structured docs tree with internals and append-only decision log

## Problem

`.agents/notes/implemented/` (55 files) was date-stamped like a log, but `.agents/skills/agent-notes/SKILL.md` and `scripts/agent_notes.py` treated landed notes as living present-tense documentation requiring `archived/` + bidirectional `superseded_by` maintenance. Meanwhile, `docs/` kept 11 unrelated files flat at its root with no dedicated home for living subsystem implementation details.

## Decision

1. **Structured `docs/` hierarchy:**
   - Reorganized `docs/` into `specs/` (`architecture.md`, `scripting.md`, `promotion.md`), `internals/` (`input-pipeline.md`, `ink-pipeline.md`, `render-caching.md`, `script-runtime.md`), `guides/` (`development.md`, `upstream-updates.md`), `planning/` (`roadmap.md`, `problems.md`), `history/` (`changelog.md`, `history.md`), `references/` (`codemode.md`), and `reports/` (`render-pipeline.html`, `wheel-zoom-fix-audit.html`), with `docs/AGENTS.md` and `docs/index.md` at root.
   - Authored four focused living `docs/internals/*.md` documents covering Layer-1/Layer-2 input (`PointerGestureRecognizer`, `InputStateMachine`, `Keymap`), ink pipeline (streamline filter, midpoint Bézier, prefix-stable streaming LOD, `1024×1024` tiling, undo/redo), rendering/caching (`host_draw` order, `Style.scale` O(1) world transform, `InkPrimCache`/`GridPrimCache`/`RenderPlanCache`, `View.begin_memo`), and script runtime (`vendor/psychoscript/` zero-clone take/return bridge, `@rune/ui`, per-Element node VMs, virtual-clock pause/wake, reload generation transactions).
2. **Dated + categorized append-only decision log (`.agents/notes/` + `agent-notes` skill):**
   - Retired `archived/` and `superseded_by` from `SKILL.md`, `templates/note.md`, and `scripts/agent_notes.py` (keeping `superseded_by` accepted as an optional legacy field for older entries).
   - Moved the 2 previously archived notes (`2026-12-22-rune-lockstep-pin.md`, `2026-12-25-node-vm-virtual-clock-scheduler-drift.md`) into `implemented/` with `status: implemented`.
   - Defined `implemented/<category>/yyyy-mm-dd-topic.md` as an immutable point-in-time engineering log capturing problem, decision + key implementation details, rejected alternatives, and consequences/verification.
3. **Link alignment:** updated `AGENTS.md`, `README.md`, `docs/AGENTS.md`, `docs/index.md`, and all affected relative links across `docs/**` and `.agents/notes/**`.

## Alternatives considered

- **Flat `.agents/notes/log/yyyy-mm-dd-topic.md` without category folders** — strongest case: single chronological folder. Rejected because keeping both date and category folders (`implemented/<category>/yyyy-mm-dd-topic.md`) preserves fast topic filtering.
- **Keep `docs/` flat and embed implementation details inside `architecture.md`** — strongest case: zero file moves. Rejected because it re-bloats `architecture.md` and mixes specs, guides, planning, and history.

## Consequences

- **Benefit:** Clear separation between living current-state documentation (`docs/specs/`, `docs/internals/`, `docs/guides/`, `docs/planning/`) and immutable dated+categorized engineering decision logs (`.agents/notes/implemented/`), with deep subsystem implementation details documented concisely.
- **Cost / trade-off:** One-time mechanical relative-link repair across 28 existing Markdown files (including 5 relative links inside `docs/history/history.md`).
- **Verification:** `check_repo.py --root . --notes --diff-check` passed with 0 errors across all 77 Markdown files and all decision notes.
