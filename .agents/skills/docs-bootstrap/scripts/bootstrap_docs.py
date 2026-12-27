#!/usr/bin/env python3
"""Stdlib-only scaffolder for a slim, agent-agnostic project documentation and DX layout."""

from __future__ import annotations

import argparse
import datetime as dt
import sys
from pathlib import Path
from typing import Dict, List, Tuple

TEMPLATES_DIR = Path(__file__).resolve().parent.parent / "templates"

BASE_TARGETS: Tuple[Tuple[str, str], ...] = (
    ("AGENTS.md", "AGENTS.md"),
    ("README.md", "README.md"),
    ("docs-AGENTS.md", "docs/AGENTS.md"),
    ("docs-index.md", "docs/index.md"),
    ("specs-architecture.md", "docs/specs/architecture.md"),
    ("guides-development.md", "docs/guides/development.md"),
    ("planning-roadmap.md", "docs/planning/roadmap.md"),
    ("planning-problems.md", "docs/planning/problems.md"),
    ("history-changelog.md", "docs/history/changelog.md"),
)

OPTIONAL_INTERNALS_TARGET: Tuple[str, str] = (
    "internals-subsystem.md",
    "docs/internals/example-subsystem.md",
)


def render(template_text: str, mapping: Dict[str, str]) -> str:
    out = template_text
    for key, val in mapping.items():
        out = out.replace("{{" + key + "}}", val)
    if not out.endswith("\n"):
        out += "\n"
    return out


def main(argv: List[str]) -> int:
    parser = argparse.ArgumentParser(
        description="Bootstrap a slim, agent-agnostic documentation and DX layout in a target repository."
    )
    parser.add_argument(
        "--root",
        required=True,
        help="Target repository root directory (created if missing).",
    )
    parser.add_argument(
        "--name",
        default="",
        help="Project display name (defaults to target directory name).",
    )
    parser.add_argument(
        "--summary",
        default="Short one-line description of the project.",
        help="One-line project summary for README.md.",
    )
    parser.add_argument(
        "--date",
        default=dt.date.today().isoformat(),
        help="YYYY-MM-DD date for the initial changelog heading (default: today).",
    )
    parser.add_argument(
        "--include-internals-example",
        action="store_true",
        help="Also create docs/internals/example-subsystem.md from template.",
    )
    parser.add_argument(
        "--force",
        action="store_true",
        help="Overwrite existing files instead of skipping them.",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Print planned actions without writing files.",
    )
    args = parser.parse_args(argv)

    root = Path(args.root).resolve()
    project_name = args.name.strip() or root.name
    mapping = {
        "PROJECT_NAME": project_name,
        "PROJECT_SUMMARY": args.summary.strip(),
        "DATE": args.date.strip(),
    }

    targets: List[Tuple[str, str]] = list(BASE_TARGETS)
    if args.include_internals_example:
        targets.append(OPTIONAL_INTERNALS_TARGET)

    created: List[str] = []
    skipped: List[str] = []
    for tpl_name, rel_dst in targets:
        tpl_path = TEMPLATES_DIR / tpl_name
        if not tpl_path.is_file():
            print(f"error: missing template: {tpl_path}", file=sys.stderr)
            return 2
        dst = root / rel_dst
        if dst.exists() and not args.force:
            skipped.append(rel_dst)
            continue
        rendered = render(tpl_path.read_text(encoding="utf-8"), mapping)
        if not args.dry_run:
            dst.parent.mkdir(parents=True, exist_ok=True)
            dst.write_text(rendered, encoding="utf-8")
        created.append(rel_dst)

    mode = "DRY-RUN" if args.dry_run else "OK"
    print(f"{mode}: {len(created)} created, {len(skipped)} skipped in {root}")
    for rel in created:
        print(f"  + {rel}")
    for rel in skipped:
        print(f"  = {rel} (exists)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
