---
status: implemented
category: process
topic: full retrospective of feat/config-plugins branch
scope:
  - "."
decided: 2026-12-30
supersedes: []
---

# Full retrospective of feat/config-plugins branch

## Problem
The branch combined config-driven extensions, an extensions manager panel, and supporting docs. Several process and implementation mistakes occurred along the way; this note records them so future branches avoid repeating them.

## Decision
Lessons:
1. Wrote proposals/changelog entries before implementation and verification; corrected by moving notes to implemented only after tests pass.
2. Did not test PsychoScript files in a runnable host before claiming success; trailing heredoc artifacts (`EOF`, `echo written`) and an unhoisted `onToggle()` reference shipped in the extension.
3. Over-scoped the extensions manager (add/remove/persist) without a prior approved proposal; recorded post-hoc.
4. Required `std.sys.Fs`/`Clock`/`Process`/`Env` on `execute_command_at_depth`, which would have forced service wiring through many callers/tests; fixed by queuing pending operations and applying them in `poll_watch_at`.
5. Broadly added `std.sys.SystemProcess`/`std.sys.SystemEnv` to test `provide` blocks instead of preferring service-free entry points.
6. Assumed `w: "fill"` would work for `ui.box` inside `ui.morphPanel` bodies; it collapsed, requiring a derived width (`panelWidth - 2 * padX`).
7. Left temporary auto-open and debug overlays in the extension while rendering screenshots; reverted before landing.
8. Did not use the playground staging area for agent-authored scripts; relied on ad-hoc headless renders.

## Alternatives considered
- Leaving reflection only in conversation: rejected, because decisions must be durable.
- Editing old notes: rejected, because implemented notes are immutable; a new note is correct.

## Consequences
Benefits: future branches have a concrete checklist of pitfalls.
Costs: additional note overhead.
Verification: repo-checks and agent-notes validation passed.
