---
status: proposed
category: process
topic: mechanical doc alignment for approved changes
scope:
  - ".agents/notes/proposed/process/2026-12-24-mechanical-doc-alignment.md"
  - ".agents/notes/implemented/process/2026-12-24-mechanical-doc-alignment.md"
  - "AGENTS.md"
  - "docs/AGENTS.md"
decided: 2026-12-24
supersedes: []
superseded_by: []
---

# Mechanical doc alignment for approved changes

## Problem

The current rule requires doing exactly the literal request, treating non-trivial changes as needing alignment, a proposed note, and explicit approval, and recording decisions under `.agents/notes/`. That makes undocumented mechanical consequences of an approved change look like out-of-scope additions requiring a separate approval round.

The motivating case was the node-kinds feature docs update: it covered `docs/architecture.md`, `docs/scripting.md`, `docs/roadmap.md`, and `AGENTS.md`, but missed `docs/changelog.md` and `README.md`, requiring follow-up approvals (`README.md` landed as its own scope and `docs/changelog.md` became a follow-up in the node-kinds scope). Mechanical doc consequences of a landed change should not need another alignment cycle when they add no new decision.

This scope (`docs-sync`) is a process/docs rule only. It changes no app behavior, code, tests, scripts, packaging, runtime state, or configuration. The user's global `~/.config/opencode/AGENTS.md` is outside this repository scope and remains unchanged; changing it would require a separate user-level request.

## Decision

**Boundary.** Mechanical doc alignment is any edit whose every changed claim or fact is already entailed by an already-approved change:

- adding or updating the change's entry in `docs/changelog.md`;
- syncing current-fact prose in `README.md`, `docs/**`, and `AGENTS.md` (for example command lists, path lists, implemented invariants, deferred lists, or index entries);
- repairing index, relative-link, or anchor references needed by the change or by doc/note moves; and
- performing required decision-note status/folder transitions (for example `proposed/` to `implemented/`) and updating their status, tense, or inbound links as required.

These edits are authorized by the approval of the change they align with and do not require a separate approval round. Substantive doc content still requires alignment with the user (plus a proposed note for a non-trivial decision) and explicit approval. Substantive content includes any new or changed behavior, policy, process rule, default, edge case, architecture or boundary claim, rationale, rejected alternative, cost, history narrative, deferred or roadmap item, new/removed/renamed doc, or unrelated drive-by edit.

**Listing and caught sync.** Proposals name the doc files or globs they expect to change in their `scope` or plan. If execution or integration later discovers another affected current-fact doc or a missed `docs/changelog.md` entry needed to reflect the same approved change, mechanical sync to that doc is still authorized by the same approval and must be reported rather than deferred to a new approval round. The executor updates the note's `scope` accurately when transitioning it if the caught sync changes the governed paths.

**Eligible actors and timing.** Mechanical sync may be performed by the executor(s) of the approved scope during that scope's work (in their worktree/package) and by the central integrator executor during integration of that same approved change. Note transitions remain owned by the central integrator per the `agent-notes` skill. Unrelated agents or sessions, or later docs work after the change is integrated and its session closed, are not authorized by the old approval and need their own scope.

**Reporting and safeguards.** Executors and the integrator report each sync-edited file and why it is entailed by the approved change in the execution/integration result. They keep the edits strictly within mechanical alignment: if a needed edit would introduce a substantive claim or commitment, they stop and seek approval instead. The user may veto or revert any sync edit. Historical artifacts `docs/reports/wheel-zoom-fix-audit.html` and `scripts/archive/workspace-controller/{README.md,init.js}` stay byte-identical unless the task explicitly changes history policy, and user work is preserved. Existing approval and note-lifecycle rules remain in force otherwise; this decision refines the approval baseline in [repository knowledge structure](../implemented/process/2026-12-24-knowledge-structure.md) rather than superseding it.

**Recording.** Add the rule to root `AGENTS.md` under **Scope and knowledge** as:

> - **Mechanical doc alignment:** Edits that only bring existing docs/notes into line with an already-approved change — its changelog entry, affected current-fact docs (`README.md`, `docs/**`, `AGENTS.md`), index/link/anchor repairs, and required note transitions — are authorized by that change's approval (no separate approval round) when made by an executor of that scope or the central integrator during integration. They must stay strictly entailed by the approved change, be reported in the result, and add no new behavior, policy, rationale, alternatives, or commitments; substantive doc content still needs alignment and explicit approval. Historical artifacts remain byte-identical; never overwrite user work.

And add to `docs/AGENTS.md` as:

> - Mechanical alignment to an already-approved change (its changelog entry, current-fact sync, index/link repair, or required note transition) is authorized by that change's approval; keep it factual and strictly entailed, report it, and do not add new rules, rationale, or unimplemented claims. Substantive doc changes still need separate approval.

`docs/index.md` does not enumerate individual decision notes, so no entry is expected there; when the central integrator moves this note to `.agents/notes/implemented/process/`, it verifies relative links and anchors still resolve. Global `~/.config/opencode/AGENTS.md` is not edited.

## Alternatives considered

- **No new rule; keep requiring a follow-up approval for every mechanical doc edit** — strongest case: the strictest possible approval gate with zero classification risk. Rejected because the missed `README.md`/`docs/changelog.md` sync produced extra approval rounds without eliciting a new decision, discouraging docs from staying current.
- **Narrow surfaces only: auto-authorize only changelog entries, index/link repairs, and note transitions (Q1 alternative)** — strongest case: minimal executor discretion and near-zero scope-drift risk. Rejected because factual current-fact prose in `README.md`, `architecture.md`, `scripting.md`, `roadmap.md`, and `AGENTS.md` is the same kind of entailed consequence; limiting it would still cause round-trips for the motivating class of docs.
- **Broad reported judgment: allow any doc edit an executor judges related, report afterward (Q1 alternative)** — strongest case: fewest interruptions and flexible handling. Rejected because it lacks an objective entailment boundary, invites scope creep into policy or rationale, and weakens the explicit approval gate for substantive content.
- **Listed paths only: authorize sync solely within doc paths already in the approved proposal `scope` (Q2 alternative)** — strongest case: strict, auditable scope matching. Rejected because an omitted doc like the missed `README.md` or `docs/changelog.md` would again require a scope amendment/follow-up approval, reproducing the incident.
- **Blanket allowance without listing expected docs (Q2 alternative)** — strongest case: minimal planning overhead for proposers. Rejected because proposals should still plan their doc deliverables for review, and without that discipline reviewers cannot anticipate doc surface changes.
- **Originating executor only (Q3 alternative)** — strongest case: sync stays with the author who has the most context. Rejected because mechanical sync and required note transitions often surface or complete at integration, and note transitions are already integrator-owned.
- **Central integrator only (Q3 alternative)** — strongest case: one authority for final doc truth. Rejected because it delays routine factual sync, loses the executor's context, and overloads the integrator; reported executor edits in the worktree/package are safe and reviewable.
- **Record in note and root `AGENTS.md` only, leaving `docs/AGENTS.md` unchanged (Q4 alternative)** — strongest case: fewer instruction surfaces to keep short. Rejected because `docs/AGENTS.md` is the rules file docs editors actually read and must authorize the same mechanical-alignment exception.
- **Record in the note only, with no `AGENTS.md` changes (Q4 alternative)** — strongest case: root `AGENTS.md` stays terse. Rejected because the always-on rule set must state the exception to the literal-request approval gate, otherwise agents will keep requesting separate approvals.
- **Include `~/.config/opencode/AGENTS.md` in this change** — strongest case: identical behavior across projects. Rejected because user-level global configuration is outside this repository's scope and approval and would affect other repositories; it can be requested separately.

## Consequences

- **Benefit:** Mechanical doc consequences of an approved change — changelog entries, current-fact sync in `README.md`/`docs/**`/`AGENTS.md`, index/link repairs, and required note transitions — can land with the change without extra approval rounds, keeping docs and changelog current.
- **Cost / trade-off:** Reviewers and executors must judge whether an edit is strictly entailed or substantive; misclassification risk is mitigated by required reporting, the stop-and-seek-approval rule, and user veto. Proposals still need to name anticipated doc deliverables, and root `AGENTS.md` plus `docs/AGENTS.md` gain one rule bullet each. No runtime or code behavior changes; `docs/index.md` needs no note entry, and global `~/.config/opencode/AGENTS.md` remains untouched.
