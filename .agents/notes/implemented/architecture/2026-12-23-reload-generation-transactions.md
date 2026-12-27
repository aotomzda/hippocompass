---
status: implemented
category: architecture
topic: reload generation transactions
scope:
  - "crates/host/src/content_runtime.rs"
  - "crates/host/src/content.rs"
  - "crates/host/src/editor_api.rs"
  - "crates/host/src/camera.rs"
  - "crates/host/tests/extensions_generation.rs"
  - "crates/host/tests/content.rs"
  - "docs/scripting.md"
decided: 2026-12-23
supersedes: []
superseded_by: []
---

# Reload generation transactions

## Problem

Hot reloads, error-card reloads, and failed initial runtime starts can create controllers, tools, queued events, camera changes, and editor session mutations during candidate boot. Failed candidates must preserve last-good live state, successful reloads must clean old-generation side effects, and initial failures need deterministic error-card behavior.

## Decision

`ContentRuntime` (`crates/host/src/content_runtime.rs`) tracks per-VM boot generations and candidate-boot transactions for a mounted content unit. Each VM boot's `ScriptOptions::setup` allocates a monotonic generation, captures baselines for camera pose/pending-persist flag, editor session, and `Background`/`Grid` node state, opens a candidate camera scope, and tags controllers/tools created through capabilities with that generation; an earlier uncommitted candidate rolls back first.

Candidate reads hide old-generation content-owned controllers and scripted tools, rewrite stale active-tool/capture/selection references, and allow top-level same-name tool registration against the coherent candidate view. Candidate mutations are staged until commit.

A successful commit advances the active generation, removes old-generation owned controllers across the tree (including controllers created from `render` or `saveHotState`, and controller descendants under the content node with bottom-up exit) and old-generation scripted tools (clearing captures or falling back active tool to navigation), purges stale queued controller events, prunes missing selected/focused refs, keeps candidate registrations, and leaves the candidate camera pose in memory while flushing when the last candidate scope ends. The host then reruns script `enter` then `ready`; the `Content` node stays mounted and root/default/content ids persist.

A failed reload or failed error-card candidate rolls back the candidate: removes candidate-generation controllers/tools, purges candidate events, restores `Background`/`Grid` state and editor session baseline, and restores camera pose/pending flag without writing candidate camera state. When a last-good generation exists, its VM, controllers, tools, listeners, scene, camera, and session stay live; an old-generation listener receives no candidate events, and bad snapshots are recorded and not retried until a distinct edit. A failed error-card candidate with no prior live generation remains in error-card state with no live VM. A failed initial runtime start performs the same rollback, attaches the `Content` node in error-card state with `script_live = false` (`enter`/`ready` do not run), and a later fixed-source reload recovers.

Error-card reload reconciliation (`Script::reload_from_card` metrics) runs before timers/tasks in `ContentUnit::poll_script` and at query/input boundaries; a successful card reload commits/cleans and reruns `enter`/`ready`, while a failing card candidate rolls back before surfacing its error. Unmount/detach removes owned controllers bottom-up before optional script `exit` runs once (never on reload), cleans controller descendants under the content node, owned tools, and queued events, prunes missing selection/focus refs, and settles any pending candidate scope (rollback when in error, otherwise commit) so camera scope depth stays balanced. One content node is supported. Current contract: [scripting](../../../../docs/specs/scripting.md#reload-generation-transactions).

## Alternatives considered

- **Replace the VM in place without generation tagging, candidate reads, or rollback** — strongest case: simpler reload implementation. Rejected because candidate controllers/tools/events and camera/session mutations could leak or survive failed reloads, and top-level registration/candidate reads would see stale old-generation objects.
- **Keep the old generation as a parallel live fallback after commit** — strongest case: fast recovery from a later failure. Rejected because a successful commit removes old-generation controllers/tools/events and only failed candidates preserve the single last-good generation; one active generation is live.
- **Defer cleanup of replaced generation side effects until unmount** — strongest case: less cleanup code on reload. Rejected because old-generation controllers, tools, queued events, and session refs would leak across successful reloads.

## Consequences

- **Benefit:** failed reloads/error-card candidates preserve last-good live state, successful reloads clean old-generation side effects, initial failures show a deterministic error card without a live VM, and candidate reads are coherent during boot.
- **Cost / trade-off:** baseline capture, generation tagging, candidate filtering, and bounded event drain add state/complexity; one content node is supported; `render` is not a lifecycle boundary and render-time creations are cleaned by generation; bad snapshots wait for a distinct edit before retry.
- **Evidence:** commit `3f6ca00`; `crates/host/tests/extensions_generation.rs`, `crates/host/tests/content.rs`; `crates/host/src/content_runtime.rs`.
