---
status: proposed
category: feature
topic: duplicate proof card with independent press count
scope:
  - "scripts/proof/init.js"
  - "crates/host/tests/content.rs"
  - "crates/host/tests/tools.rs"
  - "scripts/dev/fast-content-check.py"
  - "docs/scripting.md"
  - "README.md"
  - "docs/changelog.md"
decided: 2026-12-24
supersedes: []
superseded_by: []
---

# Duplicate proof card with independent press count

## Problem

The user asked to duplicate the proof card, create a new card with its press count reset, and keep the original card's count untouched. The proof visual is currently one content-owned `Element` node under the mounted `Content` node: `renderProof(view, props)` renders `proof.world`, `proof.card`, `proof.spinner`, `proof.press`, and `proof.label` from props `{label, accent, spinSeconds, presses}`; `onPress` and `config.changed` sync props through `nodes.setElement`; press count is hot state only; and reload/error/unmount generation cleanup removes and reattaches the single Element. Tests, the fast harness, and docs assert that one-card structure, exact props, and proof key order.

The literal request is a second card with its own counter at 0 while the original card's count and existing behavior/position/keys stay intact; no native/Rust host change is requested. See [proof visual as content-owned Element node](../../implemented/architecture/2026-12-24-proof-visual-element-node.md), [generic Element scene node](../../implemented/architecture/2026-12-24-generic-element-node.md), [reload generation transactions](../../implemented/architecture/2026-12-23-reload-generation-transactions.md), and the proof contract in `docs/scripting.md`.

## Decision

The proof keeps **one** content-owned `Element` under the `Content` node with export `renderProof`, and renders two cards from it:

- Props become plain JSON `{label, accent, spinSeconds, presses, copyPresses}`. Module and hot state keep independent counters `presses` (original) and `copyPresses` (copy).
- The existing `proof.world` wrapper and original keys `proof.world`/`proof.card`/`proof.spinner`/`proof.press`/`proof.label` keep their exact pins, sizes, roles, labels, native spin loop, and behavior. The copy is a second group inside `proof.world` with distinct keys `proof.copy.world` (`1 x 1` wrapper), `proof.copy.card`, `proof.copy.spinner`, `proof.copy.press`, and `proof.copy.label`, placed directly below the original with a `+152` world-y offset (20 gap below the 132-high card): copy card pin `(-170, 104)`, spinner `(-132, 162)`, press `(-48, 162)`, label `(-132, 122)`. It duplicates the same sizes, dark fill, accent border/fills, typography, native `loop: "spin:" + props.spinSeconds` animation, button role, label `"Press proof"`, and centered `"Press"` text. Both cards fit the default 960×640 view at camera `(0, 0)`, zoom 1 without shifting the original. The copy label shows the configured label with its own count (`"${label} · presses ${copyPresses}"`).
- Original `onPress` increments only `presses`; copy `onPress` increments only `copyPresses`; both call `syncElement()`, which sends all props through `nodes.setElement` so the Element memo invalidates and both labels reflect current counts. Pressing either button leaves the other counter untouched.
- `config.changed` continues updating shared sanitized settings and syncing props: accent applies to both cards' borders, spinners, and buttons; label and spin period apply to both; both counters are preserved without a reload.
- `saveHotState()` returns `{ presses, copyPresses }`; `loadHotState(saved)` restores each counter independently when finite and `>= 0` (floored), leaving `copyPresses` at its initial 0 when absent. Live reload from the current single-counter VM therefore preserves the original `presses` and starts the new copy at 0; later reloads preserve both. Fresh mount starts both at 0.
- Existing generation behavior is unchanged: one Element is attached in `enter()`, a successful reload/error-card recovery removes the old Element and attaches one new-generation Element with the carried counters, a failed reload keeps the last-good card pair live, a failed initial start has no Element, and unmount removes the owned Element.

Tests, harness, and docs are updated in the same change: `crates/host/tests/content.rs` asserts the five-field props, copy keys/order/geometry, independent press counts, config propagation to both cards, hot-state/reload behavior (including an old single-counter saved state leaving `copyPresses` at 0), and unchanged error/unmount cleanup; `crates/host/tests/tools.rs` includes the copy keys and view order in proof assertions; `scripts/dev/fast-content-check.py` requires the copy keys with ordering/accent checks and taps original and copy buttons independently in the press scenario without adding a new scenario; `docs/scripting.md`, `README.md`, and `docs/changelog.md` are aligned factually. No `crates/host/src/**` files change.

## Alternatives considered

- **Second content-owned Element node (second render export or parameterized export/key prefix)** — strongest case: each card is independently snapshot-visible and updatable, matching "duplicate a card" as a scene node. Rejected for this increment: the proof visual already uses one Element for the card, so duplicating inside the same `renderProof` keeps the one-Element contract, wrapper/export keys, memo invalidation, and generation cleanup with less surface; a second Element would still need a distinct inner key namespace, an extra export or key-prefix prop, a second element id/attach/sync path, and larger test churn for no visual gain.
- **Shift the original and center both cards side by side** — strongest case: visually balanced pair centered at default camera. Rejected because the request keeps the original card untouched; shifting changes its existing world/screen rect, keys' geometry, and hit-testing. Placing the copy to the right without shifting (`left: 190`) was also rejected as the default because the copy's right edge reaches world x = 530, clipping at the default 960×640 viewport; placement remains a user-confirmable detail.
- **Tag the copy's label/button as "copy" or "2"** — strongest case: distinguishes two identical accessible button labels. Rejected as the default because the request says "duplicate that card"; distinct `proof.copy.*` keys distinguish the elements in snapshots/tests while the visuals stay identical unless the user prefers a tag.
- **Keep only original `presses` in hot state** — strongest case: a reload always resets the copy. Rejected because the copy should behave like the original card after creation; missing `copyPresses` in the old single-counter saved state already gives the requested reset when the copy is introduced live without discarding its count on later reloads.
- **Config toggle or separate controller for the copy** — rejected as unrequested extra capability; the proof content always renders both cards.

## Consequences

- **Benefit:** two identical cards with independent press counters, copy starting at 0 and original preserved on live reload; live accent/label/spin config applies to both; one-Element architecture and reload/error/unmount behavior stay unchanged with no host changes.
- **Cost / trade-off:** props and Element snapshots gain a fifth field (`copyPresses`); the proof visual extends down to world y = 236; duplicate button accessible labels rely on distinct keys; tests, fast harness, and docs need coordinated updates (and the README test count updates if a test is added); `docs/changelog.md` also has an in-flight render-pipeline-page entry, so integration may need a simple ordering resolution.
- **Related notes:** [proof visual as content-owned Element node](../../implemented/architecture/2026-12-24-proof-visual-element-node.md), [generic Element scene node](../../implemented/architecture/2026-12-24-generic-element-node.md), [reload generation transactions](../../implemented/architecture/2026-12-23-reload-generation-transactions.md), [empty workspace invariant](../../implemented/feature/2026-12-22-empty-workspace-invariant.md).
