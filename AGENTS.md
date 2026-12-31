# Hippocompass agent guide

Agent-agnostic working rules for Hippocompass on the `blood` branch (native Blood host `src/*.blood` + vendored pure-Blood PsychoScript `vendor/psychoscript/`). Detailed contracts and internals live in `docs/`; do not duplicate them here.

## Workflow and scope

- **Literal scope & approval gate:** Do only what the user asked; propose additions instead of implementing them. Non-trivial changes require alignment, a `proposed/` note, and explicit user approval before implementation; record decisions with the `agent-notes` skill (`.agents/skills/agent-notes/SKILL.md`).
- **Mechanical doc alignment:** Updates strictly entailed by an already-approved change (changelog entry, current-fact sync in `README.md`/`docs/**`/`AGENTS.md`, link/anchor repairs, required note transitions) are authorized by that change's approval. Report them and add no new rules, rationale, or unimplemented claims. Historical artifacts (`docs/reports/wheel-zoom-fix-audit.html`, `scripts/archive/workspace-controller/`, `docs/history/history.md`) stay byte-identical.
- **Testing boundary:** Host Blood changes (`src/*.blood`, `package.blood`, `workspace.blood`) must pass `blood check .`, `blood lint .` (0 findings in `src/*.blood`), and `blood test 'hippocompass.' --engine native`. Pure in-app PsychoScript content edits (`scripts/proof/**`, `scripts/extensions/**`) do not require new host tests; update `docs/history/changelog.md` factually.
- **Knowledge model:** `AGENTS.md` is the concise always-on rule set; `docs/` holds living current-state documentation (`specs/`, `internals/`, `guides/`, `planning/`, `references/`; see [docs/AGENTS.md](docs/AGENTS.md)); `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md` (`proposed/`, `implemented/`, `rejected/`) is an immutable dated+categorized engineering decision log (no global `INDEX.md`; retrieve by `scope` frontmatter via `agent-notes`). Validate docs/notes with `repo-checks` (`.agents/skills/repo-checks/SKILL.md`).

## Core invariants

- **Microkernel / thin generic host:** Long-term goal is an OS-like workspace where users customize or replace behavior in PsychoScript without recompiling the host. Keep proof-/app-specific logic out of `src/*.blood`; config keys outside `input.keymap` / legacy `input.bindings`, `scene.nodes`, `extensions`, and opt-in `opencode.enabled` stay opaque. See [docs/specs/architecture.md](docs/specs/architecture.md).
- **Empty workspace invariant:** Default `RootScene` has only native `Camera`, `Background`, and `Grid`—no default `Content`/`Element`, no script VM, no panels/toolbars/open menu. Freehand ink, native wheel, middle-pan, and hold-menu work here (Day-0 startup starts empty and writes no `state/workspace.json` until mutated).
- **Layer boundaries:**
  - `Viewport` owns runtime size; `CameraController` owns pose/persistence/`ViewTransform`; `RootScene` owns the 7-kind node tree; `ToolLayer` sits above the scene.
  - Layer-1 `PointerGestureRecognizer` (`src/input.blood`) owns raw screen-space pointer input (`Raw` vs. `Managed` lanes, `LONG_PRESS_CLICK_SLOP`, immediate `pointer.move`); Layer-2 `HostState` (`src/host.blood`) dispatches only resolved `PointerAction`s. See [docs/internals/input-pipeline.md](docs/internals/input-pipeline.md).
  - Active and completed ink share `f64` world/stroke precision, adaptive Stage-1 smoothing (`STREAMLINE_ALPHA = 0.45` ramping to `0.95` on fast steps), prefix-stable C1-smooth streaming simplification (`src/drawing.blood`), intrinsic scale-octave tiling (`Map<i32, ScaleOctave>`, `[0, 256]` octave-normalized tiles, lazy `Full`/`Mid`/`Low` tiers, O(1) `< 1.5 px` sub-pixel culling), and a viewport-clipped `f64` super-zoom fast path (`rel_zoom > 16.0`) with camera-relative transforms (`src/view.blood`). See [docs/internals/ink-pipeline.md](docs/internals/ink-pipeline.md).
- **Scripting & sandbox:** Content (`--tool`), opt-in extensions (`--extensions`), config-driven extensions (`config.json` `extensions`, local + async non-blocking GitHub fetches via `GithubFetchRuntime` / `IoChild`), configured `scene.nodes`, and published `WorkspaceApp` mini-apps get `@rune/ui` and scoped `@app/*` capabilities (`camera`, `config`, `nodes`, `tools`, `commands`, `slots`, `overlays`, `ink`, `history`, `selection`, `clipboard`, narrow context/leader `input`, `signals`, `workspace`; studio-only `shapes`, opt-in loopback `agent`, and `config.extensionStatus()` are denied in `WorkspaceApp`, `NodeVm`, and GitHub `ConfigExtension` VMs); scripted `Element`s run isolated per-node VMs; reload uses generation transactions with rollback. `vendor/psychoscript/` stays `caps: []` (zero fs/net/process); host `package.blood` holds `.Net`/`.Random`/`.Process` for opt-in OpenCode loopback and async GitHub extension clones. See [docs/specs/scripting.md](docs/specs/scripting.md) and [docs/internals/script-runtime.md](docs/internals/script-runtime.md).
- **Durable state & pins:** `config.json`, atomic `state/workspace-view.json` (`center` + `zoom`), and schema-v1 atomic `state/workspace.json` (ink strokes + pen defaults, host-owned `Element` nodes, `ScriptUnit` bounds/lifecycle/hot-state snapshots, `workspaceApps` + hot states, `sharedResources`, `shapes`, and `archivedSketches`; Day-0 blank invariant) persist; viewport size, selection, overlays, and render caches remain session-only. Keep `vendor/psychoscript/` patches minimal per [docs/guides/upstream-updates.md](docs/guides/upstream-updates.md).
- **Deferred:** Do not wire or claim unimplemented items listed in [docs/planning/roadmap.md](docs/planning/roadmap.md).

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

- [README.md](README.md) · [docs/index.md](docs/index.md) · [specs](docs/specs/architecture.md) · [internals](docs/internals/input-pipeline.md) · [guides](docs/guides/development.md) · [planning](docs/planning/roadmap.md) · [changelog](docs/history/changelog.md)
- Skills: `.agents/skills/agent-notes/SKILL.md` · `.agents/skills/repo-checks/SKILL.md` · `.agents/skills/docs-bootstrap/SKILL.md`
