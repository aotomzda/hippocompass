---
status: proposed
category: process
topic: open problems register
scope:
  - "docs/problems.md"
  - "docs/index.md"
  - "docs/AGENTS.md"
  - "AGENTS.md"
  - "docs/changelog.md"
  - "docs/roadmap.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Open problems register

## Problem

The user asked to add one thing to the documentation system: record the
problems we currently face. Recent concrete open problems exist only in
scattered places: implemented notes mention residual costs and deferred work,
the changelog records observations and known baseline gaps, and the roadmap
lists deferred ideas plus open rationale questions. There is no current list of
observed problems with evidence, affected areas, and next investigations.

The approved design (user-confirmed scope `open-problems`) is a separate
current-facts page, `docs/problems.md`, seeded with the three known current
problems. Open problems are not decisions (rationale/alternatives belong in
`.agents/notes/`), not deferred feature ideas or unrecorded rationale (which
stay in `docs/roadmap.md`), and not landed-change history (which stays in
`docs/changelog.md`/`docs/history.md`).

## Decision

**Add `docs/problems.md` as the open-problems register and wire it into the
documentation conventions.**

- **Page scope:** current known problems only, written as current observations.
  Each entry records a short title and fixed bullets: `Area` (affected
  paths/subsystems), `Impact` (short qualitative statement), `Symptoms and
  evidence` (observed behavior, measurements, reproduction/context links),
  `Current mitigation` (present workaround/partial fix, or none),
  `Open questions / next investigation`, and `Links` (relevant notes,
  roadmap items, changelog entries, code/docs). Evidence is dated/measured where
  possible and updated when facts change. Entries link rationale and
  alternatives instead of copying them. There is no status field: every listed
  entry is open; if the page grows, entries may move to
  `docs/problems/<topic>.md` later.
- **Resolution lifecycle:** when a problem is fixed or no longer holds, remove
  its entry and record the change in `docs/changelog.md` (plus a
  `.agents/notes/` decision note when the fix is non-trivial). No closed/resolved
  section or archive is kept on the page; git, changelog, and notes preserve
  history.
- **Seeded entries:**
  1. **Ink drawing cost still scales with stroke count; Rune paint is
     unmeasured.** The ink render cache removes repeated smoothing/flattening
     (static cached builds ~0.003–0.004 ms vs ~1.92–1.97 ms uncached; active
     extend ~0.014–0.015 ms vs ~1.91 ms; 200 strokes × 64 points, all visible,
     debug host-only benchmark, noisy). Remaining: each finished stroke rebuilds
     the completed layer and re-flattens visible strokes from cached centerlines;
     camera pan/zoom/viewport changes re-flatten visible strokes (~1.08 ms vs
     ~1.90 ms pan benchmark); active stroke rebuilds per sample; O(1)
     world-space pan/zoom layer cache and incremental active smoothing were
     deferred; Rune GPU/paint cost is not measured by the host monitor
     (`HIPPOCOMPASS_DRAW_LOG`). Links: [ink render cache](../../implemented/architecture/2026-12-25-ink-render-cache.md),
     [drawing performance monitor](../../implemented/architecture/2026-12-25-drawing-performance-monitor.md),
     [host frame performance](../../implemented/architecture/2026-12-25-host-frame-performance.md),
     [host frame hot-path follow-up](../../implemented/architecture/2026-12-25-host-frame-hot-path-followup.md),
     and roadmap drawing/smoothing deferrals.
  2. **Debug-profile frame cost and stopwatch text-layout commit spikes.** The
     desktop dev launcher runs unoptimized debug dependencies; after host
     hot-path fixes the current proof headless matrix at 60 fps measured p50
     3.45 ms / p95 10.04 ms (noisy environment), and a 120 fps repeat pair had
     11/239 frames over the 8.33 ms budget. Stopwatch-poll commits cost
     ~4.4–4.8 ms (view ~1.7–1.8, layout ~0.8, apply ~0.8–1.1), initial commit
     ~19 ms mostly text layout; Rune paint/compositor cost is not attributable
     headlessly; dev-profile/release-launcher policy is deferred; the per-node
     snapshot cache still rebuilds on global scene revision. Links: [host frame
     performance](../../implemented/architecture/2026-12-25-host-frame-performance.md),
     [host frame hot-path follow-up](../../implemented/architecture/2026-12-25-host-frame-hot-path-followup.md),
     and changelog entries.
  3. **Fast content check is red on a stale `native-middle-drag-pan`
     expectation.** `scripts/dev/fast-content-check.py` reports 14/15 with the
     stale `native-middle-drag-pan` expectation identically on baseline;
     the harness stays untouched under the runtime-VM content testing boundary
     and still carries proof-content assumptions while host tests were
     decoupled. Links: [runtime VM content test boundary](../../implemented/process/2026-12-24-runtime-vm-content-not-app-tests.md),
     [host tests drop proof-content assertions](../../implemented/testing/2026-12-24-host-tests-drop-proof-content-assertions.md),
     [isolated prebuilt-host fast harness](../../implemented/testing/2026-12-22-isolated-prebuilt-headless-harness.md),
     and the README fast-checks section.
- **Docs wiring:** add “Open problems” to `docs/index.md`; amend
  `docs/AGENTS.md` to state that current open problems belong in
  `docs/problems.md` and to include them in the “no separate target-design
  status documents” rule; mention `docs/problems.md` in the root `AGENTS.md`
  knowledge model/docs map; add a `docs/changelog.md` entry; add a one-line
  pointer in `docs/roadmap.md` distinguishing open problems from deferred
  ideas/open rationale questions. No behavior, code, tests, harness, config,
  capabilities, or other docs change.

## Alternatives considered

- **Add problems as a category or status in `.agents/notes/`** — strongest
  case: one knowledge system and scoped frontmatter. Rejected because decision
  notes require a chosen decision and fixed rationale/alternatives sections;
  open problems have no decision yet, and the six categories and
  proposed/implemented/rejected/archived lifecycle are fixed by the
  `agent-notes` skill. It would force taxonomy/skill changes and central
  integrator ownership for no benefit.
- **Add a Known problems section to `docs/roadmap.md`** — strongest case: no
  new page. Rejected because the roadmap owns explicit deferred/next ideas and
  open rationale questions that are “not commitments”; active observed problems
  have evidence and investigations and would blur that boundary and make the
  roadmap an operational issue register.
- **One file per problem under `docs/problems/`** — strongest case: scales and
  keeps diffs per topic. Rejected for now as more ceremony than the current
  handful needs; the single page can split later if it grows.
- **Keep a resolved section or archive entries on the page** — strongest case:
  visible history of fixed problems. Rejected: `docs/changelog.md` and decision
  notes already record landed resolutions, and a closed list in a current-facts
  page goes stale and duplicates changelog history.
- **Numeric severity or open/watching status fields** — strongest case:
  explicit triage. Rejected for now because severity is judgment that goes
  stale; a short qualitative `Impact` line plus the evidence conveys urgency
  without false precision, and the page itself means open.

## Consequences

- **Benefit:** one discoverable current list of known problems with evidence,
  affected areas, mitigations, next investigations, and links, distinct from
  decisions, deferred ideas, and history. The three current problems are seeded
  accurately, and future problems have a lightweight capture format.
- **Cost / trade-off:** another docs page/convention to maintain and keep
  current; entries can duplicate facts already in notes/changelog unless
  evidence is kept concise and links preferred; resolution requires an explicit
  removal edit plus changelog/note updates. Root `AGENTS.md` and
  `docs/AGENTS.md` gain one more knowledge category, and `docs/index.md` gains
  one link.
- **Verification:** docs-only change; check relative links/anchors, whitespace,
  final newlines, and that the seeded problems match the cited notes/changelog.
  No code/test/harness requirements under the runtime-VM content testing
  boundary.
- **Related notes:** [ink render cache](../../implemented/architecture/2026-12-25-ink-render-cache.md),
  [host frame performance](../../implemented/architecture/2026-12-25-host-frame-performance.md),
  [host frame hot-path follow-up](../../implemented/architecture/2026-12-25-host-frame-hot-path-followup.md),
  [drawing performance monitor](../../implemented/architecture/2026-12-25-drawing-performance-monitor.md),
  [runtime VM content test boundary](../../implemented/process/2026-12-24-runtime-vm-content-not-app-tests.md),
  [host tests drop proof-content assertions](../../implemented/testing/2026-12-24-host-tests-drop-proof-content-assertions.md),
  [knowledge structure](../../implemented/process/2026-12-24-knowledge-structure.md).
