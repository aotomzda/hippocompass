---
status: implemented
category: process
topic: extension development experience improvements
scope:
  - "scripts/extensions/"
  - "docs/guides/extensions.md"
  - "docs/guides/development.md"
  - ".agents/skills/agent-notes/SKILL.md"
decided: 2026-12-30
supersedes: []
---

# Extension development experience improvements

## Problem
New agents working on extensions repeatedly hit the same pitfalls: trailing shell artifacts in scripts, unhoisted function references, `w: "fill"` collapse, service-wiring churn, and writing docs before testing. The current docs mention some pitfalls but lack a copyable template, a smoke-test command, and a syntax gate.

## Decision
Implement the following DX improvements:
1. Add `scripts/extensions/_template/init.js` with correct patterns.
2. Add `scripts/dev/render-extension.sh` to mount an extension and capture a headless PNG.
3. Add `node --check` over `scripts/**/*.js` to verification docs and (optionally) a pre-commit hook.
4. Document the pending-operation queue pattern and playground-first workflow in `docs/guides/extensions.md`.
5. Update `.agents/skills/agent-notes/SKILL.md` to require verification evidence before flipping to implemented.

## Alternatives considered
- Relying on existing docs only: rejected, because the pitfalls persisted.
- Adding a full test harness in Blood: rejected, headless render is sufficient and cheaper.

## Consequences
Benefits: fewer broken scripts, faster feedback, clearer process.
Costs: additional template/script/docs maintenance.
Verification: added template, smoke script, docs, skill update; `node --check scripts/extensions/_template/init.js` passed; repo-checks validated docs/notes.
