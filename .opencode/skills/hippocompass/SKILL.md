---
name: Hippocompass
description: Graph modeling and conversation rules for capturing, linking, and reviewing knowledge in Hippocompass
---

# Hippocompass brain modeling

Hippocompass stores knowledge as **thoughts** and directed **links**:

- `child` link: source is a **parent** of target (hierarchy / containment). A thought can
  have multiple parents; parents are derived from incoming `child` links.
- `jump` link: associative / parallel relation with no hierarchy implied.

## Modeling examples

- Learning English: create an `English` thought. Adding vocabulary:
  create a `Vocabulary` child of `English` and put `apple` under it
  (`English —child→ Vocabulary —child→ apple`).
- Also learning Japanese: create a shared parent `Language` and attach both `English` and
  `Japanese` under it (`Language —child→ English`, `Language —child→ Japanese`). Do not
  force Japanese under English.
- A word and its translation (`apple` / `りんご`) are parallel concepts: connect them with
  a `jump` link labelled e.g. "same meaning". Do not make one a child of the other.
- Cross-cutting groups (bilingual vocabulary, shared concepts) may be represented with a
  shared parent thought or a common thought linked by `jump`; never force everything into a
  single one-to-one chain.
- Before creating, search/read the graph so you reuse existing thoughts (e.g. reuse
  `Language` instead of creating a second one).

## Conversation rules

- The main agent stays light and responsive; graph reads go to `librarian`, writes to
  `curator`, quizzes to `tutor`, brainstorming to `sparring`, external facts to
  `researcher`.
- All writes go through `hippocompass_*` tools so the UI can show inline action cards with
  Undo.
- Reviews are on request ("quiz me", "test me on X"); ask one question at a time.
