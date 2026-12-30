---
name: agent-notes
description: Dated, categorized engineering decision log under .agents/notes/ — how to classify, draft proposals, retrieve relevant history, and record immutable implemented/rejected log entries. Use when planning a non-trivial change, checking a change against past decisions, or landing a proposal.
---

# Agent Notes

Decision notes are a dated, categorized **engineering decision log** sitting beside the code: they record the **why** and **key implementation details** behind non-trivial changes (problem, chosen decision, alternatives rejected, and consequences/verification). Living current-state documentation lives in `docs/`; `.agents/notes/implemented/` is an immutable point-in-time log.

## Directory taxonomy

~~~
.agents/notes/
  proposed/<category>/yyyy-mm-dd-topic.md      # drafted by planner; not yet approved/implemented
  implemented/<category>/yyyy-mm-dd-topic.md   # immutable point-in-time log of landed decisions
  rejected/<category>/yyyy-mm-dd-topic.md      # user said no; do not repeat without new reasons
~~~

Categories (do not invent new ones):

- `feature` — user-visible capability and product choices.
- `bug-fix` — defect fixes or post-incident architectural gaps.
- `simplification` — deletion-only cleanup, reducing surface area, behavior-preserving refactors.
- `architecture` — module organization, boundaries, ownership, dependencies, contracts.
- `process` — tooling, verification, release, or workflow around the code.
- `testing` — test strategy, layering, acceptance approach.

Rules:

- The folder encodes state (`proposed/`, `implemented/`, `rejected/`). There is **no global INDEX.md** and **no `archived/` folder**.
- One decision per note. Keep each note small, atomic, and bounded in scope.
- `implemented/` entries are **immutable append-only log records**—never rewrite old entries to match later refactors. When a later decision changes direction, append a new dated log entry (optionally listing the earlier note in `supersedes`).

## Frontmatter (the index)

Every note starts with YAML frontmatter. Agents find relevant notes by matching `scope` paths and category/topic with grep or `scripts/agent_notes.py query`, then read only the matches.

~~~
---
status: proposed            # proposed | implemented | rejected
category: architecture      # one of the six categories above
topic: cross-plugin messaging
scope:                      # paths/globs this decision touched; be precise
  - "src/input.blood"
  - "src/host.blood"
decided: 2026-12-27         # yyyy-mm-dd
supersedes: []              # optional prior note paths replaced by this decision
---
~~~

(`superseded_by` is retired; older log entries that still carry it remain valid read-only history.)

## Fixed body sections

Use exactly these four sections, in this order:

~~~
# <Short decision title>

## Problem
What situation or constraint required a decision. For a proposal, state the
user's literal request and the boundary of allowed scope.

## Decision
What will be done (while proposed) or what was decided and key implementation
details/invariants (once landed in implemented/). Keep it specific and compact.

## Alternatives considered
The options that were rejected. For each, first state its strongest case, then
why it was rejected. Include considered additions outside the request here
rather than implementing them.

## Consequences
Both benefits and costs/trade-offs. A decision with no stated cost is
suspect. When implemented, record actual trade-offs and verification results.
~~~

Content hygiene:

- Small, scoped, and specific; link `docs/` or code instead of duplicating living specs.
- `implemented/` entries are point-in-time engineering log records (past tense is natural); living current-state contracts belong in `docs/specs/` and `docs/internals/`.
- Never rewrite an old `implemented/` entry when later changes evolve the code; append a new dated entry instead.

## When a note is required

Only non-trivial changes get notes: user-visible behavior/flow/defaults/edge cases; architecture or cross-file contracts; process/tooling; testing strategy; persistent, network, or configuration formats; or a decision a future maintainer would revisit. When unsure, treat it as non-trivial.

Trivial changes (style/format-only, version bumps, behavior-preserving mechanical edits, routine CRUD) skip notes but still require explicit user approval of their lightweight scope.

## Retrieval protocol (do not load the whole corpus)

Before planning or reviewing, retrieve only notes relevant to the current scope:

1. Narrow by state: `implemented/` for past decisions on these files; `proposed/` for in-flight drafts; `rejected/` for paths already declined.
2. Narrow by category and match `scope` paths from the changed files.
3. Read only the 1–3 matching notes (or a few more if scope is genuinely wide). Cite the ones that constrain the work.

## Lifecycle

1. **Proposed** — align in discussion first; write `proposed/<category>/yyyy-mm-dd-topic.md` with `status: proposed`. Revise while aligning.
2. **Approved** — user explicitly approves the proposal. Execution may proceed.
3. **Implemented** — after verification passes, update the note with final decision + key implementation details and verification results, set `status: implemented`, and move it to `implemented/<category>/`. Attach concrete verification evidence (commands and results, renders) before flipping; do not flip on intent alone. Once landed, treat it as an immutable log entry.
4. **Rejected** — if the user explicitly rejects a written proposal, move it to `rejected/<category>/`, set `status: rejected`, and record the reason given.

If execution is blocked, leave the proposal in `proposed/`; do not flip it.

## Optional advisory helpers

The bundled stdlib-only Python 3 helper `scripts/agent_notes.py` provides:
- `query` — compact lookup by `--status`, `--category`, `--scope PATH`, and `--topic`.
- `scaffold` — create a note skeleton from `templates/note.md` under `.agents/notes/proposed/<category>/`.
- `validate` — advisory checks for frontmatter/enums, folder/filename taxonomy, one H1 and the fixed four sections, no global `INDEX.md`/empty placeholder directories, relative links/anchors, and `supersedes` paths.

## Templates

See `templates/note.md` beside this skill for a copyable skeleton.
