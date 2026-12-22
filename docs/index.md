# Documentation

Milestone 1 documentation for the thin Rune host experiment on `exp/thin-host`.

- [README](../README.md): quick start, commands, content/controller hot reload, config/state behavior.
- [AGENTS.md](../AGENTS.md): repo-specific agent guide, repository map, hard boundaries, and project-specific rules/pointers.
- [Architecture](architecture.md): native host structure, empty workspace invariant, disk-loaded/hot-reloaded default invisible workspace controller, layers/input ordering, wheel routing/fallback, camera, grid, background, content/error cards.
- [Scripting](scripting.md): host/script boundary, disk-loaded/hot-reloaded workspace controller policy, proof contract, implemented lifecycle subset, hot state rules, `@app/input`/`@app/config`/`@app/camera` APIs, error behavior, sandbox/limits.
- [Roadmap](roadmap.md): M1 done checklist and explicitly deferred/next ideas.
- [Promotion model](promotion.md): project design/process model for PsychoScript as the default live tier and deliberate promotion to native Rust (one active implementation, retire/archive, proof expectations); **not yet applied** — the workspace wheel policy still uses the disk-loaded, hot-reloaded controller script plus the minimal native fallback.

Everything here describes what is implemented in Milestone 1 except design/process models explicitly marked as not yet applied (currently the [Promotion model](promotion.md)); deferred items are marked in the roadmap and not promised.
