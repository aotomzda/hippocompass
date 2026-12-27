---
name: docs-bootstrap
description: Bootstrap a clean, slim, agent-agnostic documentation and DX layout for any new project — concise AGENTS.md and README.md, structured docs/ (specs, internals, guides, planning, history), and an immutable dated+categorized decision log under .agents/notes/.
---

# Docs Bootstrap

Scaffolds a minimal, agent-agnostic documentation and developer-experience (DX) layout for any new or existing repository without bloating root files or coupling to a specific coding agent.

## Target layout

~~~
.
├── AGENTS.md                       # Slim always-on agent rules, invariants, commands, skills/docs map
├── README.md                       # Concise overview, quick start, build/test commands, docs map, license
├── .agents/
│   ├── notes/                      # Immutable dated+categorized decision log (proposed/implemented/rejected)
│   └── skills/                     # Agent-agnostic skills (agent-notes, repo-checks, docs-bootstrap)
└── docs/
    ├── AGENTS.md                   # Docs editing conventions
    ├── index.md                    # Top-level documentation map
    ├── specs/                      # Living contracts & boundaries (architecture.md, ...)
    ├── internals/                  # Focused living implementation details per core subsystem
    ├── guides/                     # Operational & contributor guides (development.md, ...)
    ├── planning/                   # Forward-looking roadmap & current open problems
    │   ├── roadmap.md
    │   └── problems.md
    ├── history/                    # Forward-going changelog (and optional milestone history)
    │   └── changelog.md
    ├── references/                 # Optional external design references
    └── reports/                    # Optional static reports/audits
~~~

## Design principles

1. **Slim root entrypoints:** Keep `AGENTS.md` and `README.md` short (~2–5 KB each). Link to `docs/` instead of duplicating specs or operational manuals.
2. **Agent-agnostic DX:** Use `AGENTS.md` + `.agents/skills/` + `.agents/notes/` rather than vendor-specific config folders.
3. **Separate living state from decision history:**
   - `docs/specs/` owns current contracts and boundaries (present tense).
   - `docs/internals/` owns focused living implementation details per subsystem (present tense, small per-module files).
   - `docs/guides/` owns setup, diagnostics, profiling, and upgrade guides.
   - `docs/planning/` separates deferred ideas (`roadmap.md`) from current open issues (`problems.md`).
   - `.agents/notes/{proposed,implemented,rejected}/<category>/yyyy-mm-dd-topic.md` is an immutable dated+categorized engineering decision log (problem, decision + key implementation details, alternatives rejected, consequences/verification; no global `INDEX.md`, no `archived/`).

## Bootstrap workflow

1. **Inspect the target repository** (`ls`, existing `README.md`/`AGENTS.md`/`docs/`, language/build commands).
2. **Gather minimal project facts** (if not obvious from the repo): project name, one-line summary, build/check/test/run commands, and license.
3. **Scaffold without clobbering existing files:**
   ```bash
   python3 .agents/skills/docs-bootstrap/scripts/bootstrap_docs.py \
     --root /path/to/repo \
     --name "ProjectName" \
     --summary "Short one-line description."
   ```
   Use `--dry-run` first to preview; existing files are skipped unless `--force` is passed.
4. **Customize placeholders:** fill in real build/test commands in `AGENTS.md` and `README.md`, high-level invariants in `docs/specs/architecture.md`, and add focused subsystem files under `docs/internals/` as core modules solidify.
5. **Validate:** run `repo-checks` (`check_repo.py --root <repo> --notes`) to verify all relative links, heading anchors, code fences, trailing whitespace, and final newlines.

## Helper CLI

`scripts/bootstrap_docs.py` is stdlib-only Python 3. Run `--help` for flags (`--root`, `--name`, `--summary`, `--dry-run`, `--force`, `--include-internals-example`). Templates live in `templates/`.
