# Implementation tiers and promotion model

This is a project design/process model, and it has been **applied** to the workspace wheel policy on 2026-12-22; see [Current status](#current-status-applied-to-workspace-wheel-policy). Related project contracts: [Architecture](architecture.md), [Scripting and host boundary](scripting.md), [Roadmap](roadmap.md), [Documentation index](index.md), and [AGENTS.md](../AGENTS.md).

## Default live tier: PsychoScript

PsychoScript is the real production and default live implementation tier for script-owned Hippocompass behavior and content. Mounted content scripts and optional direct input hook scripts are the production implementation, not prototypes or stand-ins for a future Rust rewrite; there is no separate dev-versus-release implementation split. Native Rust is reserved for host infrastructure, the promoted native default wheel policy, and for mechanisms deliberately promoted under this model.

## Promotion to native Rust

A script-owned mechanism or feature may be promoted to native Rust when it is mature and when concrete evidence warrants it. Valid drivers include performance, stability/robustness, PsychoScript VM limits, OS or capability integration, determinism, and maintainability. Promotion is deliberate and evidence-driven, not automatic and not an assumed end state for every script; behavior can remain PsychoScript indefinitely when those drivers do not apply.

## One active implementation at a time

The live path must not carry permanent duplicate PsychoScript and Rust implementations of the same behavior. Migration scaffolding is permitted only when explicit, scoped to a specific promotion, and removed when that promotion completes; do not leave a long-lived duplicate script or native fallback as a parallel live implementation.

## Retire and archive rather than keep a fallback

When a promoted native implementation becomes authoritative:

1. Remove the retired script from live wiring: build/embedding inputs, runtime construction, mounting, source polling/watching, and any fallback dispatch.
2. Archive the retired script as a learning/reference example instead of keeping it loadable or runnable as a fallback.

Archive convention: place retired scripts under `scripts/archive/<name>/` with the original source snapshot and a `README.md`. The convention now has an example: `scripts/archive/workspace-controller/` holds `init.js` and `README.md` for the retired default workspace controller. Archived scripts are non-live reference material: the host must never embed, mount, poll, watch, or fall back to them, and no build or runtime path may include them. Each archive `README.md` records:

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
- **Update docs and coverage:** update [architecture](architecture.md), [scripting](scripting.md)/capability contracts, [roadmap](roadmap.md), docs index/guides, and tests in the same change, keeping deferred items honestly labeled.
- **Retire and archive:** remove the live script/fallback duplicate and archive the retired script per the convention above.

## Current status (applied to workspace wheel policy)

The model was **applied to the workspace wheel policy on 2026-12-22**:

- The single authoritative implementation is native Rust: `input::apply_wheel_default` / `input::wheel_zoom_factor` in `crates/host/src/input.rs`, dispatched through `input_hooks::InputPipeline::dispatch_wheel` (invoked by `view::on_wheel`) inside `CameraHandle::with_continuous_input`. The promoted policy preserves the wheel pan/zoom rules, exponential zoom factor and clamps, non-finite sanitization, canonical `ViewTransform` anchoring, persistence, and continuous-input coalescing.
- The retired script is archived non-live at `scripts/archive/workspace-controller/init.js` with provenance and retirement notes in `scripts/archive/workspace-controller/README.md`; the archive is reference material only and is never loaded, mounted, embedded, polled, watched, or used as a fallback by the host, build scripts, tests, launchers, or any runtime path.
- Removed with the controller: the `WorkspaceController` VM/module (`crates/host/src/workspace.rs`), `State.workspace`, `Paths.workspace`, `--workspace`/`HIPPOCOMPASS_WORKSPACE`, controller source polling/reload, the controller-only `@app/input` capability/signal, and the duplicate native fallback in `view.rs`/`input.rs`.
- Optional direct input hooks (`crates/host/src/input_hooks.rs`, opt-in via `--hooks`/`HIPPOCOMPASS_HOOKS`) are explicit extensions, not a duplicate of the default wheel policy: mounted hook units run before the native default; when no hook consumes an event, the single native default runs once. No duplicate live implementation of the default policy remains.

Other script-owned behavior may still remain PsychoScript indefinitely or be promoted later under this model; this status records the completed wheel-policy promotion, not a mandate to promote everything.
