# Hippocompass agent guide

Agent-agnostic working rules for Hippocompass on the `blood` branch (native Blood host `src/*.blood` + vendored pure-Blood PsychoScript `vendor/psychoscript/`). Detailed contracts live in `docs/`; do not duplicate them here.

## Workflow and scope

- **Literal scope & approval gate:** Do only what the user asked; propose additions instead of implementing them. Non-trivial changes require alignment, a `proposed/` note, and explicit user approval before implementation; record decisions with the `agent-notes` skill (`.agents/skills/agent-notes/SKILL.md`).
- **Mechanical doc alignment:** Updates strictly entailed by an already-approved change (changelog entry, current-fact sync in `README.md`/`docs/**`/`AGENTS.md`, link/anchor repairs, required note transitions) are authorized by that change's approval. Report them and add no new rules, rationale, or unimplemented claims. Historical artifacts (`docs/reports/wheel-zoom-fix-audit.html`, `scripts/archive/workspace-controller/`, `docs/history.md`) stay byte-identical.
- **Testing boundary:** Host Blood changes (`src/*.blood`, `package.blood`, `workspace.blood`) must pass `blood check .`, `blood lint .` (0 findings in `src/*.blood`), and `blood test 'hippocompass.' --engine native`. Pure in-app PsychoScript content edits (`scripts/proof/**`, `scripts/extensions/**`) do not require new host tests; update `docs/changelog.md` factually.
- **Knowledge model:** `AGENTS.md` is the concise always-on rule set; `docs/` holds present-tense current facts (see [docs/AGENTS.md](docs/AGENTS.md)), with open problems in [docs/problems.md](docs/problems.md); `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md` holds bounded decision records (no global `INDEX.md`; retrieve by `scope` frontmatter via `agent-notes`). Validate docs/notes with the `repo-checks` skill (`.agents/skills/repo-checks/SKILL.md`).

## Core invariants

- **Microkernel / thin generic host:** Long-term goal is an OS-like workspace where users customize or replace behavior in PsychoScript without recompiling the host. Keep proof-/app-specific logic out of `src/*.blood`; config keys outside `input.keymap` / legacy `input.bindings` stay opaque. See [docs/architecture.md](docs/architecture.md).
- **Empty workspace invariant:** Default `RootScene` has only native `Camera`, `Background`, and `Grid`—no default `Content`/`Element`, no script VM, no panels/toolbars/open menu. Session-only freehand ink, native wheel, middle-pan, and hold-menu work here.
- **Layer boundaries:**
  - `Viewport` owns runtime size; `CameraController` owns pose/persistence/`ViewTransform`; `RootScene` owns the 7-kind node tree; `ToolLayer` sits above the scene.
  - Layer-1 `PointerGestureRecognizer` (`src/input.blood`) owns raw screen-space pointer input (`Raw` vs. `Managed` lanes, `LONG_PRESS_CLICK_SLOP`, immediate `pointer.move`); Layer-2 `HostState` (`src/host.blood`) dispatches only resolved `PointerAction`s.
  - Active and completed ink share prefix-stable streaming LOD simplification (`src/drawing.blood`) and `1024×1024` world-space tiling (`src/view.blood`).
- **Scripting & sandbox:** Content and opt-in extension VMs (`--extensions`) get `@rune/ui` and host `@app/*` capabilities (`camera`, `config`, `nodes`, `tools`, `commands`, `slots`, `overlays`, `ink`, `selection`, narrow context/leader `input`, `signals`); scripted `Element`s run isolated per-node VMs; reload uses generation transactions with rollback. No fs/net/process/coding-agent capabilities (`psychoscript` has `caps: []`). See [docs/scripting.md](docs/scripting.md).
- **Durable state & pins:** Only `config.json` and atomic `state/workspace-view.json` (`center` + `zoom`) persist; ink and caches are session-only. Keep `vendor/psychoscript/` patches minimal per [docs/upstream-updates.md](docs/upstream-updates.md).
- **Deferred:** Do not wire or claim unimplemented items listed in [docs/roadmap.md](docs/roadmap.md).

## Commands (repo root)

```bash
blood check .
blood lint .
blood test 'hippocompass.' --engine native
blood build --dev
blood build --release
blood run --release
blood run --release -- --tool scripts/proof
```

## Docs and skills

- [README.md](README.md) · [docs/index.md](docs/index.md) · [docs/development.md](docs/development.md) · [docs/architecture.md](docs/architecture.md) · [docs/scripting.md](docs/scripting.md) · [docs/roadmap.md](docs/roadmap.md) · [docs/problems.md](docs/problems.md) · [docs/promotion.md](docs/promotion.md) · [docs/upstream-updates.md](docs/upstream-updates.md) · [docs/changelog.md](docs/changelog.md)
- Skills: `.agents/skills/agent-notes/SKILL.md` · `.agents/skills/repo-checks/SKILL.md`
