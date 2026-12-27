# Architecture

Current architecture of {{PROJECT_NAME}}. Rationale and rejected alternatives live in `.agents/notes/implemented/`; deep subsystem implementation details live in `docs/internals/`.

## Ownership boundaries

- Document the core modules/layers and what each owns (and does not own).

## Module map

| Module | Responsibility |
| --- | --- |
| `<module>` | `<responsibility>` |

## Core invariants

- List non-negotiable system invariants in present tense.

## Persistence and configuration

- State what persists on disk vs. what is session-only in memory.
