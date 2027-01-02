---
status: implemented
category: process
topic: "independent-agent-dx-bootstrap-repo"
scope:
  - ".agents/skills/**"
  - "docs/AGENTS.md"
  - "docs/history/changelog.md"
  - "README.md"
decided: 2026-12-31
supersedes: []
---

# Independent agent-dx bootstrap repo

## Problem

The documentation/DX bootstrap kit (`.agents/skills/docs-bootstrap/`, `agent-notes/`, `repo-checks/`, including universal AGENTS/README/docs templates) lived inside this repository. The user requested (1) making the documentation bootstrap an independent repo, and (2) including universal `AGENTS.md` and `README.md` in that bootstrap. The user approved this direction on 2026-12-31 and requested full implementation (auto-approved) on 2027-01-02.

## Decision

Extracted the reusable DX kit into a standalone, versioned, agent-agnostic `agent-dx` repository at `/content/agent-dx` and vendored the pinned `v0.1.0` snapshot back into Hippocompass:

- **Standalone repo (`/content/agent-dx`, branch `main`, tag `v0.1.0`, commit `448c89ebbabc1a3d39060c561eeb9966aba2ce7e`):**
  - `.agents/skills/{docs-bootstrap,agent-notes,repo-checks}` (SKILL.md + stdlib-only Python scripts + universal templates with `{{PROJECT_NAME}}`, `{{PROJECT_SUMMARY}}`, `{{DATE}}` placeholders).
  - Top-level `README.md`, `CHANGELOG.md`, `VERSION` (`0.1.0`), `LICENSE` (MIT), and `scripts/sync-agent-dx.sh`.
  - Git remote configured as `git@github.com:aotomzda/agent-dx.git` (not yet created on GitHub; `gh` is not logged in, so committed and tagged locally for push once the remote repository exists).
- **Universal vs. project-owned:** `scripts/sync-agent-dx.sh` copies only the three skill directories and writes `.agents/skills/VENDORED.txt` (`source`, `ref`, `commit`, `synced`, `skills`); it never modifies `.agents/notes/`, `docs/`, `AGENTS.md`, or `README.md`.
- **Hippocompass migration:** ran `/content/agent-dx/scripts/sync-agent-dx.sh /content/hippocompass` to record `.agents/skills/VENDORED.txt` (`v0.1.0`, `448c89eb`), and added concise source/pin notes in `README.md`, `docs/AGENTS.md`, and `docs/history/changelog.md`.

## Alternatives considered

- **Git submodule for `.agents/skills`** — strongest case: exact upstream pin with no copy. Rejected because: adds contributor friction/clone footguns for a small stdlib-only kit.
- **`git subtree`** — strongest case: pinned and in-tree without submodule UX. Rejected because: noisier history/ops than a small vendoring script for three directories.
- **Copy-paste per project with no pin/manifest** — strongest case: simplest. Rejected because: drift becomes invisible and upgrades are ad hoc.
- **Package/CLI distribution** — strongest case: installable UX. Rejected because: unnecessary dependency/runtime surface for stdlib scripts and Markdown templates.

## Consequences

- **Benefit:** one versioned source of truth for the DX kit; projects stay self-contained/offline; universal `AGENTS.md`/`README.md` baselines are reusable without losing project-specific invariants.
- **Cost / trade-off:** template updates require manual merge into project-owned `AGENTS.md`/`README.md`; vendoring adds a small sync/manifest maintenance step; remote `aotomzda/agent-dx` still needs to be created and pushed by the user.
- **Verification:**
  - `python3 /content/agent-dx/.agents/skills/repo-checks/scripts/check_repo.py --root /content/agent-dx` -> `OK: 5 Markdown file(s) checked`.
  - Clean temp `bootstrap_docs.py` (`--dry-run` and real run) + `check_repo.py --root "$TMP"` -> `OK: 9 created, 0 skipped`, `OK: 9 Markdown file(s) checked` (note: `--notes` requires a project to create `.agents/notes/` when recording its first decision, preserving no empty placeholder dirs).
  - `python3 .agents/skills/repo-checks/scripts/check_repo.py --root . --notes --diff-check` in Hippocompass -> `OK`. No host Blood code changed.
