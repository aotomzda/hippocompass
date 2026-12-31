---
status: proposed
category: process
topic: "independent-agent-dx-bootstrap-repo"
scope:
  - ".agents/skills/**"
  - "docs/**"
  - "AGENTS.md"
  - "README.md"
decided: 2026-12-31
supersedes: []
---

# Independent agent-dx bootstrap repo

## Problem

The documentation/DX bootstrap kit (`.agents/skills/docs-bootstrap/`, `agent-notes/`, `repo-checks/`, including universal AGENTS/README/docs templates) lives inside this repository. The user requested (1) making the documentation bootstrap an independent repo, and (2) including universal `AGENTS.md` and `README.md` in that bootstrap. User approved this proposal direction on 2026-12-31.

## Decision

Extract the reusable DX kit into a standalone, versioned, agent-agnostic `agent-dx` repo and consume it in projects via pinned vendoring.

- **New repo contents:** `.agents/skills/{docs-bootstrap,agent-notes,repo-checks}` (SKILL.md + scripts + templates), top-level `README.md`, `LICENSE`, optional `VERSION`, optional `scripts/sync-agent-dx.sh`.
- **Universal vs project-owned:** kit owns workflow rules, knowledge model, docs/notes layout, validation/bootstrap scripts, and `AGENTS.md`/`README.md`/docs templates with explicit placeholders (`{{PROJECT_NAME}}`, `{{PROJECT_SUMMARY}}`, commands, invariants/boundaries, key links). Projects own `.agents/notes/*`, `docs/**` content, and filled-in `AGENTS.md`/`README.md`.
- **Consumption:** new repos run `bootstrap_docs.py` against a target (idempotent, no overwrite unless `--force`). Existing repos vendor a pinned snapshot into `.agents/skills/` and record provenance in `.agents/skills/VENDORED.txt` (`source`, `ref` tag/commit, `synced`, `skills`). Sync copies only the three skill dirs; never touches `.agents/notes/`, `docs/`, `AGENTS.md`, or `README.md`.
- **Versioning:** semver tags + changelog in kit repo; breaking template/layout changes = major bump with migration notes. Scripts remain stdlib-only.
- **Hippocompass migration (when implemented):** create `agent-dx` from current skill dirs; replace local skills with pinned vendored snapshot + manifest; add source/pin note in docs; verify with `python3 .agents/skills/repo-checks/scripts/check_repo.py --root . --notes`.

## Alternatives considered

- **Git submodule for `.agents/skills`** — strongest case: exact upstream pin with no copy. Rejected because: adds contributor friction/clone footguns for a small stdlib-only kit.
- **`git subtree`** — strongest case: pinned and in-tree without submodule UX. Rejected because: noisier history/ops than a small vendoring script for three directories.
- **Copy-paste per project with no pin/manifest** — strongest case: simplest. Rejected because: drift becomes invisible and upgrades are ad hoc.
- **Package/CLI distribution** — strongest case: installable UX. Rejected because: unnecessary dependency/runtime surface for stdlib scripts and Markdown templates.

## Consequences

- **Benefit:** one versioned source of truth for the DX kit; projects stay self-contained/offline; universal AGENTS/README baselines are reusable without losing project-specific invariants.
- **Cost / trade-off:** template updates require manual merge into project-owned AGENTS/README; vendoring adds a small sync/manifest maintenance step.
- **Verification:** after implementation, `repo-checks --notes` passes in both repos; bootstrap dry-run/create works on a clean temp repo; Hippocompass build/lint/tests remain unaffected (no host code change).
