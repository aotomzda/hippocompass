---
status: implemented
category: process
topic: PsychoScript default live implementation tier
scope:
  - "docs/promotion.md"
  - "AGENTS.md"
  - "docs/scripting.md"
  - "crates/host/src/content.rs"
  - "crates/host/src/input_hooks.rs"
  - "scripts/proof/**"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# PsychoScript default live implementation tier

## Problem

Script-owned behavior needs a clear production tier so work is not treated as a prototype awaiting a mandatory Rust rewrite or split into dev and release implementations. Native promotion also needs evidence-based rules and an archive discipline instead of leftover fallbacks.

## Decision

PsychoScript is the production and default live implementation tier for script-owned Hippocompass behavior and content (mounted content and optional direct input hooks); there is no separate dev-versus-release implementation split. Native Rust is reserved for host infrastructure and deliberate promotions. Promotion is deliberate and evidence-driven, with drivers such as performance, stability/robustness, PsychoScript VM limits, OS/capability integration, determinism, and maintainability; behavior can remain PsychoScript indefinitely when those drivers do not apply. Only one implementation is active at a time: promotion scaffolding is scoped and removed when complete, and the replaced script is archived non-live under `scripts/archive/<name>/` with its source snapshot and `README.md` rather than kept as a fallback. Proof expectations and the current applied status are in [promotion.md](../../../../docs/specs/promotion.md); the applied wheel promotion is recorded in [native wheel policy promotion](../architecture/2026-12-22-native-wheel-policy-promotion.md).

## Alternatives considered

- **Treat scripts as prototypes or a dev-only tier pending Rust** — strongest case: native Rust offers stronger typing and performance. Rejected because PsychoScript is the production implementation, there is no dev/release split, and behavior may remain PsychoScript indefinitely.
- **Promote every script-owned mechanism to native Rust automatically** — strongest case: uniform native performance and robustness. Rejected because promotion is deliberate and evidence-driven by the listed drivers, not an assumed end state.
- **Keep a duplicate script and native fallback** — strongest case: a fallback if the native path fails. Rejected by the one-active-implementation rule: promotion removes the script from live wiring and archives it non-live.

## Consequences

- **Benefit:** default scripts are production artifacts, promotion decisions are evidence-based, and retired code stays as a non-live reference instead of a parallel fallback.
- **Cost / trade-off:** promotions require concrete evidence, parity/edge-case proof, docs/tests updates, and archive housekeeping; native-capable behavior still needs explicit justification to move.
- **Evidence:** `docs/promotion.md`; commit `319c279`.
