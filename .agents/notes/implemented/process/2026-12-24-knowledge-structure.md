---
status: implemented
category: process
topic: repository knowledge structure and decision notes
scope:
  - "AGENTS.md"
  - "README.md"
  - "docs/**"
  - ".agents/notes/**"
decided: 2026-12-24
supersedes: []
superseded_by: []
---

# Repository knowledge structure and decision notes

## Problem

Repository knowledge was mixed across large overlapping documents: root `AGENTS.md` duplicated detailed contracts, separate target-design documents mixed implemented behavior with target/deferred material, `docs/promotion.md` mixed process rules with rationale and applied status, and `docs/roadmap.md` mixed completed checklists with deferred ideas. Rationale, rejected alternatives, and costs had no decision-record layer. The approved change is documentation/knowledge-structure only and does not alter app behavior, code, tests, scripts, packaging, Cargo/config, runtime state, or global OpenCode configuration.

## Decision

The repository uses a three-part knowledge model:

- **Root `AGENTS.md`** is the concise always-on rule set (~600–900 words): project identity; scope/approval baseline (literal request only, additions proposed, non-trivial changes need alignment plus a proposed note and explicit approval, notes lifecycle, docs current facts, historical artifacts immutable); knowledge model (root rules, docs facts, `.agents/notes/` by status/category, no global `INDEX.md`); core invariants with links instead of duplicated contract detail; minimal build/run/test/fast-harness commands; and links to README/docs/notes. It points clearly to [docs/promotion.md](../../../../docs/specs/promotion.md) as current process/status material.
- **`docs/`** holds current present-tense facts. [docs/AGENTS.md](../../../../docs/AGENTS.md) records docs-only rules: present tense/current behavior, implemented vs deferred separation, rationale in `.agents/notes/`, link not duplicate, update the index/links, preserve historical artifacts, and no target-design status duplication. There are no nested `scripts/AGENTS.md` or `crates/host/AGENTS.md` files.
- **`.agents/notes/`** holds bounded decision records under `proposed/`, `implemented/`, `rejected/`, and `archived/` using the six categories (`feature`, `bug-fix`, `simplification`, `architecture`, `process`, `testing`). There is no global `INDEX.md`; only directories with notes exist. Each note has exact frontmatter (`status`, `category`, `topic`, `scope`, `decided`, `supersedes`, `superseded_by`) and the four fixed sections in order (`Problem`, `Decision`, `Alternatives considered`, `Consequences`); implemented notes state current facts, and rationale/alternatives/costs live there. This migration adds 14 evidenced implemented notes plus this note.

The former target-design documents are folded and removed: unique implemented facts live in [architecture](../../../../docs/specs/architecture.md) and [scripting](../../../../docs/specs/scripting.md), deferred/next items in [roadmap](../../../../docs/planning/roadmap.md), and rationale/evidence in notes; no links or references to those removed documents remain. [docs/promotion.md](../../../../docs/specs/promotion.md) keeps its path for compatibility (the [archive README](../../../../scripts/archive/workspace-controller/README.md) links it) and holds concise current process/status rules; rationale/history is in process/architecture notes. Completed M1/M2 checklists live in [history](../../../../docs/history/history.md); [changelog](../../../../docs/history/changelog.md) is a forward-going changelog with existing history backfilled from real git commits/dates; the roadmap includes brief open-rationale questions rather than invented reasons. Historical artifacts [docs/reports/wheel-zoom-fix-audit.html](../../../../docs/reports/wheel-zoom-fix-audit.html) and [scripts/archive/workspace-controller/](../../../../scripts/archive/workspace-controller/README.md) (`README.md`, `init.js`) remain byte-identical.

## Alternatives considered

- **Keep the former target-design documents as a reference** — strongest case: preserves the agreed direction and status in one place with less folding work. Rejected because `docs/` holds current facts and the design files duplicated architecture/scripting/roadmap; the documents are folded then removed.
- **Move or delete `docs/promotion.md`** — strongest case: a pure notes-only process layer avoids a process doc under `docs/`. Rejected because project agents need a stable, prominent process path and the archive README links it; the path is kept and trimmed.
- **Keep root `AGENTS.md` as the only nested instruction file** — strongest case: fewer instruction surfaces. Rejected because docs edits need current-facts/historical/decision conventions; only `docs/AGENTS.md` is added.
- **Leave milestone checklists in `docs/roadmap.md` and skip history/changelog** — strongest case: fewer file moves and minimal churn. Rejected because the roadmap stays focused on current status/deferred/next while completed history and a forward changelog preserve continuity.
- **Create a larger note corpus including an optional harness note and inferred rationale** — strongest case: broader apparent completeness. Rejected because rationale/alternatives must be evidenced; 14 core implemented notes plus this note are created, and unrecorded rationale remains open questions in the roadmap.
- **Leave rationale in architecture/scripting/README instead of adding `.agents/notes/`** — strongest case: no new knowledge machinery. Rejected because rationale/alternatives/costs would remain mixed with current facts, defeating the three-part system.

## Consequences

- **Benefit:** root `AGENTS.md` is a short always-on rule set with explicit scope/approval and promotion pointers; current facts have canonical homes; decision rationale is retrievable by status/category/scope without loading a whole corpus; historical reports/archives and milestone/changelog continuity are preserved.
- **Cost / trade-off:** more files and cross-links to maintain (implemented notes, docs AGENTS, history, changelog); folding/removing design docs and trimming README/promotion/roadmap requires careful content preservation; future work must keep docs current facts and notes rationale in sync.
- **Verification performed:** documentation-only change; no Cargo/build/test command is run. Programmatic checks confirm Markdown relative links/anchors resolve across `README.md`, `AGENTS.md`, `docs/**`, and `.agents/notes/**`; code fences are balanced; trailing whitespace is absent; final newlines are present; every note has valid frontmatter fields/status/category and exactly the four fixed section headings in order; no global `INDEX.md` or empty placeholder directories exist; no removed target-design document links or references remain; `scripts/archive/workspace-controller/README.md`'s `docs/promotion.md` link resolves; historical artifacts are byte-identical (`git diff --exit-code aa23b0a -- docs/reports/wheel-zoom-fix-audit.html scripts/archive/workspace-controller/README.md scripts/archive/workspace-controller/init.js`); `git diff --check` is clean; changed paths stay within the approved docs/knowledge scope; and `git status --short` is clean after commit.
