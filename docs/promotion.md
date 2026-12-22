# Implementation tiers and promotion model

This is a project design/process model, not a description of completed cleanup. It is **not yet applied**; see [Current status](#current-status-not-yet-applied). Related project contracts: [Architecture](architecture.md), [Scripting and host boundary](scripting.md), [Roadmap](roadmap.md), [Documentation index](index.md), and [AGENTS.md](../AGENTS.md).

## Default live tier: PsychoScript

PsychoScript is the real production and default live implementation tier for script-owned Hippocompass behavior, content, and policy. Mounted content scripts and disk-loaded, hot-reloaded workspace-controller scripts are the production implementation, not prototypes or stand-ins for a future Rust rewrite; there is no separate dev-versus-release implementation split. Native Rust is reserved for host infrastructure and for mechanisms deliberately promoted under this model.

## Promotion to native Rust

A script-owned mechanism or feature may be promoted to native Rust when it is mature and when concrete evidence warrants it. Valid drivers include performance, stability/robustness, PsychoScript VM limits, OS or capability integration, determinism, and maintainability. Promotion is deliberate and evidence-driven, not automatic and not an assumed end state for every script; behavior can remain PsychoScript indefinitely when those drivers do not apply.

## One active implementation at a time

The live path must not carry permanent duplicate PsychoScript and Rust implementations of the same behavior. Migration scaffolding is permitted only when explicit, scoped to a specific promotion, and removed when that promotion completes; do not leave a long-lived duplicate script or native fallback as a parallel live implementation.

## Retire and archive rather than keep a fallback

When a promoted native implementation becomes authoritative:

1. Remove the retired script from live wiring: build/embedding inputs, runtime construction, mounting, source polling/watching, and any fallback dispatch.
2. Archive the retired script as a learning/reference example instead of keeping it loadable or runnable as a fallback.

Archive convention: place retired scripts under `scripts/archive/<name>/` with the original source snapshot and a `README.md`. No archive exists yet; this is the convention to use when the first promotion happens. Archived scripts are non-live reference material: the host must never embed, mount, poll, watch, or fall back to them, and no build or runtime path may include them. Each archive `README.md` records:

- an explicit archived/non-live label;
- original path and provenance (last live revision/date) and retirement date;
- retirement reason and what replaced it (native module, feature, or capability);
- original contract and behavior notes (inputs/outputs, policy and edge cases, state/persistence, relevant tests/evidence).

Archived examples are kept for reference and, where useful, tests or regression fixtures that do not load them into the host; they are never loaded by the host or used as a fallback.

## Promotion criteria and proof expectations

- **Candidate evaluation:** identify the mature behavior and record the concrete evidence that motivates native Rust (for example measured performance or stability problems, VM limits, OS/capability integration needs, determinism, or maintainability), explaining why PsychoScript is no longer sufficient.
- **Native contract and capabilities:** define the target contract and capability boundary before implementing: inputs/outputs, state/persistence, error behavior, edge cases, and sandbox/capability exposure, consistent with the existing host/script boundary.
- **Parity and evidence:** prove parity, edge cases, and error behavior with focused tests plus headless checks (`--tree`, `--snap`, `--script` where relevant); when performance or stability motivated the promotion, include measured evidence for it.
- **Single authoritative switch:** make the native implementation authoritative in one scoped change; do not keep the script as a live parallel implementation or fallback.
- **Update docs and coverage:** update [architecture](architecture.md), [scripting](scripting.md)/capability contracts, [roadmap](roadmap.md), docs index/guides, and tests in the same change, keeping deferred and not-yet-applied items honestly labeled.
- **Retire and archive:** remove the live script/fallback duplicate and archive the retired script per the convention above.

## Current status (not yet applied)

This model is **not yet applied**. The default workspace wheel policy still uses both:

- the disk-loaded, hot-reloaded `scripts/workspace/init.js` `WorkspaceController` (loaded from `scripts/workspace` at startup; override `HIPPOCOMPASS_WORKSPACE`/`--workspace`; source-polled and hot-reloaded live with no render/lifecycle/hot-state exports), and
- the minimal native fallback in `crates/host/src/view.rs` / `crates/host/src/input.rs`, with the same wheel policy, a duplicated exponential wheel factor, and parity tests.

That coexistence is a known pre-promotion state, not a completed promotion. No promotion or no-duplicate cleanup is claimed to be implemented; this document does not change code or scripts to apply the model.
