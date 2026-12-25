---
status: implemented
category: process
topic: project bootstrap OpenCode configuration
scope:
  - "templates/project/**"
  - "scripts/bootstrap-project.sh"
  - "README.md"
  - "AGENTS.md"
  - "docs/changelog.md"
decided: 2026-12-25
supersedes: []
superseded_by: []
---

# Project bootstrap OpenCode configuration

## Problem

Contributors cloning hippocompass do not have the user's global OpenCode configuration (`~/.config/opencode`), so the primary/planner/executor/reviewer/builder workflow, decision-note skill, repo-checks skill, and supporting project configuration are unavailable. The existing `/adopt-principles` command in the global configuration is an interactive inspect/migrate flow and cannot be carried in hippocompass as-is.

Bootstrap assets also must not live under OpenCode-discovered paths (`.opencode/`, root or nested `AGENTS.md`, or `.agents/`) during development, because that would activate them in the user's local repository and OpenCode configuration before a deliberate bootstrap. The approved scope is dormant project bootstrap templates and a Bash script in hippocompass; no global configuration, application behavior, or runtime code changes.

The affected paths are `templates/project/**`, `scripts/bootstrap-project.sh`, `README.md`, `AGENTS.md`, and `docs/changelog.md`. Documentation stays current-fact material under the repository knowledge rules in [repository knowledge structure](../../implemented/process/2026-12-24-knowledge-structure.md).

## Decision

**Dormant template source.** Add `templates/project/` as the single source of truth. Source names are not OpenCode-discovered names and map to target paths at install time:

- `templates/project/AGENTS.src.md` → `<target>/AGENTS.md` (generic project rules skeleton);
- `templates/project/opencode/opencode.jsonc` → `<target>/.opencode/opencode.jsonc`;
- `templates/project/opencode/agents/*.md` → `<target>/.opencode/agents/*.md`;
- `templates/project/opencode/skills/agent-notes/**` → `<target>/.opencode/skills/agent-notes/**`;
- `templates/project/opencode/skills/repo-checks/**` → `<target>/.opencode/skills/repo-checks/**`.

No `.opencode/`, `AGENTS.md`, or `.agents/` directory exists in the template source tree, and the source AGENTS file stays under its `.src.md` name so even nested discovery cannot load it. The existing hippocompass `.opencode/opencode.jsonc` and `.opencode/references/codemode/` are left untouched.

**Portable workflow assets.** Copy the five custom agents (`primary`, `planner`, `executor`, `builder`, `reviewer`) with their role behavior and permissions, plus the `agent-notes` and `repo-checks` skills with bundled scripts/templates. The sub-agents (`planner`, `executor`, `builder`, `reviewer`) carry no `model` pin in their frontmatter: model selection is inherited from the contributor's session/config (or chosen explicitly), so agent definitions never force a model. Primary likewise carries no forced model pin unless a contributor opts in. Genericize publish-script and config-source-specific wording in agent prompts; use repo-relative `.opencode/skills/...` example paths in the repo-checks skill. No `hex` skill and no `/adopt-principles` command are shipped; the script replaces that command's role. Because agents are discovered from `.opencode/agents/`, contributors choose which sub-agents to enable by keeping or removing their agent files; the bootstrap ships all five but none is mandatory.

**Portable project configuration.** `templates/project/opencode/opencode.jsonc` contains only project-safe workflow settings: `$schema`, `default_agent` set to `primary`, the sudo-deny/pkexec-allow permission pair, and the Code Mode/subagent workflow flags used by the roles. It excludes provider blocks/API credentials, model overrides, personal MCP/LSP paths (for example `/home/han`), and plugins.

**Notes taxonomy.** The generic AGENTS skeleton and the `agent-notes` skill define the status/category taxonomy. The script ensures the target `.agents/notes/` root exists but does not create empty status/category placeholder directories or fabricate notes. Existing target notes are preserved.

**Bootstrap script and overwrite rules.** Add `scripts/bootstrap-project.sh` (Bash), requiring an explicit target directory argument; it does not default to the current directory. It maps and copies the dormant templates into the target, overwriting target `AGENTS.md` and matching `.opencode` files, without git operations or writes outside the target. Before overwriting, it backs up every existing target item it will replace to the sibling directory `<target>.backup-<timestamp>/` preserving relative paths. Unrelated target files and existing target notes are preserved. It is deterministic full setup, not an interactive inspect/migrate/approve flow.

After copying mapped files, the script ensures `<target>/.gitignore` ignores `/.opencode/` and `/AGENTS.md` by appending only missing patterns under a marked block (creating the file if absent, preserving existing entries/comments and a missing trailing newline; `.agents/notes/` is not ignored); an existing `.gitignore` that is modified is backed up in the sibling backup first. Pass `--no-gitignore` to skip modifying `.gitignore` so generated live files stay trackable; the completion output reports the skip. Existing symlinks anywhere under the mapped `.opencode/agents/` or `.opencode/skills/` destination trees are rejected before writing so installation never follows links outside the target.

**Repository facts and guardrails.** `README.md` documents how contributors run the script and that generated live files stay local/untracked unless the contributor commits them. Root `AGENTS.md` records that bootstrap templates remain dormant under `templates/project/` and are not placed in live `.opencode/`, `AGENTS.md`, or `.agents/` paths in this repository. `docs/changelog.md` records the tooling addition.

**Precedence limitation.** OpenCode loads project `.opencode` configuration and skills with project precedence over same-ID/duplicate global definitions where OpenCode defines precedence, so project definitions win for matching configuration keys and skill IDs. `AGENTS.md` instructions are combined rather than overridden (global file first, project file later), so project guidance cannot suppress a contributor's global instructions; the skeleton states that project rules take precedence on conflict as guidance, not a technical override.

## Alternatives considered

- **Commit live project configuration under `.opencode/` and root `AGENTS.md`** — strongest case: config works automatically on clone with no setup step and contributors cannot forget it. Rejected because it activates bootstrap assets in the user's own checkout immediately and violates the dormant-assets constraint; generated configuration stays an explicit, opt-in script action.
- **Keep configuration global and reuse `/adopt-principles`** — strongest case: one personal configuration source, and interactive migration can preserve a project's existing docs and rules. Rejected because contributors do not have the user's global configuration and the approved bootstrap is deterministic and backup-safe rather than an interactive migration; the command is replaced.
- **Stage under `config-src/` mirroring the global layout** — strongest case: familiar from the opencode-workflow repository and easy to compare with global files. Rejected because this feature maps to each target project's `.opencode` tree and needs explicit source-to-target renaming (`AGENTS.src.md` → `AGENTS.md`); `templates/project/` makes the target mapping clear and keeps global staging semantics out of hippocompass.
- **Ship the exact global configuration minus secrets** — strongest case: reproduces the user's exact agent models and environment settings. Rejected because model pins, personal MCP/LSP paths, and provider assumptions are not portable; project copies keep portable workflow behavior and inherit the contributor's model.
- **Pre-create all `.agents/notes/<status>/<category>/` directories or starter notes** — strongest case: makes every taxonomy category visible from day one. Rejected because repository rules prohibit empty placeholder directories and fabricated decisions; the AGENTS skeleton and skill document taxonomy, and directories are created when real notes exist.
- **Default the script to the current directory or install a slash-command wrapper** — strongest case: fewer arguments and discoverability from the TUI. Rejected because the approved target must be explicit to avoid accidental writes in hippocompass, and `/adopt-principles` is retired rather than wrapped; no command is shipped.

## Consequences

- **Benefit:** contributors can reproduce the OpenCode agent/notes workflow without any global configuration; template assets remain inert in the source repository; one dormant source tree feeds an explicit, backup-safe project bootstrap; sub-agent definitions carry no model pin so contributors choose/select their own model and may enable only the sub-agents they want; application code, runtime behavior, and global configuration stay unchanged.
- **Cost / trade-off:** the templates derive from the user's global workflow files and can drift, so they require maintenance; contributors must run the script manually and generated files remain local/untracked unless committed; overwriting can replace an existing target `AGENTS.md` or matching `.opencode` files (mitigated by timestamped backups); project configuration cannot override concatenated global `AGENTS.md` instructions; the script depends on Bash and ordinary filesystem tools.
- **Verification scope:** exercise the script in a disposable target directory (path mapping, backup creation, overwrite behavior, preservation of unrelated files and existing notes), then run documentation link/note checks and `git diff --check`; no Cargo build or application tests are needed for this tooling/docs change.
