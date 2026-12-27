---
status: implemented
category: architecture
topic: native wheel policy promotion
scope:
  - "crates/host/src/input.rs"
  - "crates/host/src/input_hooks.rs"
  - "crates/host/src/view.rs"
  - "crates/host/src/paths.rs"
  - "crates/host/src/capabilities.rs"
  - "scripts/archive/workspace-controller/**"
  - "docs/promotion.md"
  - "crates/host/tests/input_default.rs"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# Native wheel policy promotion

## Problem

The pre-decision wheel pan/zoom path had both a disk-loaded PsychoScript controller and a native Rust fallback implementing the same behavior. Two live implementations duplicated policy, persistence, and failure semantics and violated the single-authoritative-implementation rule.

## Decision

The single authoritative workspace wheel policy is native Rust: `input::apply_wheel_default` and `input::wheel_zoom_factor` in `crates/host/src/input.rs`, dispatched through `input_hooks::InputPipeline::dispatch_wheel` (from `view::on_wheel`/`State::handle_wheel`) inside `CameraHandle::with_continuous_input`. When the `navigation` tool is active, active direct input hooks run before the native default, which runs once when no hook consumes; when `navigation` is inactive, hooks run hooks-only with no native fallback. The host has no disk-loaded workspace controller, no `WorkspaceController` VM/module (`workspace.rs`), no `State.workspace`, no `Paths.workspace`, no `--workspace`/`HIPPOCOMPASS_WORKSPACE`, no controller source polling/reload, no controller-only `@app/input`, and no duplicate native fallback in `view.rs`/`input.rs`. The retired controller is archived non-live at [scripts/archive/workspace-controller/](../../../../scripts/archive/workspace-controller/README.md) (`init.js` plus provenance README) and is never loaded, mounted, embedded, polled, watched, or used as a fallback by the host, build scripts, tests, launchers, or any runtime path. Optional direct input hooks are explicit opt-in extensions, not a duplicate default policy. Process/status: [promotion.md](../../../../docs/specs/promotion.md) and [PsychoScript default live tier](../process/2026-12-22-psychoscript-default-live-tier.md).

## Alternatives considered

- **Keep the controller live alongside the native default** — strongest case: no migration and the policy remains script-editable. Rejected by the one-active-implementation and retire/archive rules: the native default is authoritative and the controller is archived non-live.
- **Use direct input hooks as the replacement policy** — strongest case: the policy remains scriptable. Rejected because hooks are opt-in wheel extensions; the native default is what keeps the empty workspace usable without a hooks root.
- **Keep a native fallback for controller dispatch failures** — strongest case: resilience if script dispatch fails. Rejected because a live fallback is a duplicate implementation; the controller path and its fallback are removed.

## Consequences

- **Benefit:** one policy implementation with focused native tests, no controller VM startup/source polling, and an archived snapshot for reference; empty-workspace wheel/magnify behavior works with no script VM.
- **Cost / trade-off:** live edits to the default policy require a host change rather than editing a script; the controller behavior survives only as non-live archived reference; hook-based customization stays opt-in and wheel-only.
- **Evidence:** commit `2d81cd4`; [archive README](../../../../scripts/archive/workspace-controller/README.md); `crates/host/tests/input_default.rs` and `crates/host/tests/workspace.rs`.
