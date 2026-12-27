# Implementation tiers and promotion

Current project process and status for implementation tiers and promotion to native Rust. Current contracts: [Architecture](architecture.md), [Scripting](scripting.md), [Roadmap](../planning/roadmap.md), [Documentation index](../index.md), and [AGENTS.md](../AGENTS.md). Rationale and evidence: [PsychoScript default live tier](../../.agents/notes/implemented/process/2026-12-22-psychoscript-default-live-tier.md) and [native wheel policy promotion](../../.agents/notes/implemented/architecture/2026-12-22-native-wheel-policy-promotion.md).

## Default live tier: PsychoScript

PsychoScript is the default live implementation tier for script-owned Hippocompass behavior and content: mounted content scripts and optional direct input hook scripts are the production implementation, not prototypes or stand-ins for a future Rust rewrite. There is no separate dev-versus-release implementation split. Native Rust owns host infrastructure and deliberate promotions.

## Promotion to native Rust

A script-owned mechanism or feature may be promoted to native Rust when it is mature and concrete evidence warrants it. Valid drivers include performance, stability/robustness, PsychoScript VM limits, OS or capability integration, determinism, and maintainability. Promotion is deliberate and evidence-driven, not automatic; behavior can remain PsychoScript indefinitely when those drivers do not apply.

The live path does not carry permanent duplicate PsychoScript and Rust implementations of the same behavior. Migration scaffolding is permitted only when explicit, scoped to a specific promotion, and removed when that promotion completes; there is no long-lived duplicate script or native fallback.

## Retire and archive rather than keep a fallback

When a promoted native implementation becomes authoritative:
1. Remove the retired script from live wiring: build/embedding inputs, runtime construction, mounting, source polling/watching, and any fallback dispatch.
2. Archive the retired script under `scripts/archive/<name>/` with its original source snapshot and a `README.md`; archived scripts are non-live reference material.

Archived scripts are never loaded, mounted, embedded, polled, watched, or used as a fallback by the host, build scripts, tests, launchers, or any runtime path. Each archive `README.md` records an explicit archived/non-live label, original path and provenance, retirement date and reason, replacement, original contract/behavior notes, and evidence pointers. Current example: [scripts/archive/workspace-controller/README.md](../../scripts/archive/workspace-controller/README.md).

## Proof expectations

- **Candidate evaluation:** identify the mature behavior and concrete evidence motivating native Rust (for example measured performance/stability problems, VM limits, OS/capability integration, determinism, or maintainability), explaining why PsychoScript is insufficient.
- **Contract and boundary:** define the target inputs/outputs, state/persistence, error behavior, edge cases, and capability exposure consistent with the host/script boundary.
- **Parity and evidence:** prove parity, edge cases, and error behavior with focused tests plus headless checks (`--tree`, `--snap`, `--script` where relevant); include measured evidence when performance or stability motivated promotion.
- **Single authoritative switch:** make the native implementation authoritative in one scoped change with no live parallel script or fallback.
- **Update docs and coverage:** update [architecture](architecture.md), [scripting](scripting.md)/capability contracts, [roadmap](../planning/roadmap.md), docs index/guides, and tests in the same change; label deferred items honestly.
- **Retire and archive:** remove live script/fallback wiring and archive the retired script per the convention above.

## Current status (applied to workspace wheel policy)

**Applied on 2026-12-22:** the workspace wheel policy has one authoritative implementation in native Rust: `input::apply_wheel_default` / `input::wheel_zoom_factor` in `crates/host/src/input.rs`, dispatched through `input_hooks::InputPipeline::dispatch_wheel` (from `view::on_wheel`/`State::handle_wheel`) inside `CameraHandle::with_continuous_input`.

- The retired workspace-controller script is archived non-live at [scripts/archive/workspace-controller/](../../scripts/archive/workspace-controller/README.md) (`init.js` + provenance README) and is never loaded, mounted, embedded, polled, watched, or used as a fallback by the host, build scripts, tests, launchers, or any runtime path.
- The controller VM/module (`crates/host/src/workspace.rs`), `State.workspace`, `Paths.workspace`, `--workspace`/`HIPPOCOMPASS_WORKSPACE`, controller source polling/reload, controller-only `@app/input`, and the duplicate native fallback are removed.
- Optional direct input hooks (`crates/host/src/input_hooks.rs`, opt-in via `--hooks`/`HIPPOCOMPASS_HOOKS`) are explicit extensions, not a duplicate default policy: mounted hooks run before the native default, which runs once when no hook consumes and `navigation` is active. No duplicate live implementation of the default policy remains.
- Other script-owned behavior may remain PsychoScript indefinitely or be promoted later under this model; this status records the completed wheel-policy promotion, not a mandate to promote everything.
