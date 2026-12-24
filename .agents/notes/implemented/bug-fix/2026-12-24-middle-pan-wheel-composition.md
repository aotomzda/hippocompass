---
status: implemented
category: bug-fix
topic: compose middle-button pan with wheel zoom and pan
scope:
  - "crates/host/src/camera.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/input.rs"
  - "crates/host/tests/camera.rs"
  - "crates/host/tests/input_gestures.rs"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "docs/changelog.md"
decided: 2026-12-24
supersedes: []
superseded_by: []
---

# Compose middle-button pan with wheel zoom and pan

## Problem

The user reported: "when I holding the mid button and scroll the wheel, the world will go everywhere." At decision time the bug was in the interaction between native mouse middle-button pan (`middle-pan`) and the native wheel default (`navigation`) in the empty/default workspace; scripted tools and hooks only made the same interaction worse if they also mutate the camera during a pan capture.

At decision time the two paths mutated the same camera pose through incompatible formulations:

- Middle-button pan was absolute from the Down pose. `EditorSession` captured only the Down `start_center` (`CaptureKind::Pan`), and `CameraHandle::drag_to`/`drag_camera` computed `center = start_center - cumulative_pointer_delta / current_zoom` on every Move and Up. The active drag tracked neither the previous delta nor zoom changes.
- Wheel input is incremental and may change both center and zoom: `apply_wheel_default` calls `zoom_at_screen` (which keeps the world point under the cursor fixed by changing center and zoom) or `pan_by_screen_delta` (which changes center directly). `State::handle_wheel` had no guard for an active `CaptureKind::Pan`.
- Consequently, while the middle button was held, a wheel event changed the pose, then the next drag Move or Up recomputed center from the old `start_center` (and the new zoom if wheel zoomed), discarding the wheel's center change and rescaling the entire cumulative drag offset by the new zoom. Even with the pointer stationary, Up called `end_drag(start, 0, 0, false)`, resetting center to `start_center` and undoing zoom-at-cursor translation. Interleaved scrolling and pointer movement made the world jump repeatedly.
- `State::handle_wheel` called `camera.flush()` on `GesturePhase::Ended` even while a pan drag was active, bypassing the drag deferral that keeps `state/workspace-view.json` unchanged until drag Up.

Existing tests covered middle drag and wheel separately (`crates/host/tests/camera.rs`, `crates/host/tests/input_gestures.rs`) but not wheel during an active pan capture. The user confirmed the intended behavior: compose pan and wheel zoom/pan rather than suppressing wheel while dragging. Scope is the native pan/wheel interaction, regression tests, and current-fact docs; wheel policy rules, zoom clamps, middle-pan eligibility, capture kinds, and scripted/hook precedence do not change.

## Decision

Middle-button pan is incremental against the current camera view so concurrent wheel input composes without snapping:

- **Incremental pan drag:** `CameraHandle` active-drag state remembers the previous cumulative pointer delta (reset on `begin_drag`, `end_drag`, and cancellation). `drag_to`/`drag_camera` apply only the new delta since the previous drag event (`(dx, dy) - previous_delta`) through the current zoom and current camera center instead of recomputing from `start_center`. `start_center` remains captured on Down and is still used to restore the center on cancelled drags. At constant zoom the incremental result is identical to the existing single-drag behavior (existing tests remain valid); invalid/non-finite deltas keep the current ignore semantics and do not corrupt the stored previous delta. Wheel zoom-at-cursor, wheel pan, and any other camera change made during the capture are preserved; subsequent pointer motion pans from the current view at the current zoom; Up with unchanged coordinates is a no-op that still flushes.
- **Drag-aware wheel persistence:** wheel `GesturePhase::Ended` persistence in `State::handle_wheel` is routed through the drag-aware flush path (the same deferral `flush_frame` already applies), so the state file is not rewritten while a middle drag is active and drag Up/cancellation persists the final state.
- **Regression tests:** add coverage in `crates/host/tests/camera.rs` and `crates/host/tests/input_gestures.rs` for (1) stationary middle-button Down + off-center wheel zoom + release preserving zoom and the wheel-anchored center with no snap, (2) middle drag + wheel zoom + further pointer movement composing (anchor fixed by zoom, continued pan uses the new zoom, release does not snap), (3) wheel pan branch (Shift/Alt, horizontal-dominant, precise/touch) during an active drag not being undone, and (4) persistence remaining deferred during the drag including a wheel Ended event, then flushing the final composed state on drag Up. Existing middle-drag, cancel/Escape, and isolated wheel tests continue to pass.
- **Docs:** update `docs/architecture.md` (drag/camera service semantics: incremental pan composition and drag-aware wheel flush), `docs/scripting.md` (middle-pan + wheel behavior and persistence deferral), and `docs/changelog.md`.

## Alternatives considered

- **Ignore native wheel default while a middle-button pan capture is active** — strongest case: a one-line guard in `State::handle_wheel`, zero change to drag math, and panning is guaranteed stable. Rejected because the user chose composing pan with wheel zoom/pan; simultaneous zoom while panning is expected workspace behavior, and suppressing wheel only makes the symptom disappear while leaving scripted/hook camera mutations during a pan capture able to reintroduce the jump.
- **Ignore all wheel input (including scripted tools and hooks) during a pan capture** — strongest case: guarantees no camera mutation can occur mid-drag. Rejected because it changes the documented wheel precedence and disables opt-in scripted/hook wheel handling for an unrelated native gesture, and still does not address incremental drag semantics; the user chose composition.
- **Rebase `start_center` on every wheel event instead of changing the drag formula** — strongest case: preserves the absolute-from-Down drag formula and existing API shape. Rejected because it requires coupling the camera service to the current cumulative drag delta and special-casing every camera-mutating command (wheel zoom, wheel pan, magnify, scripted commands); incremental deltas compose with any camera change without extra rebasing logic.
- **Leave behavior as-is and document avoiding wheel while dragging** — strongest case: no code or test changes. Rejected because the user reported a real input combination that makes the workspace unusable; the bug needs a fix and regression coverage.

## Consequences

- **Benefit:** holding the middle button while scrolling composes pan and wheel zoom/pan naturally with no world jump or release snap; single-drag, cancel/Escape, and zoom-clamp behavior are preserved; the state file stays untouched until drag Up even when wheel events occur mid-drag; regression tests cover the previously untested pan+wheel combination.
- **Cost / trade-off:** `CameraHandle` gains per-drag previous-delta state that must reset on begin/end/cancel and handle invalid deltas; a wheel zoom during drag changes the scale of subsequent pointer movement as expected, and cancelling a drag (Escape/cancel) still restores the Down `start_center` while retaining any wheel zoom applied during the drag (center-only cancel remains the existing contract); docs and tests are updated. Wheel policy rules, zoom clamps, middle-pan eligibility, and capture kinds/API signatures do not change.
- **Verification:** authoritative target `cargo test -p hippocompass-host` passes 140 tests (camera 12, input_gestures 12) with `cargo fmt --all -- --check` and `git diff --check` clean. One existing camera test assertion was updated for correct incremental semantics after `drag_end` without a new `drag_begin`; cancel/Escape remains center-only (retaining any wheel zoom applied during the drag), and no dedicated cancel-during-wheel-zoom or scripted/hook mid-drag tests were added because they were outside the approved scope.
- **Related notes:** [middle-button-only pan](../../implemented/architecture/2026-12-22-middle-button-only-pan.md), [native wheel policy promotion](../../implemented/architecture/2026-12-22-native-wheel-policy-promotion.md), [symmetric exponential wheel zoom](../../implemented/bug-fix/2026-12-22-symmetric-exponential-wheel-zoom.md), [host tool layer precedence](../../implemented/architecture/2026-12-23-host-tool-layer-precedence.md).
