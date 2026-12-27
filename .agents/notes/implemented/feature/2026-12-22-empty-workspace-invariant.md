---
status: implemented
category: feature
topic: empty workspace invariant
scope:
  - "crates/host/src/view.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/src/paths.rs"
  - "crates/host/src/scene.rs"
  - "crates/host/tests/input_default.rs"
  - "crates/host/tests/tools.rs"
  - "docs/architecture.md"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# Empty workspace invariant

## Problem

The default workspace must be usable before any content or hooks are mounted, with no default UI furniture and no hidden script VM. Without an explicit invariant, defaults drift toward placeholder panels, sample content, a default controller, or background hook scanning.

## Decision

With no tool mounted, the default `RootScene` exists with its native `Camera`, `Background`, and `Grid` nodes, and the rendered view contains exactly `editor.viewport` with `editor.background` and `editor.grid`. There is no `Content` or `Controller` node, no content VM, no scripted tool, no `editor.content` wrapper, and no default panels, toolbars, HUD, overlays, presets, placeholders, or open `editor.menu`. `Paths.tool` and `Paths.hooks` default to `None`; no hook VM or hook directory scan exists, so by default there is no script VM at all. The host tool layer keeps built-in native tools, so native wheel input and mouse middle-button pan keep the empty workspace usable. Hook units are invisible separate VMs and never render; content renders only through its `Content` node wrapper; the hold-left menu exists only while opened by its gesture. The opt-in dev desktop launcher is the only wrapper that adds proof content by default. Current contract: [architecture](../../../../docs/specs/architecture.md#empty-workspace-invariant).

## Alternatives considered

- **Mount proof content or a workspace-controller script by default** — strongest case: immediate visible content and scriptable default input. Rejected because host/CLI mounting is explicit and default workspace has no content/controller VM; the dev desktop wrapper remains an explicit opt-in exception.
- **Ship default panels, placeholders, or sample overlays** — strongest case: onboarding guidance and immediate visible UI. Rejected by the no-default-UI-furniture boundary: only native viewport/background/grid elements exist by default, plus the gesture-opened host menu.

## Consequences

- **Benefit:** predictable native startup, no default VM work, and a testable three-element empty view (`editor.viewport`, `editor.background`, `editor.grid`) while native wheel/pan input remains usable.
- **Cost / trade-off:** visible content and scripted tools require explicit mounting; any new default UI must be opt-in and deliberate.
- **Evidence:** `crates/host/src/view.rs`, `crates/host/src/paths.rs`, `crates/host/tests/input_default.rs`, `crates/host/tests/tools.rs`; commits `65a68be`, `c15f753`, and `2311af3`.
