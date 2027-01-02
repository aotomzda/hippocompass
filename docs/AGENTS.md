# Docs instructions

Applies to `docs/` and documentation Markdown edits.

- Write current facts in present tense: how the repository behaves now, not plans or history.
- Keep implemented behavior separate from deferred/roadmap items. Do not describe unimplemented features as current behavior.
- Put decision rationale, rejected alternatives, and point-in-time trade-offs in the immutable decision log under `.agents/notes/`; link them instead of duplicating rationale in `docs/`.
- Respect the `docs/` layout:
  - `docs/specs/` — living system contracts and boundaries (`architecture.md`, `scripting.md`, `promotion.md`).
  - `docs/internals/` — focused living implementation details per core subsystem (`input-pipeline.md`, `ink-pipeline.md`, `render-caching.md`, `script-runtime.md`).
  - `docs/guides/` — operational and contributor guides (`development.md`, `upstream-updates.md`).
  - `docs/planning/` — forward-looking roadmap and current open problems (`roadmap.md`, `problems.md`).
  - `docs/history/` — forward-going changelog (`changelog.md`) and completed milestone history (`history.md`, byte-identical).
  - `docs/references/` and `docs/reports/` — design references and static HTML reports (`wheel-zoom-fix-audit.html` stays byte-identical).
- Update `docs/index.md` and affected relative links when adding, moving, or removing docs.
- Mechanical alignment to an already-approved change (changelog entry, current-fact sync, link/anchor repair, note transition) is authorized by that change's approval; substantive doc changes require separate approval.
- Before finishing docs edits, validate with `python3 .agents/skills/repo-checks/scripts/check_repo.py --root . --notes --diff-check`.
- `.agents/skills/{docs-bootstrap,agent-notes,repo-checks}` are vendored from `agent-dx` (provenance pinned in `.agents/skills/VENDORED.txt`); do not edit them ad hoc here without syncing back to `agent-dx`.
