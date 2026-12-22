# Documentation

Milestone 1 documentation for the thin Rune host experiment on `exp/thin-host`.

- [README](../README.md): quick start, commands, native wheel default, optional direct input hooks, content hot reload, config/state behavior, fast checks.
- [AGENTS.md](../AGENTS.md): repo-specific agent guide, repository map, hard boundaries, and project-specific rules/pointers.
- [Architecture](architecture.md): native host structure, empty-workspace invariant, native default wheel policy, optional direct input hooks, layers/input ordering, camera, grid, background, content/error cards, persistence.
- [Scripting](scripting.md): host/script boundary, native wheel policy, direct input hooks contract/reload/errors/sandbox, proof contract, implemented lifecycle subset, hot state rules, `@app/config`/`@app/camera` APIs (`@app/input` retired), error behavior, limits.
- [Roadmap](roadmap.md): M1 done checklist and explicitly deferred/next ideas (including input hook points beyond wheel).
- [Promotion model](promotion.md): project design/process model for PsychoScript as the default live tier and deliberate promotion to native Rust (one active implementation, retire/archive, proof expectations); **applied to the workspace wheel policy on 2026-12-22** — the native default is authoritative, the retired controller is archived non-live under `scripts/archive/workspace-controller/`, and no duplicate fallback remains.

## Design (target, not implemented)

Design documents describe agreed target direction; they are **not** implemented in Milestone 1. See [Design documents](design/index.md) for the status legend, scope, and implementation increments:

- [Scene and nodes](design/scene-and-nodes.md): target `RootScene`, native default nodes, node tree/lifecycle, and tree-order rendering.
- [Input and tools](design/input-and-tools.md): target host-owned input/tool layer, precedence, session state, and the temporary proof workaround.

Everything above the Design section describes what is implemented in Milestone 1; design documents are target design only, and deferred items are marked in the roadmap and not promised.
