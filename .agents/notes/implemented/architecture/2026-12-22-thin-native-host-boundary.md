---
status: implemented
category: architecture
topic: thin generic native host boundary
scope:
  - "crates/host/src/**"
  - "docs/architecture.md"
  - "docs/scripting.md"
  - "AGENTS.md"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# Thin generic native host boundary

## Problem

Hippocompass needs a reusable 2D world-space workspace host whose Rust code stays independent of proof content, app-specific workflows, and the retired server/client stack. Without an explicit boundary, application UI or proof behavior leaks into native host concepts.

## Decision

The host is a thin, generic native Rune host. Native Rust owns the shell, `Viewport`, `CameraHandle`/`ViewTransform`, always-present `RootScene` node tree and lifecycle, `ToolLayer`/`EditorSession`/hold-left menu, native default wheel policy, grid/background, config/state persistence, narrow capabilities, VM runtimes, and reload generation transactions. Mounted PsychoScript content owns app UI and behavior; optional direct input hooks own opt-in wheel interception. The host does not interpret config keys, and `scripts/proof/init.js` is explicitly mounted proof content rather than built-in content. `crates/host` carries `#![forbid(unsafe_code)]`. Current contracts are in [AGENTS.md](../../../../AGENTS.md), [architecture](../../../../docs/specs/architecture.md), and [scripting](../../../../docs/specs/scripting.md).

## Alternatives considered

- **Put proof or app-specific behavior in the Rust host** — strongest case: fewer script boundaries and direct access to native state. Rejected because application behavior belongs in scripts and the host exposes only narrow capabilities.
- **Restore the old server/client application stack** — strongest case: it already modeled the application domain. Rejected by the repository boundary against reintroducing `hc-server`, `hc-protocol`, client code, or their server/restaurant architecture docs; the historical rationale behind retiring that stack is not recorded in this repository.

## Consequences

- **Benefit:** host behavior is reusable and testable without proof content; script content changes independently of Rust infrastructure.
- **Cost / trade-off:** every script-visible capability needs an explicit host boundary and contract, and scripts cannot reach arbitrary host or OS state.
- **Evidence:** host module layout and boundaries in `crates/host/src/**`; commits `a6b9ff7`, `a725603`, and `2d81cd4`.
