---
status: implemented
category: process
topic: Generic docs-bootstrap skill for new project documentation
scope:
  - ".agents/skills/docs-bootstrap/**"
  - "AGENTS.md"
  - "docs/history/changelog.md"
decided: 2026-12-27
supersedes: []
---

# Generic docs-bootstrap skill for new project documentation

## Problem

Needed a reusable, project- and agent-agnostic skill capturing the slim `AGENTS.md`/`README.md`, structured `docs/` (`specs/`, `internals/`, `guides/`, `planning/`, `history/`), and immutable dated+categorized `.agents/notes/` decision-log layout so any new repository can be bootstrapped cleanly.

## Decision

Added `.agents/skills/docs-bootstrap/` beside `agent-notes` and `repo-checks`:

1. **`SKILL.md`:** defines the target layout, design principles (slim root files, agent-agnostic `.agents/`, separation of living `docs/` from immutable `.agents/notes/` decision logs), and non-overwriting bootstrap workflow.
2. **`templates/`:** 10 minimal, generic Markdown skeletons (`AGENTS.md`, `README.md`, `docs-AGENTS.md`, `docs-index.md`, `specs-architecture.md`, `internals-subsystem.md`, `guides-development.md`, `planning-roadmap.md`, `planning-problems.md`, `history-changelog.md`) with zero project- or agent-specific coupling.
3. **`scripts/bootstrap_docs.py`:** stdlib-only Python 3 CLI (`--root`, `--name`, `--summary`, `--date`, `--include-internals-example`, `--dry-run`, `--force`) that renders templates into any target directory and skips existing files by default.
4. Listed `.agents/skills/docs-bootstrap/SKILL.md` in `AGENTS.md` and recorded the addition in `docs/history/changelog.md`.

## Alternatives considered

- **Markdown-only `SKILL.md` with no templates or helper script** — strongest case: smallest footprint. Rejected because templates and a safe non-overwriting stdlib scaffolder prevent drift across bootstrapped repos and match `agent-notes` and `repo-checks`.
- **Machine-local `~/.gemini/config/` installation only** — strongest case: immediately global on one host. Rejected because versioning under `.agents/skills/docs-bootstrap/` stays agent-agnostic and portable across any coding agent.

## Consequences

- **Benefit:** Any new project can be bootstrapped in seconds with a validated, slim, agent-agnostic documentation and DX layout.
- **Cost / trade-off:** Adds one small self-contained skill directory (`.agents/skills/docs-bootstrap/`) with a stdlib-only Python helper.
- **Verification:** Scaffolder tested in a temp directory (`--include-internals-example` + skip-on-rerun) with `check_repo.py` passing (`10 Markdown file(s) checked`); repo-wide `check_repo.py --root . --exclude 'scripts/archive/**' --notes --diff-check` and `agent_notes.py validate` pass.
