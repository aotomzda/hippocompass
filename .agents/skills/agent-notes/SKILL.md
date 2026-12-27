---
name: agent-notes
description: Decision notes under .agents/notes/ — how to classify, write, retrieve, supersede, and transition bounded decision records. Use when planning a non-trivial change, checking a change against past decisions, or moving/archiving notes.
---

# Agent Notes

Decision notes record the **why** behind non-trivial changes: the problem, the
chosen decision, alternatives considered, and consequences. They sit beside
code in the repository and travel with it. This skill defines their format,
lifecycle, and how agents retrieve only the small set relevant to their task.

## Directory taxonomy

~~~
.agents/notes/
  proposed/<category>/yyyy-mm-dd-topic.md      # drafted by planner; not yet approved/implemented
  implemented/<category>/yyyy-mm-dd-topic.md   # landed and in force
  rejected/<category>/yyyy-mm-dd-topic.md      # user said no; do not repeat without new reasons
  archived/<category>/yyyy-mm-dd-topic.md      # superseded old decisions; read-only history
~~~

Categories (do not invent new ones):

- `feature` — user-visible capability and product choices.
- `bug-fix` — defect fixes or post-incident architectural gaps.
- `simplification` — deletion-only cleanup, reducing surface area, behavior-preserving refactors.
- `architecture` — module organization, boundaries, ownership, dependencies, contracts.
- `process` — tooling, verification, release, or workflow around the code.
- `testing` — test strategy, layering, acceptance approach.

Rules:

- The folder encodes state. There is **no global INDEX.md**; it causes merge
  conflicts under parallel work and invites loading everything into context.
- One decision per note. Keep each note small, atomic, and bounded in scope.
  If a note needs two decisions or keeps growing, split it into scoped notes and
  link them.
- Planner writes only under `proposed/`. Executor owns transitions out of
  `proposed/` and all edits to `implemented/`, `rejected/`, and `archived/`.

## Frontmatter (the index)

Every note starts with YAML frontmatter. This metadata is the index: agents
find relevant notes by matching `scope` paths and category/topic with grep and
their file tools, then read only the matches.

~~~
---
status: proposed            # proposed | implemented | rejected | archived
category: architecture      # one of the six categories above
topic: cross-plugin messaging
scope:                      # paths/globs this decision governs; be precise
  - "packages/core/session/**"
  - "packages/plugin/**"
decided: 2026-07-26         # yyyy-mm-dd
supersedes: []              # note paths this decision replaces (if any)
superseded_by: []           # note paths that replace this one (if any)
---
~~~

Keep `scope` accurate when a note moves to `implemented/`: it is how the
planner and reviewer find constraints that apply to the files they touch.

## Fixed body sections

Use exactly these four sections, in this order:

~~~
# <Short decision title>

## Problem
What situation or constraint required a decision. For a proposal, state the
user's literal request and the boundary of allowed scope.

## Decision
What is chosen (or what will be done, while proposed). When implemented, write
only current facts in present tense — describe how the system is now.

## Alternatives considered
The options that were rejected. For each, first state its strongest case, then
why it was rejected. Include considered additions outside the request here
rather than implementing them.

## Consequences
Both benefits and costs/trade-offs. A decision with no stated cost is
suspect. When implemented, state actual consequences, not hopes.
~~~

Content hygiene:

- Small, scoped, and specific; no history essays, no hand-copied API lists, no
  filler, no "previously / now / no longer" in implemented notes (those belong
  to archived history or the discussion).
- State only what already happened in implemented notes; no proposal-style
  "we will" or "maybe". Alternatives still explain what was not chosen.
- Link related notes, code, or docs instead of duplicating them.
- Never rewrite an old decision to match a new one. If replaced, archive it
  and link both directions with `supersedes` / `superseded_by`.

## When a note is required

Only non-trivial changes get notes. A change is non-trivial when it touches
any of: user-visible behavior/flow/defaults/edge cases; architecture or
cross-file contracts; process/tooling; testing strategy; persistent, network,
or configuration formats; or a decision a future maintainer would revisit.
When unsure, treat it as non-trivial.

Trivial changes (style/format-only, version bumps, behavior-preserving
mechanical edits, routine CRUD) skip notes but still require explicit user
approval of their lightweight scope.

## Retrieval protocol (do not load the whole corpus)

Before planning or reviewing, retrieve only notes relevant to the current
scope:

1. Narrow by state: `implemented/` for constraints in force; `proposed/` for
   in-flight drafts; `rejected/` for paths already declined.
2. Narrow by category and match `scope` paths from the changed files (grep
   the frontmatter `scope` entries for those paths/modules).
3. Grep topic terms if needed.
4. Read only the 1–3 matching notes (or a few more if the scope is genuinely
   wide). Cite the ones that constrain the work. Do not paste unrelated notes
   into context.

- **Planner:** check relevant `implemented/` constraints and `rejected/`
  paths before proposing. A proposal that conflicts with an implemented decision
  or repeats a rejected approach must say so explicitly; to overturn a prior
  decision, set `supersedes` and explain why the old reasons no longer hold.
- **Reviewer:** find notes whose `scope` covers the changed files. Verify the
  diff obeys their Decision and Constraints unless the approved proposal
  explicitly supersedes them. A violation is an issue.
- **Executor:** do not change approved scope from notes; only perform required
  transitions and supersede/archive housekeeping at integration.

## Lifecycle

1. **Proposed** — planner and user align in discussion first; only then does
   the planner write `proposed/<category>/yyyy-mm-dd-topic.md` with
   `status: proposed`. The planner may revise it while aligning; if the
   approved scope changes, it goes back to the user for fresh explicit
   approval.
2. **Approved** — user explicitly approves the scope/proposal through primary.
   Executor may now execute against it.
3. **Implemented** — after integration, verification, and final check pass,
   executor updates the note to present-tense facts, sets `status: implemented`,
   and moves it to `implemented/<category>/` with the landed change.
4. **Rejected** — if the user explicitly rejects a written proposal, executor
   moves it to `rejected/<category>/`, sets `status: rejected`, and records
   the reason given.
5. **Archived** — when a newer decision replaces an old implemented note,
   executor moves the old note to `archived/<category>/`, sets
   `status: archived`, and links `supersedes`/`superseded_by`. Archived
   notes are read-only history; never rewrite their conclusions.

If execution is blocked, leave the proposal in `proposed/`; do not flip it.
Learnings from the blocker are discussed with the planner and become new
requests through approval before docs or notes are changed.

## Optional advisory helpers

The bundled stdlib-only Python 3 helper `scripts/agent_notes.py` provides:
- `query` — compact lookup by `--status`, `--category`, `--scope PATH`, and `--topic`.
- `scaffold` — create a note skeleton from `templates/note.md` under `.agents/notes/proposed/<category>/`; it refuses overwrite/path escape and never invents rationale.
- `validate` — advisory checks for frontmatter/enums, folder/filename taxonomy, one H1 and the fixed four sections, no global `INDEX.md`/empty placeholder directories, relative links/anchors, and `supersedes`/`superseded_by` paths.

Use `--help` for options. Output is compact and bounded by default (`--limit`); `--json` and `--verbose` are opt-in. `query`, `validate`, and `scaffold --stdout` are read-only; only `scaffold` writes, and only in `proposed/`. Helpers are advisory: reviewer/executor judgment and the approval gate remain authoritative.

## Templates

See `templates/note.md` beside this skill for a copyable skeleton.
