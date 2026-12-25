---
name: repo-checks
description: Optional advisory read-only repository checks — Markdown relative links/anchors, fences, whitespace/final newlines, delegated note validation, and configurable Git changed-path/scope checks. Use when validating docs/notes or scoped changes; review remains authoritative.
---

# Repo Checks

Optional advisory checks for documentation/notes hygiene and scoped Git changes.
They are read-only and never replace reviewer/executor judgment about intent,
scope, rationale, or alternatives.

## Helper CLI

Run the bundled stdlib-only Python 3 script beside this skill:

```bash
python3 .opencode/skills/repo-checks/scripts/check_repo.py --help
```

Common invocations (use `--root`, `--include`, `--exclude`, and Git scope flags
for different repository layouts; no project-specific paths are baked in):

```bash
# Markdown checks over the repository's Markdown files
python3 .opencode/skills/repo-checks/scripts/check_repo.py --root .

# Markdown checks plus advisory note validation delegated to agent-notes
python3 .opencode/skills/repo-checks/scripts/check_repo.py --root . --notes

# Scope checks for a working tree against a base, or committed range
python3 .opencode/skills/repo-checks/scripts/check_repo.py --root . \
  --base origin/main --allowed 'docs/**' --unchanged 'AGENTS.md' \
  --require-clean --diff-check
```

Markdown mode checks relative links and heading anchors, balanced code fences,
trailing whitespace, and final newlines over configurable `--include` globs
(default `**/*.md`). `--notes` invokes the sibling `agent-notes` validator when
requested. Scope mode checks changed paths against `--allowed`/`--unchanged`
paths or globs, optional clean status, and `git diff --check` using Git base
and optional head revisions.

## Output and progressive disclosure

- Default output is compact and bounded: a summary plus capped errors
  (`--limit`, default 20).
- `--json` emits structured results; `--verbose` prints all text errors.
- Detailed flags and semantics live in `--help`; load only the options needed.
- Exit code is `0` on pass and `1` on advisory findings/failures; findings are
  still advisory evidence for review, not an automatic merge/approval gate.
