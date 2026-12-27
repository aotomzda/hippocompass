---
status: implemented
category: architecture
topic: optional direct input hooks extension
scope:
  - "crates/host/src/input_hooks.rs"
  - "crates/host/src/capabilities.rs"
  - "crates/host/src/paths.rs"
  - "crates/host/src/lib.rs"
  - "crates/host/tests/input_hooks.rs"
  - "docs/scripting.md"
  - "docs/architecture.md"
decided: 2026-12-22
supersedes: []
superseded_by: []
---

# Optional direct input hooks extension

## Problem

Opt-in scripts need a way to intercept raw wheel input before the native default without adding a default script VM, duplicating the native default policy, or exposing editor/UI APIs to hook units.

## Decision

Direct input hooks are opt-in through an explicit hooks root (`--hooks DIR`/`--hooks=DIR` or `HIPPOCOMPASS_HOOKS=DIR`); default `Paths.hooks == None` mounts nothing, creates no hook VM, and never scans the filesystem for hooks. Immediate subdirectories of the root are hook units containing `hook.json` (`schema_version: numeric 1`, non-empty `id`, signed-integer `priority`, non-empty unique `points` currently only `"wheel"`) and recursive source snapshots. Each unit is one invisible `Script` VM (`with_ui(false)`, separate from `RootScene`/rendered layers, no render/lifecycle/hot-state contract or error card) with only `@app/camera` and `@app/config`; it exports `handleInput(event)`. Active hooks run after active scripted tools in ascending priority then lexicographic id with an immutable context and raw wheel event envelope; the first handled result stops the chain and skips the native default, falsy results pass, and errors/invalid results stop the chain, consume the event, skip later hooks and the native default, keep earlier camera mutations, and log per-hook diagnostics rate-limited to once per 1000 ms of event time. Source polling reloads live with last-good VM/manifest/state retention and duplicate-id rules. Only `wheel` is implemented; navigation-inactive dispatch runs hooks-only with no native fallback. Full contract: [Scripting: Direct input hooks](../../../../docs/specs/scripting.md#direct-input-hooks).

## Alternatives considered

- **Mount hooks (or a hook VM) by default** — strongest case: immediate scriptable wheel policy with no flags. Rejected by the empty-workspace invariant: default `Paths.hooks == None` means no hook VM and no directory scan.
- **Give hooks `@app/nodes`/`@app/tools` or UI access** — strongest case: symmetric capabilities between content and hooks. Rejected because hook units are invisible wheel-only VMs with only `@app/camera` and `@app/config`.
- **Let hooks replace the native default or add a native fallback** — strongest case: one scriptable policy or failure resilience. Rejected because the native default is authoritative and hooks are an explicit opt-in extension, not a duplicate policy; errors consume without running the default on top.

## Consequences

- **Benefit:** projects can add wheel interception without a default VM or a second default policy; hook errors are contained and rate-limited; reload failures preserve last-good units.
- **Cost / trade-off:** hooks are limited to wheel and camera/config capabilities; malformed units/manifests are skipped with log diagnostics; exact `1000` ms rate-limit rationale is unrecorded (open question in the [roadmap](../../../../docs/planning/roadmap.md)).
- **Evidence:** commits `65a68be`, `5c42e03`, and `c15f753`; `crates/host/tests/input_hooks.rs`.
