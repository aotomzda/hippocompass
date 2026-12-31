# Documentation

Documentation map for {{PROJECT_NAME}}. `docs/` holds living current-state documentation; `.agents/notes/` holds the immutable dated+categorized engineering decision log.

## Specs (living contracts)

- [Architecture](specs/architecture.md): system overview, ownership boundaries, module map, and core invariants.

## Internals (living implementation details)

- Add focused per-subsystem implementation docs under `docs/internals/` as core modules solidify.

## Guides

- [README](../README.md): overview, quick start, build/test commands, and license.
- [Development](guides/development.md): local setup, environment variables, diagnostics, and profiling.
- [AGENTS.md](../AGENTS.md) and [docs/AGENTS.md](AGENTS.md): agent-agnostic workflow rules and docs editing conventions.

## Planning

- [Roadmap](planning/roadmap.md): explicitly deferred/next ideas and open rationale questions.
- [Open problems](planning/problems.md): current known problems with area, impact, evidence, mitigations, and next investigations.

## History

- [Changelog](history/changelog.md): forward-going changelog.

## References

- Add external design references and research notes under `docs/references/` and link them here.

## Decision log (`.agents/notes/`)

Dated, categorized engineering decision log under `.agents/notes/<status>/<category>/yyyy-mm-dd-topic.md` (`proposed/`, `implemented/`, `rejected/`). There is no global note index; frontmatter `scope` and topic are the retrieval index (see `.agents/skills/agent-notes/SKILL.md`).
