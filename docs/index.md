# Documentation

Documentation for the thin Rune host experiment on `exp/thin-host`, covering Milestone 1 and the implemented Milestone 2 subset.

- [README](../README.md): quick start, commands, default `RootScene`/empty workspace, native wheel default, optional direct input hooks, hold-left host menu, content hot reload, config/state behavior, fast checks.
- [AGENTS.md](../AGENTS.md): repo-specific agent guide, repository map, hard boundaries, and project-specific rules/pointers.
- [Architecture](architecture.md): native host structure, `RootScene`/node tree/lifecycle, tree-order rendering, id-only `World`, empty-workspace invariant, host input/tool layer and session, hold-left menu, native default wheel policy, optional direct input hooks, camera, grid/background, content node/error cards/reload generation transactions, persistence.
- [Scripting](scripting.md): host/script boundary, native wheel/tool precedence, direct input hooks contract/reload/errors/sandbox, proof contract, implemented node/content lifecycle subset, hot state rules, `@app/nodes`/`@app/tools` and scripted tool contracts, reload generation transactions, `@app/config`/`@app/camera` APIs (`@app/input` retired), error behavior, limits.
- [Roadmap](roadmap.md): M1 and M2 done checklists and explicitly deferred/next ideas (including node/tool catalogs, 3D, arbitrary script node mutation, tool UI/custom menus, and input hook points beyond wheel).
- [Promotion model](promotion.md): project design/process model for PsychoScript as the default live tier and deliberate promotion to native Rust (one active implementation, retire/archive, proof expectations); **applied to the workspace wheel policy on 2026-12-22** — the native default is authoritative, the retired controller is archived non-live under `scripts/archive/workspace-controller/`, and no duplicate fallback remains.

## Design documents: implemented M2 subset and remaining target

Design documents describe the direction and separate **Implemented M2** current behavior from **Remaining target / deferred** parts that are not implemented. See [Design documents](design/index.md) for the status legend, scope, and implementation status:

- [Scene and nodes](design/scene-and-nodes.md): implemented M2 `RootScene`, default native nodes, generic node tree/envelope/lifecycle, content node migration, narrow controller commands, tree-order rendering; remaining target/deferrals.
- [Input and tools](design/input-and-tools.md): implemented M2 host-owned tool layer, session state, precedence, scripted tools, hold-left host menu, and removed proof workaround; remaining target/deferrals.

The implementation docs above and the **Implemented M2** sections of the design documents describe current host behavior; anything marked **Remaining target / deferred** is not implemented and is not promised.
