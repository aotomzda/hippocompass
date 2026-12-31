# {{PROJECT_NAME}} agent guide

Agent-agnostic working rules for {{PROJECT_NAME}}. Detailed contracts and implementation details live in `docs/`; do not duplicate them here.

## Workflow and scope

- **Literal scope & approval gate:** Do only what the user asked; propose additions instead of implementing them. Non-trivial changes require alignment, a `proposed/` note, and explicit user approval before implementation; record decisions with `agent-notes` (`.agents/skills/agent-notes/SKILL.md`).
- **Mechanical doc alignment:** Updates strictly entailed by an already-approved change (changelog entry, current-fact sync in `README.md`/`docs/**`/`AGENTS.md`, link/anchor repairs, required note transitions) are authorized by that change's approval. Report them and add no new rules, rationale, or unimplemented claims.
- **Testing boundary:** Code changes must pass the project's build, lint, and test commands below before landing.
- **Knowledge model:** `AGENTS.md` is the concise always-on rule set; `docs/` holds living current-state documentation (`specs/`, `internals/`, `guides/`, `planning/`, `references/`; see [docs/AGENTS.md](docs/AGENTS.md)); `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md` (`proposed/`, `implemented/`, `rejected/`) is an immutable dated+categorized engineering decision log (frontmatter `scope` is the index; no global `INDEX.md`). Validate docs/notes with `repo-checks` (`.agents/skills/repo-checks/SKILL.md`).

## Core invariants

- **Architecture:** See [docs/specs/architecture.md](docs/specs/architecture.md).
- **Deferred work:** Do not wire or claim unimplemented items listed in [docs/planning/roadmap.md](docs/planning/roadmap.md).

## Commands (repo root)

```bash
# Replace with project build, lint, test, and run commands
```

## Docs and skills

- [README.md](README.md) · [docs/index.md](docs/index.md) · [specs](docs/specs/architecture.md) · [guides](docs/guides/development.md) · [planning](docs/planning/roadmap.md) · [changelog](docs/history/changelog.md)
- Skills: `.agents/skills/agent-notes/SKILL.md` · `.agents/skills/repo-checks/SKILL.md` · `.agents/skills/docs-bootstrap/SKILL.md`
