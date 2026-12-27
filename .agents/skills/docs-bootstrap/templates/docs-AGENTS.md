# Docs instructions

Applies to `docs/` and documentation Markdown edits.

- Write current facts in present tense: how the repository behaves now, not plans or history.
- Keep implemented behavior separate from deferred/roadmap items. Do not describe unimplemented features as current behavior.
- Put decision rationale, rejected alternatives, and point-in-time trade-offs in the immutable decision log under `.agents/notes/`; link them instead of duplicating rationale in `docs/`.
- Respect the `docs/` layout:
  - `docs/specs/` — living system contracts and boundaries (`architecture.md`, ...).
  - `docs/internals/` — focused living implementation details per core subsystem.
  - `docs/guides/` — operational and contributor guides (`development.md`, ...).
  - `docs/planning/` — forward-looking roadmap (`roadmap.md`) and current open problems (`problems.md`).
  - `docs/history/` — forward-going changelog (`changelog.md`) and completed milestone history.
  - `docs/references/` and `docs/reports/` — external design references and static reports.
- Update `docs/index.md` and affected relative links when adding, moving, or removing docs.
- Mechanical alignment to an already-approved change (changelog entry, current-fact sync, link/anchor repair, note transition) is authorized by that change's approval; substantive doc changes require separate approval.
- Before finishing docs edits, check relative links/anchors, code fences, trailing whitespace, and final newlines (e.g. via `repo-checks`).
