#!/usr/bin/env python3
"""Generic advisory helper CLI for indexed decision notes under .agents/notes/."""

from __future__ import annotations

import argparse
import ast
import datetime as dt
import fnmatch
import json
import re
import subprocess
import sys
import unicodedata
from pathlib import Path
from typing import Any, Dict, Iterable, List, Optional, Sequence, Tuple

STATUSES = ("proposed", "implemented", "rejected")
CATEGORIES = (
    "feature",
    "bug-fix",
    "simplification",
    "architecture",
    "process",
    "testing",
)
REQUIRED_FIELDS = (
    "status",
    "category",
    "topic",
    "scope",
    "decided",
    "supersedes",
)
OPTIONAL_FIELDS = ("superseded_by",)
FIXED_SECTIONS = ("Problem", "Decision", "Alternatives considered", "Consequences")
NOTE_NAME_RE = re.compile(r"^(\d{4}-\d{2}-\d{2})-([^\s/\\]+)\.md$")
DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
HEADING_RE = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
FENCE_RE = re.compile(r"^ {0,3}(`{3,}|~{3,})(.*)$")
LINK_RE = re.compile(r"!?\[[^\]]*\]\(([^)\n]+)\)")


class NoteError(ValueError):
    """Raised for malformed note structure or frontmatter."""


def default_repo_root() -> Path:
    try:
        result = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"],
            cwd=str(Path.cwd()),
            text=True,
            capture_output=True,
            check=False,
        )
        if result.returncode == 0 and result.stdout.strip():
            return Path(result.stdout.strip()).resolve()
    except OSError:
        pass
    return Path.cwd().resolve()


def resolve_root(value: Optional[str]) -> Path:
    root = Path(value).expanduser() if value else default_repo_root()
    return root.resolve()


def notes_dir_for(root: Path) -> Path:
    return root / ".agents" / "notes"


def rel_path(path: Path, root: Path) -> str:
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except ValueError:
        return path.as_posix()


def is_within(path: Path, root: Path) -> bool:
    try:
        path.resolve().relative_to(root.resolve())
        return True
    except ValueError:
        return False


def normalize_scope_path(value: str) -> str:
    value = value.strip().replace("\\", "/")
    while value.startswith("./"):
        value = value[2:]
    return value.rstrip("/") if value.endswith("/") and value != "/" else value


def scope_matches(input_path: str, pattern: str) -> bool:
    path = normalize_scope_path(input_path)
    glob = normalize_scope_path(pattern)
    if not glob:
        return False
    if fnmatch.fnmatchcase(path, glob):
        return True
    if glob.endswith("/**"):
        base = glob[:-3]
        return path == base or path.startswith(base + "/")
    if glob.endswith("/"):
        return path == glob.rstrip("/") or path.startswith(glob)
    return False


def parse_date(value: str) -> Optional[dt.date]:
    if not DATE_RE.match(value):
        return None
    try:
        return dt.date.fromisoformat(value)
    except ValueError:
        return None


def parse_scalar(raw: str) -> Any:
    raw = raw.strip()
    if raw == "":
        return ""
    if raw == "[]":
        return []
    if raw.startswith("[") and raw.endswith("]"):
        inner = raw[1:-1].strip()
        if not inner:
            return []
        # Support JSON-style and simple single-quoted comma-separated lists.
        try:
            value = ast.literal_eval("[" + inner + "]")
            if isinstance(value, list):
                return value
        except (SyntaxError, ValueError):
            pass
        return [part.strip().strip("\"'") for part in inner.split(",") if part.strip()]
    if (raw.startswith('"') and raw.endswith('"')) or (
        raw.startswith("'") and raw.endswith("'")
    ):
        try:
            return ast.literal_eval(raw)
        except (SyntaxError, ValueError) as exc:
            raise NoteError(f"invalid quoted value: {raw}") from exc
    return raw


def split_frontmatter(text: str) -> Tuple[List[str], str]:
    lines = text.split("\n")
    if not lines or lines[0] != "---":
        raise NoteError("missing opening frontmatter delimiter ---")
    closing = None
    for idx in range(1, len(lines)):
        if lines[idx] == "---":
            closing = idx
            break
    if closing is None:
        raise NoteError("missing closing frontmatter delimiter ---")
    fm_lines = lines[1:closing]
    body = "\n".join(lines[closing + 1 :])
    return fm_lines, body


def parse_frontmatter(lines: Sequence[str]) -> Dict[str, Any]:
    fields: Dict[str, Any] = {}
    i = 0
    while i < len(lines):
        line = lines[i]
        if not line.strip():
            i += 1
            continue
        if line.startswith((" ", "\t")):
            raise NoteError(f"unexpected indented frontmatter line: {line!r}")
        match = re.match(r"^([A-Za-z_][A-Za-z0-9_-]*):(?:\s*(.*))?$", line)
        if not match:
            raise NoteError(f"unsupported frontmatter line: {line!r}")
        key = match.group(1)
        raw = (match.group(2) or "").strip()
        if key in fields:
            raise NoteError(f"duplicate frontmatter field: {key}")
        if raw == "":
            items: List[Any] = []
            j = i + 1
            saw_item = False
            while j < len(lines):
                stripped = lines[j].strip()
                if stripped.startswith("- "):
                    items.append(parse_scalar(stripped[2:].strip()))
                    saw_item = True
                    j += 1
                    continue
                if stripped == "":
                    j += 1
                    continue
                break
            if saw_item:
                fields[key] = items
                i = j
                continue
            fields[key] = ""
        else:
            fields[key] = parse_scalar(raw)
        i += 1
    return fields


def read_note(path: Path) -> Tuple[Dict[str, Any], str]:
    text = path.read_text(encoding="utf-8")
    fm_lines, body = split_frontmatter(text)
    return parse_frontmatter(fm_lines), body


def validate_fields(fields: Dict[str, Any]) -> List[str]:
    errors: List[str] = []
    required = set(REQUIRED_FIELDS)
    allowed = set(REQUIRED_FIELDS) | set(OPTIONAL_FIELDS)
    for key in REQUIRED_FIELDS:
        if key not in fields:
            errors.append(f"missing frontmatter field: {key}")
    for key in fields:
        if key not in allowed:
            errors.append(f"unexpected frontmatter field: {key}")
    if "status" in fields:
        if not isinstance(fields["status"], str) or fields["status"] not in STATUSES:
            errors.append(
                f"invalid status {fields['status']!r}; expected one of {', '.join(STATUSES)}"
            )
    if "category" in fields:
        if not isinstance(fields["category"], str) or fields["category"] not in CATEGORIES:
            errors.append(
                f"invalid category {fields['category']!r}; expected one of {', '.join(CATEGORIES)}"
            )
    if "topic" in fields:
        if not isinstance(fields["topic"], str) or not fields["topic"].strip():
            errors.append("topic must be a non-empty string")
    if "scope" in fields:
        value = fields["scope"]
        if not isinstance(value, list) or not value:
            errors.append("scope must be a non-empty list of path/glob strings")
        else:
            for item in value:
                if not isinstance(item, str) or not item.strip():
                    errors.append(f"scope entries must be non-empty strings: {item!r}")
    if "decided" in fields:
        value = fields["decided"]
        if not isinstance(value, str) or parse_date(value) is None:
            errors.append(f"decided must be a valid YYYY-MM-DD date: {value!r}")
    for key in ("supersedes", "superseded_by"):
        if key in fields:
            value = fields[key]
            if not isinstance(value, list) or any(
                not isinstance(item, str) or not item.strip() for item in value
            ):
                errors.append(f"{key} must be a list of non-empty path strings")
    return errors


def strip_code_for_markdown(text: str) -> str:
    out: List[str] = []
    in_fence = False
    marker = ""
    for line in text.split("\n"):
        fm = FENCE_RE.match(line)
        if fm:
            if not in_fence:
                in_fence = True
                marker = fm.group(1)[0]
                out.append("")
                continue
            if fm.group(1)[0] == marker:
                in_fence = False
                out.append("")
                continue
        if in_fence:
            out.append("")
        else:
            out.append(re.sub(r"(`+)(.*?)\1", lambda m: " " * len(m.group(0)), line))
    return "\n".join(out)


def slugify_heading(text: str) -> str:
    value = text.strip().lower()
    value = re.sub(r"`", "", value)
    value = re.sub(r"<[^>]*>", "", value)
    value = re.sub(r"[^\w\s-]", "", value)
    value = re.sub(r"\s+", "-", value)
    value = re.sub(r"-+", "-", value)
    return value.strip("-")


def headings_for(text: str) -> List[str]:
    slugs: List[str] = []
    counts: Dict[str, int] = {}
    in_fence = False
    marker = ""
    for line in text.split("\n"):
        fm = FENCE_RE.match(line)
        if fm:
            if not in_fence:
                in_fence = True
                marker = fm.group(1)[0]
            elif fm.group(1)[0] == marker:
                in_fence = False
            continue
        if in_fence:
            continue
        hm = HEADING_RE.match(line)
        if hm:
            base = slugify_heading(hm.group(2))
            count = counts.get(base, 0)
            counts[base] = count + 1
            slugs.append(base if count == 0 else f"{base}-{count}")
    return slugs


def resolve_link_target(source: Path, dest: str) -> Optional[Tuple[Path, str]]:
    dest = dest.strip()
    if dest.startswith("<") and dest.endswith(">"):
        dest = dest[1:-1]
    else:
        dest = dest.split()[0] if dest.split() else dest
    if not dest or re.match(r"^[A-Za-z][A-Za-z0-9+.-]*:", dest) or dest.startswith("//"):
        return None
    hash_idx = dest.find("#")
    raw_path = dest[:hash_idx] if hash_idx >= 0 else dest
    anchor = dest[hash_idx + 1 :] if hash_idx >= 0 else ""
    if not raw_path:
        return source.resolve(), anchor
    try:
        from urllib.parse import unquote

        raw_path = unquote(raw_path)
    except Exception:
        pass
    return (source.parent / raw_path).resolve(), anchor


def scan_inline_links(line: str) -> List[str]:
    results: List[str] = []
    pos = 0
    while True:
        idx = line.find("](", pos)
        if idx == -1:
            break
        if line.rfind("[", 0, idx) == -1:
            pos = idx + 2
            continue
        start = idx + 2
        depth = 1
        j = start
        while j < len(line):
            ch = line[j]
            if ch == "\\":
                j += 2
                continue
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
                if depth == 0:
                    break
            j += 1
        if depth != 0:
            break
        results.append(line[start:j])
        pos = j + 1
    return results


def validate_links(path: Path, body: str) -> List[str]:
    errors: List[str] = []
    stripped = strip_code_for_markdown(body)
    for index, line in enumerate(stripped.split("\n"), start=1):
        for raw_dest in scan_inline_links(line):
            target = resolve_link_target(path, raw_dest)
            if target is None:
                continue
            target_path, anchor = target
            if not target_path.exists():
                errors.append(f"line {index}: broken relative link: {raw_dest}")
                continue
            if anchor and target_path.is_file() and target_path.suffix.lower() == ".md":
                try:
                    content = target_path.read_text(encoding="utf-8")
                except OSError:
                    continue
                a = anchor
                try:
                    from urllib.parse import unquote

                    a = unquote(a)
                except Exception:
                    pass
                if a not in headings_for(content):
                    errors.append(
                        f"line {index}: missing heading anchor #{a} in {target_path.name}"
                    )
    return errors


def validate_body(body: str) -> List[str]:
    errors: List[str] = []
    headings: List[Tuple[int, str]] = []
    in_fence = False
    marker = ""
    for line in body.split("\n"):
        fm = FENCE_RE.match(line)
        if fm:
            if not in_fence:
                in_fence = True
                marker = fm.group(1)[0]
            elif fm.group(1)[0] == marker:
                in_fence = False
            continue
        if in_fence:
            continue
        hm = HEADING_RE.match(line)
        if hm:
            headings.append((len(hm.group(1)), hm.group(2)))
    h1s = [h for lvl, h in headings if lvl == 1]
    if len(h1s) != 1:
        errors.append(f"expected exactly one H1, found {len(h1s)}")
    elif not headings or headings[0][0] != 1:
        errors.append("H1 must be the first heading")
    h2s = [h for lvl, h in headings if lvl == 2]
    if tuple(h2s) != FIXED_SECTIONS:
        errors.append(
            "fixed sections must be exactly: " + " / ".join(FIXED_SECTIONS)
        )
    return errors


def iter_note_files(notes_dir: Path) -> List[Path]:
    if not notes_dir.is_dir():
        return []
    return sorted(path for path in notes_dir.rglob("*.md") if path.is_file())


def validate_notes(root: Path) -> Tuple[int, List[Dict[str, str]]]:
    notes_dir = notes_dir_for(root)
    errors: List[Dict[str, str]] = []
    if not notes_dir.is_dir():
        return 0, [{"path": rel_path(notes_dir, root), "message": "notes directory not found"}]

    checked = 0
    for dirpath in sorted(notes_dir.rglob("*")):
        if dirpath.is_dir():
            try:
                empty = next(dirpath.iterdir(), None) is None
            except OSError:
                empty = False
            if empty:
                errors.append(
                    {"path": rel_path(dirpath, root), "message": "empty placeholder directory"}
                )

    for path in iter_note_files(notes_dir):
        checked += 1
        rel = rel_path(path, root)
        if path.name.lower() == "index.md":
            errors.append({"path": rel, "message": "global INDEX.md is not allowed"})
        relative_parts = path.relative_to(notes_dir).parts
        folder_status: Optional[str] = None
        folder_category: Optional[str] = None
        if len(relative_parts) != 3:
            errors.append(
                {
                    "path": rel,
                    "message": "note path must be <status>/<category>/<file>.md",
                }
            )
        else:
            folder_status, folder_category, filename = relative_parts
            if folder_status not in STATUSES:
                errors.append(
                    {"path": rel, "message": f"invalid status folder: {folder_status}"}
                )
            if folder_category not in CATEGORIES:
                errors.append(
                    {"path": rel, "message": f"invalid category folder: {folder_category}"}
                )
            name_match = NOTE_NAME_RE.match(filename)
            if not name_match:
                errors.append(
                    {"path": rel, "message": "filename must be yyyy-mm-dd-topic.md"}
                )
            elif parse_date(name_match.group(1)) is None:
                errors.append({"path": rel, "message": "filename date is invalid"})
        try:
            fields, body = read_note(path)
        except (OSError, UnicodeError, NoteError) as exc:
            errors.append({"path": rel, "message": f"frontmatter error: {exc}"})
            continue
        field_errors = validate_fields(fields)
        for message in field_errors:
            errors.append({"path": rel, "message": message})
        if folder_status is not None and isinstance(fields.get("status"), str):
            if fields["status"] != folder_status:
                errors.append(
                    {
                        "path": rel,
                        "message": f"status {fields['status']!r} does not match folder {folder_status!r}",
                    }
                )
        if folder_category is not None and isinstance(fields.get("category"), str):
            if fields["category"] != folder_category:
                errors.append(
                    {
                        "path": rel,
                        "message": f"category {fields['category']!r} does not match folder {folder_category!r}",
                    }
                )
        if not path.name.lower() == "index.md":
            for message in validate_body(body):
                errors.append({"path": rel, "message": message})
            for message in validate_links(path, body):
                errors.append({"path": rel, "message": message})
        for link_field in ("supersedes", "superseded_by"):
            value = fields.get(link_field)
            if isinstance(value, list):
                for item in value:
                    if not isinstance(item, str) or not item.strip():
                        continue
                    if Path(item).is_absolute():
                        errors.append(
                            {
                                "path": rel,
                                "message": f"{link_field} path must be repository-relative: {item}",
                            }
                        )
                        continue
                    target = (root / item).resolve()
                    if not is_within(target, root):
                        errors.append(
                            {
                                "path": rel,
                                "message": f"{link_field} path escapes repository: {item}",
                            }
                        )
                    elif target == path.resolve():
                        errors.append(
                            {"path": rel, "message": f"{link_field} must not reference itself"}
                        )
                    elif not target.is_file():
                        errors.append(
                            {
                                "path": rel,
                                "message": f"{link_field} target not found: {item}",
                            }
                        )
    return checked, errors


def query_notes(
    root: Path,
    statuses: Sequence[str],
    categories: Sequence[str],
    scopes: Sequence[str],
    topic: Optional[str],
) -> Tuple[List[Dict[str, Any]], List[str]]:
    notes_dir = notes_dir_for(root)
    matches: List[Dict[str, Any]] = []
    warnings: List[str] = []
    scope_filters = [normalize_scope_path(item) for item in scopes if item.strip()]
    topic_filter = topic.casefold() if topic else None
    for path in iter_note_files(notes_dir):
        try:
            relative_parts = path.relative_to(notes_dir).parts
            folder_status = relative_parts[0] if len(relative_parts) == 3 else ""
            folder_category = relative_parts[1] if len(relative_parts) == 3 else ""
            fields, _body = read_note(path)
        except (OSError, UnicodeError, NoteError) as exc:
            warnings.append(f"{rel_path(path, root)}: skipped: {exc}")
            continue
        note_status = fields.get("status")
        note_category = fields.get("category")
        if not isinstance(note_status, str):
            note_status = folder_status
        if not isinstance(note_category, str):
            note_category = folder_category
        if statuses and note_status not in statuses:
            continue
        if categories and note_category not in categories:
            continue
        note_topic = fields.get("topic")
        if not isinstance(note_topic, str):
            note_topic = ""
        note_scopes = fields.get("scope")
        if not isinstance(note_scopes, list):
            note_scopes = []
        note_scopes = [item for item in note_scopes if isinstance(item, str)]
        if topic_filter:
            haystack = " ".join([note_topic, path.name, path.stem]).casefold()
            if topic_filter not in haystack:
                continue
        if scope_filters:
            if not any(
                scope_matches(requested, pattern)
                for requested in scope_filters
                for pattern in note_scopes
            ):
                continue
        matches.append(
            {
                "path": rel_path(path, root),
                "status": note_status,
                "category": note_category,
                "topic": note_topic,
                "decided": fields.get("decided", ""),
                "scope": note_scopes,
                "supersedes": fields.get("supersedes", []),
                "superseded_by": fields.get("superseded_by", []),
            }
        )
    matches.sort(key=lambda item: item["path"])
    return matches, warnings


def slugify_topic(topic: str) -> str:
    normalized = unicodedata.normalize("NFKD", topic)
    ascii_text = normalized.encode("ascii", "ignore").decode("ascii")
    slug = re.sub(r"[^a-z0-9]+", "-", ascii_text.lower()).strip("-")
    return slug


def scaffold_note(
    root: Path,
    status: str,
    category: str,
    topic: str,
    scopes: Sequence[str],
    decided: str,
    stdout: bool,
) -> Tuple[Optional[Path], str]:
    if status != "proposed":
        raise NoteError("scaffold may only create notes with status proposed")
    if category not in CATEGORIES:
        raise NoteError(f"invalid category: {category}")
    topic = topic.strip()
    if not topic or any(ch in topic for ch in ("\n", "\r", "\x00")):
        raise NoteError("topic must be a non-empty single-line string")
    clean_scopes = [item.strip() for item in scopes if item.strip()]
    if not clean_scopes or any(("\n" in item or "\r" in item) for item in clean_scopes):
        raise NoteError("at least one non-empty single-line --scope is required")
    parsed_date = parse_date(decided)
    if parsed_date is None:
        raise NoteError(f"invalid --date (expected YYYY-MM-DD): {decided}")
    slug = slugify_topic(topic)
    if not slug:
        raise NoteError("topic must contain ASCII letters or digits for a filename slug")
    script_dir = Path(__file__).resolve().parent
    template_path = script_dir.parent / "templates" / "note.md"
    if not template_path.is_file():
        raise NoteError(f"template not found: {template_path}")
    template = template_path.read_text(encoding="utf-8")
    _template_fields, body = split_frontmatter(template)
    body = re.sub(r"^#\s+.*$", lambda _m: f"# {topic}", body, count=1, flags=re.MULTILINE)
    scope_lines = "\n".join(f"  - {json.dumps(item)}" for item in clean_scopes)
    content = (
        "---\n"
        "status: proposed\n"
        f"category: {category}\n"
        f"topic: {json.dumps(topic)}\n"
        "scope:\n"
        f"{scope_lines}\n"
        f"decided: {decided}\n"
        "supersedes: []\n"
        "---\n"
        + body
    )
    if not content.endswith("\n"):
        content += "\n"
    if stdout:
        return None, content
    target = notes_dir_for(root) / "proposed" / category / f"{decided}-{slug}.md"
    if not is_within(target, notes_dir_for(root) / "proposed"):
        raise NoteError("target path escapes the proposed notes directory")
    if target.exists():
        raise NoteError(f"refusing to overwrite existing note: {rel_path(target, root)}")
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(content, encoding="utf-8")
    return target, f"created {rel_path(target, root)}"


def add_root_argument(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--root",
        help="Repository root containing .agents/notes (default: git top-level or cwd).",
    )


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="agent_notes.py",
        description=(
            "Generic advisory helper for indexed decision notes under .agents/notes/. "
            "Read-only except 'scaffold', which only writes under proposed/."
        ),
        epilog="Review and executor final checks remain authoritative.",
    )
    subparsers = parser.add_subparsers(dest="command", required=True)

    query = subparsers.add_parser(
        "query",
        help="Search notes by status/category/scope/topic; compact metadata only.",
    )
    add_root_argument(query)
    query.add_argument(
        "--status", action="append", choices=STATUSES, default=[], help="Filter by status (repeatable)."
    )
    query.add_argument(
        "--category", action="append", choices=CATEGORIES, default=[], help="Filter by category (repeatable)."
    )
    query.add_argument(
        "--scope", action="append", default=[], help="Repository-relative path to match against note scope globs (repeatable)."
    )
    query.add_argument("--topic", help="Case-insensitive substring match on topic/filename.")
    query.add_argument("--limit", type=int, default=20, help="Maximum matches to return; 0 = unlimited (default 20).")
    query.add_argument("--json", action="store_true", help="Emit structured JSON instead of compact lines.")
    query.add_argument("--verbose", action="store_true", help="Include decided/scope metadata in text output.")

    validate = subparsers.add_parser(
        "validate", help="Advisory validation of note frontmatter, taxonomy, sections, links, and references."
    )
    add_root_argument(validate)
    validate.add_argument("--limit", type=int, default=20, help="Maximum text errors to print; 0 = unlimited (default 20).")
    validate.add_argument("--json", action="store_true", help="Emit complete structured JSON results.")
    validate.add_argument("--verbose", action="store_true", help="Print all text errors and checked note count.")

    scaffold = subparsers.add_parser(
        "scaffold", help="Create a proposed note skeleton from templates/note.md (proposed/ only)."
    )
    add_root_argument(scaffold)
    scaffold.add_argument("--status", default="proposed", help="Must be proposed; other statuses are rejected.")
    scaffold.add_argument("--category", required=True, choices=CATEGORIES)
    scaffold.add_argument("--topic", required=True, help="Short note topic; also used for title/filename slug.")
    scaffold.add_argument("--scope", action="append", required=True, help="Scope path/glob governed by the note (repeatable).")
    scaffold.add_argument("--date", default=dt.date.today().isoformat(), help="Decision date YYYY-MM-DD (default today).")
    scaffold.add_argument("--stdout", action="store_true", help="Print skeleton to stdout without writing a file.")
    return parser


def cmd_query(args: argparse.Namespace) -> int:
    root = resolve_root(args.root)
    matches, warnings = query_notes(root, args.status, args.category, args.scope, args.topic)
    for warning in warnings:
        print(warning, file=sys.stderr)
    limit = max(0, args.limit)
    shown = matches if limit == 0 else matches[:limit]
    truncated = limit != 0 and len(matches) > limit
    if args.json:
        print(
            json.dumps(
                {
                    "root": str(root),
                    "total": len(matches),
                    "returned": len(shown),
                    "truncated": truncated,
                    "matches": shown,
                },
                indent=2,
                sort_keys=True,
            )
        )
        return 0
    if not matches:
        print("No matching notes.")
        return 0
    for item in shown:
        if args.verbose:
            scopes = ",".join(item.get("scope", [])) or "-"
            print(
                f"{item['path']} | {item['status']} | {item['category']} | {item['topic']} | decided={item.get('decided','')} | scope={scopes}"
            )
        else:
            print(f"{item['path']} | {item['status']} | {item['category']} | {item['topic']}")
    if truncated:
        print(f"... {len(matches) - len(shown)} more (use --limit or --json)")
    return 0


def cmd_validate(args: argparse.Namespace) -> int:
    root = resolve_root(args.root)
    checked, errors = validate_notes(root)
    if args.json:
        print(
            json.dumps(
                {
                    "root": str(root),
                    "ok": not errors,
                    "notes_checked": checked,
                    "total_errors": len(errors),
                    "errors": errors,
                },
                indent=2,
                sort_keys=True,
            )
        )
        return 0 if not errors else 1
    if not errors:
        if args.verbose:
            print(f"OK: {checked} note(s) validated")
        else:
            print(f"OK: {checked} note(s) validated")
        return 0
    print(f"FAILED: {len(errors)} error(s) across {checked} note(s)")
    limit = max(0, args.limit)
    shown = errors if (args.verbose or limit == 0) else errors[:limit]
    for error in shown:
        print(f"{error['path']}: {error['message']}")
    if not args.verbose and limit and len(errors) > limit:
        print(f"... {len(errors) - limit} more (use --verbose or --json)")
    return 1


def cmd_scaffold(args: argparse.Namespace) -> int:
    root = resolve_root(args.root)
    try:
        target, message = scaffold_note(
            root,
            args.status,
            args.category,
            args.topic,
            args.scope,
            args.date,
            args.stdout,
        )
    except NoteError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    if target is None:
        sys.stdout.write(message)
        return 0
    print(message)
    return 0


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if args.command == "query":
        return cmd_query(args)
    if args.command == "validate":
        return cmd_validate(args)
    if args.command == "scaffold":
        return cmd_scaffold(args)
    parser.print_help()
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
