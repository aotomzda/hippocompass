# Project agent guide

This file is the project's concise always-on agent rule set. Replace this
skeleton with project-specific instructions and keep it short.

## Scope and approval

- Do exactly what the user asked; literal request only. Propose additions
  instead of implementing them. Non-trivial changes need alignment, a
  `proposed/` note, and explicit user approval before implementation; record
  decisions with the `agent-notes` skill.
- Project rules in this file are guidance for this project's conventions. On
  conflict with a contributor's global `AGENTS.md`, project rules take
  precedence as guidance only; OpenCode combines global and project
  instructions rather than replacing the global file.

## Decision notes

- Record non-trivial decisions under `.agents/notes/` following the
  `agent-notes` skill: status folders `proposed/`, `implemented/`, `rejected/`,
  and `archived/`, and six categories (`feature`, `bug-fix`, `simplification`,
  `architecture`, `process`, `testing`). There is no global `INDEX.md`; find
  notes by status/category and frontmatter `scope`.
- Keep docs current facts, link rather than duplicate, and preserve historical
  artifacts.

## Agents and skills

- Project agents live in `.opencode/agents/`; project skills live in
  `.opencode/skills/` (for example `agent-notes` and `repo-checks` with their
  bundled scripts/templates).
- Project configuration lives in `.opencode/opencode.jsonc`. Generated live
  files stay local/untracked unless the project chooses to commit them.
- Optional advisory helper CLIs live beside their skills, for example
  `.opencode/skills/agent-notes/scripts/agent_notes.py` and
  `.opencode/skills/repo-checks/scripts/check_repo.py`.

## Project rules

<!-- Add project-specific invariants and conventions. -->

## Verification

<!-- Replace with the exact commands this project requires. -->

```bash
<project verification commands>
```
