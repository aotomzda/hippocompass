---
status: implemented
category: bug-fix
topic: symmetric exponential wheel zoom factor
scope:
  - "crates/host/src/input.rs"
  - "crates/host/tests/input_default.rs"
  - "crates/host/tests/workspace.rs"
  - "crates/host/tests/camera.rs"
  - "docs/scripting.md"
  - "docs/reports/wheel-zoom-fix-audit.html"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# Symmetric exponential wheel zoom factor

## Problem

Equal and opposite wheel deltas drifted the zoom level. Linear factors multiply as `(1 + a)(1 - a) = 1 - a² < 1`, so repeated scroll pairs ratcheted zoom instead of cancelling. The [wheel zoom fix audit](../../../../docs/reports/wheel-zoom-fix-audit.html) records the trace-confirmed defect and evidence.

## Decision

The wheel zoom factor is symmetric exponential: `wheel_zoom_factor(dy) = exp(dy / 200)` clamped to `0.05..20`; non-finite or zero deltas produce `1.0`. Because `factor(+d) * factor(-d) = 1` in real arithmetic, equal opposite deltas cancel, and `apply_wheel_default` skips `factor == 1`. The camera service keeps the zoom clamp `0.1..=8.0`, canonical anchoring, and persistence rules. See [Scripting: Native wheel default](../../../../docs/specs/scripting.md#native-wheel-default).

## Alternatives considered

- **Keep a linear zoom factor** — strongest case: simplest arithmetic and a familiar one-step-per-delta mapping. Rejected because equal opposite deltas do not cancel, so repeated scroll pairs drift the zoom level.

## Consequences

- **Benefit:** symmetric wheel input cancels without drift; non-finite/zero deltas are safe no-ops; tests cover cancellation, clamp, non-finite handling, and reciprocity.
- **Cost / trade-off:** zoom response is exponential and fixed to the `200` points-per-unit constant, and per-event zoom change is bounded by the `0.05..20` factor clamp; the historical audit report remains repository evidence, not a current contract.
- **Evidence:** commit `80bec97`; [audit report](../../../../docs/reports/wheel-zoom-fix-audit.html); `crates/host/src/input.rs`, `crates/host/tests/input_default.rs`, `crates/host/tests/workspace.rs`.
