---
status: implemented
category: architecture
topic: Rune lockstep dependency pin
scope:
  - "Cargo.toml"
  - "Cargo.lock"
  - "AGENTS.md"
decided: 2026-12-22
supersedes: []
superseded_by:
  - ".agents/notes/implemented/bug-fix/2026-12-25-rune-fork-authoritative-frame-clock.md"
---

# Rune lockstep dependency pin

## Problem

The host consumes `rune` host/UI types and the `rune-psychoscript` VM API together. Independent revisions can drift the two crates apart and break host/UI/VM compatibility.

## Decision

Workspace dependencies pin both `rune` and `rune-psychoscript` to the same git revision: `https://github.com/anomalyco/rune` rev `7ef18eff12cd8e255715015061509fa46f07d5f1`. Dependency updates move both crates together; one crate is not bumped independently. See `Cargo.toml` and `Cargo.lock`, and the pin rule in [AGENTS.md](../../../../AGENTS.md).

## Alternatives considered

- **Bump `rune` and `rune-psychoscript` independently** — strongest case: pick up a targeted crate fix with a smaller dependency change. Rejected because the host/UI types and VM API are built and tested together, so mismatched revisions risk incompatible interfaces.

## Consequences

- **Benefit:** the workspace uses one tested-compatible Rune host/UI and PsychoScript API pair.
- **Cost / trade-off:** upgrades require moving both pins together and coordinating with upstream revision availability.
- **Evidence:** `Cargo.toml`, `Cargo.lock`, and the Rune pin rule in `AGENTS.md`.
