# Docs instructions

Applies to `docs/` and documentation Markdown edits.

- Write current facts in present tense: how the repository behaves now, not plans or history.
- Keep implemented behavior separate from deferred/roadmap items. Do not describe unimplemented features as current behavior.
- Put rationale, rejected alternatives, and costs in decision notes under `.agents/notes/`; link them instead of copying rationale into docs.
- Link, do not duplicate: `docs/architecture.md`, `docs/scripting.md`, `README.md`, and `docs/index.md` own their scopes; prefer relative links over repeating contract detail.
- Update `docs/index.md` and all affected links when adding, moving, or removing docs.
- Preserve historical artifacts without rewriting them: `docs/reports/wheel-zoom-fix-audit.html` and `scripts/archive/workspace-controller/{README.md,init.js}` are evidence/reference snapshots (archive is non-live) and stay byte-identical unless the task explicitly changes history policy. Completed milestone history lives in `docs/history.md`; changes are recorded in `docs/changelog.md`.
- Do not reintroduce separate target-design status documents. Current behavior belongs in architecture/scripting, current open problems in `docs/problems.md`, deferred/next items in `docs/roadmap.md`, and decisions in `.agents/notes/`.
- Current open problems belong in `docs/problems.md`, distinct from current behavior, roadmap deferrals/open rationale questions, and decision notes; keep entries as current observations and remove resolved entries with a changelog record (plus a decision note when non-trivial).
- For a non-trivial behavior/process decision, add or update the relevant note in `.agents/notes/` using the `agent-notes` skill format, status folders, and categories. There is no global note index; frontmatter `scope` is the index.
- Mechanical alignment to an already-approved change (its changelog entry, current-fact sync, index/link repair, or required note transition) is authorized by that change's approval; keep it factual and strictly entailed, report it, and do not add new rules, rationale, or unimplemented claims. Substantive doc changes still need separate approval.
- Before finishing docs edits, check relative links/anchors, code fences, trailing whitespace, and final newlines.
