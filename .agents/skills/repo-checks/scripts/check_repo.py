#!/usr/bin/env python3
"""Generic read-only advisory repository checks for Markdown, notes, and Git scope."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from typing import Any, Dict, Iterable, List, Optional, Sequence, Tuple
from urllib.parse import unquote

DEFAULT_EXCLUDES = ("**/node_modules/**", "**/.git/**", "**/__pycache__/**", "**/templates/**", "**/archive/**")
FENCE_RE = re.compile(r"^ {0,3}(`{3,}|~{3,})(.*)$")
HEADING_RE = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
INLINE_LINK_RE = re.compile(r"!?\[[^\]]*\]\(([^)\n]+)\)")
REF_DEF_RE = re.compile(r"^\s{0,3}\[([^\]]+)\]:\s*(\S+)(?:\s+.*)?$")
REF_USE_RE = re.compile(r"!?\[([^\]]*)\]\[([^\]]*)\]")


class CheckError(ValueError):
    pass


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


def rel_path(path: Path, root: Path) -> str:
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except ValueError:
        return path.as_posix()


def normalize_rel(value: str) -> str:
    value = value.strip().replace("\\", "/")
    while value.startswith("./"):
        value = value[2:]
    return value.rstrip("/") if value.endswith("/") and value != "/" else value


def translate_glob(pattern: str, directory_prefix: bool = False) -> re.Pattern[str]:
    pattern = normalize_rel(pattern)
    if not any(ch in pattern for ch in "*?["):
        escaped = re.escape(pattern)
        suffix = r"(?:/.*)?" if directory_prefix else ""
        return re.compile("^" + escaped + suffix + "$")
    out: List[str] = ["^"]
    i = 0
    while i < len(pattern):
        ch = pattern[i]
        if ch == "*":
            if i + 1 < len(pattern) and pattern[i + 1] == "*":
                i += 2
                if i < len(pattern) and pattern[i] == "/":
                    out.append("(?:.*/)?")
                    i += 1
                else:
                    out.append(".*")
                continue
            out.append("[^/]*")
        elif ch == "?":
            out.append("[^/]")
        elif ch == "[":
            end = pattern.find("]", i + 1)
            if end == -1:
                out.append(r"\[")
            else:
                content = pattern[i + 1 : end]
                if content.startswith("!"):
                    content = "^" + content[1:]
                out.append("[" + content + "]")
                i = end
        else:
            out.append(re.escape(ch))
        i += 1
    out.append("$")
    return re.compile("".join(out))


def path_match(path: str, pattern: str) -> bool:
    path = normalize_rel(path)
    pattern = normalize_rel(pattern)
    if any(ch in pattern for ch in "*?["):
        return bool(translate_glob(pattern).match(path))
    # A plain path matches itself or anything beneath it when it is a directory.
    base = pattern.rstrip("/")
    return path == base or path.startswith(base + "/")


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


def strip_code_for_markdown(text: str) -> Tuple[List[str], List[Tuple[int, str]]]:
    """Blank fence/inline-code content while preserving line numbers; report fence errors."""
    out: List[str] = []
    fence_errors: List[Tuple[int, str]] = []
    fence_char: Optional[str] = None
    fence_len = 0
    fence_line = 0
    for line_no, line in enumerate(text.split("\n"), start=1):
        fm = FENCE_RE.match(line)
        if fm:
            marker = fm.group(1)
            if fence_char is None:
                fence_char = marker[0]
                fence_len = len(marker)
                fence_line = line_no
            elif marker[0] == fence_char and len(marker) >= fence_len and not fm.group(2).strip():
                fence_char = None
                fence_len = 0
            out.append("")
            continue
        if fence_char is not None:
            out.append("")
        else:
            out.append(re.sub(r"(`+)(.*?)\1", lambda m: " " * len(m.group(0)), line))
    if fence_char is not None:
        fence_errors.append((fence_line, "unbalanced code fence (not closed)"))
    return out, fence_errors


def parse_link_destination(raw: str) -> str:
    raw = raw.strip()
    if raw.startswith("<"):
        end = raw.find(">")
        if end != -1:
            return raw[1:end]
    parts = raw.split()
    return parts[0] if parts else ""


def resolve_link(source: Path, raw_dest: str) -> Optional[Tuple[Path, str]]:
    dest = parse_link_destination(raw_dest)
    if not dest:
        return None
    if re.match(r"^[A-Za-z][A-Za-z0-9+.-]*:", dest) or dest.startswith("//"):
        return None
    if dest.startswith("/"):
        # Root/site-absolute links are not repository-relative files.
        return None
    hash_idx = dest.find("#")
    raw_path = dest[:hash_idx] if hash_idx >= 0 else dest
    anchor = dest[hash_idx + 1 :] if hash_idx >= 0 else ""
    if not raw_path:
        return source.resolve(), anchor
    return (source.parent / unquote(raw_path)).resolve(), unquote(anchor)


def check_link_target(
    source: Path, raw_dest: str, line_no: int
) -> List[str]:
    resolved = resolve_link(source, raw_dest)
    if resolved is None:
        return []
    target_path, anchor = resolved
    if not target_path.exists():
        return [f"line {line_no}: broken relative link: {parse_link_destination(raw_dest)}"]
    if anchor and target_path.is_file() and target_path.suffix.lower() == ".md":
        try:
            target_text = target_path.read_text(encoding="utf-8")
        except (OSError, UnicodeError):
            return []
        if anchor not in headings_for(target_text):
            return [
                f"line {line_no}: missing heading anchor #{anchor} in {target_path.name}"
            ]
    return []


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


def check_markdown_file(path: Path, root: Path) -> List[str]:
    rel = rel_path(path, root)
    errors: List[str] = []
    try:
        text = path.read_text(encoding="utf-8")
    except (OSError, UnicodeError) as exc:
        return [f"{rel}: cannot read file: {exc}"]
    lines = text.split("\n")
    if text and not text.endswith("\n"):
        errors.append(f"{rel}: missing final newline")
    for line_no, line in enumerate(text.split("\n"), start=1):
        if re.search(r"[ \t]+$", line):
            errors.append(f"{rel}:{line_no}: trailing whitespace")
    stripped_lines, fence_errors = strip_code_for_markdown(text)
    for line_no, message in fence_errors:
        errors.append(f"{rel}:{line_no}: {message}")
    ref_defs: Dict[str, Tuple[str, int]] = {}
    ref_uses: List[Tuple[str, int, str]] = []
    for line_no, line in enumerate(stripped_lines, start=1):
        def_match = REF_DEF_RE.match(line)
        if def_match:
            label = re.sub(r"\s+", " ", def_match.group(1).strip().casefold())
            dest = parse_link_destination(def_match.group(2))
            if label not in ref_defs:
                ref_defs[label] = (dest, line_no)
            continue
        for raw_dest in scan_inline_links(line):
            errors.extend(
                f"{rel}:{item}" if not item.startswith(rel + ":") else item
                for item in check_link_target(path, raw_dest, line_no)
            )
        for match in REF_USE_RE.finditer(line):
            label = match.group(2) or match.group(1)
            ref_uses.append((re.sub(r"\s+", " ", label.strip().casefold()), line_no, label))
    for label, (dest, line_no) in ref_defs.items():
        for item in check_link_target(path, dest, line_no):
            errors.append(f"{rel}:{item}")
    for label, line_no, raw_label in ref_uses:
        if label not in ref_defs:
            errors.append(f"{rel}:{line_no}: missing reference definition for [{raw_label}]")
            continue
        dest, _def_line = ref_defs[label]
        for item in check_link_target(path, dest, line_no):
            errors.append(f"{rel}:{item}")
    return errors


def discover_markdown_files(
    root: Path, includes: Sequence[str], excludes: Sequence[str]
) -> List[Path]:
    include_patterns = [normalize_rel(p) for p in includes] or ["**/*.md"]
    exclude_patterns = [normalize_rel(p) for p in DEFAULT_EXCLUDES] + [
        normalize_rel(p) for p in excludes if p.strip()
    ]
    compiled_includes = [translate_glob(p) for p in include_patterns]
    compiled_excludes = [translate_glob(p) for p in exclude_patterns]

    def matches_any(rel_value: str, patterns: Sequence[re.Pattern[str]]) -> bool:
        return any(pattern.match(rel_value) for pattern in patterns)

    found: List[Path] = []
    if not root.is_dir():
        return found
    for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
        current = Path(dirpath)
        rel_dir = current.resolve().relative_to(root).as_posix()
        dirnames[:] = sorted(
            dirname
            for dirname in dirnames
            if not (
                rel_dir == "." and dirname == ".git"
                or matches_any(
                    (dirname if rel_dir in ("", ".") else f"{rel_dir}/{dirname}") + "/x",
                    compiled_excludes,
                )
            )
        )
        for filename in sorted(filenames):
            path = current / filename
            if not path.is_file() or path.suffix.lower() != ".md":
                continue
            rel_value = path.resolve().relative_to(root).as_posix()
            if matches_any(rel_value, compiled_excludes):
                continue
            if any(pattern.match(rel_value) for pattern in compiled_includes):
                found.append(path)
    return sorted(set(found))


def run_git(root: Path, args: Sequence[str]) -> Tuple[int, str, str]:
    try:
        result = subprocess.run(
            ["git", *args],
            cwd=str(root),
            text=True,
            capture_output=True,
            check=False,
        )
        return result.returncode, result.stdout, result.stderr
    except OSError as exc:
        return 127, "", str(exc)


def git_repo_ok(root: Path) -> bool:
    code, out, _err = run_git(root, ["rev-parse", "--is-inside-work-tree"])
    return code == 0 and out.strip() == "true"


def git_changed_paths(root: Path, base: Optional[str], head: Optional[str]) -> List[str]:
    if head and not base:
        raise CheckError("--head requires --base")
    args: List[str]
    if base and head:
        args = ["diff", "--name-only", "-z", f"{base}..{head}"]
        code, out, err = run_git(root, args)
        if code != 0:
            raise CheckError(f"git diff failed: {err.strip() or out.strip()}")
    elif base:
        args = ["diff", "--name-only", "-z", base]
        code, out, err = run_git(root, args)
        if code != 0:
            raise CheckError(f"git diff failed: {err.strip() or out.strip()}")
        out_untracked_code, out_untracked, out_untracked_err = run_git(
            root, ["ls-files", "--others", "--exclude-standard", "-z"]
        )
        if out_untracked_code != 0:
            raise CheckError(
                f"git ls-files failed: {out_untracked_err.strip() or out_untracked.strip()}"
            )
        out += out_untracked
    else:
        # Without --base, scope checks inspect uncommitted changes relative to HEAD.
        code, out, err = run_git(root, ["diff", "--name-only", "-z", "HEAD"])
        if code == 0:
            pass
        else:
            code2, out2, err2 = run_git(root, ["diff", "--name-only", "-z"])
            if code2 != 0:
                raise CheckError(f"git diff failed: {err.strip() or err2.strip()}")
            out = out2
        out_untracked_code, out_untracked, out_untracked_err = run_git(
            root, ["ls-files", "--others", "--exclude-standard", "-z"]
        )
        if out_untracked_code != 0:
            raise CheckError(
                f"git ls-files failed: {out_untracked_err.strip() or out_untracked.strip()}"
            )
        out += out_untracked
    paths = [item for item in out.split("\0") if item]
    return sorted(set(normalize_rel(item) for item in paths))


def run_scope_checks(root: Path, args: argparse.Namespace) -> Tuple[List[str], Dict[str, Any]]:
    errors: List[str] = []
    details: Dict[str, Any] = {"enabled": False}
    scope_requested = bool(
        args.base
        or args.head
        or args.allowed
        or args.unchanged
        or args.require_clean
        or args.diff_check
    )
    if not scope_requested:
        return errors, details
    details["enabled"] = True
    if not git_repo_ok(root):
        return ["scope checks require a Git repository (root is not inside a work tree)"], details
    try:
        changed = git_changed_paths(root, args.base, args.head)
    except CheckError as exc:
        return [str(exc)], details
    details["changed_paths"] = len(changed)
    details["base"] = args.base
    details["head"] = args.head

    if args.require_clean:
        code, out, err = run_git(root, ["status", "--porcelain"])
        if code != 0:
            errors.append(f"git status failed: {err.strip() or out.strip()}")
        else:
            lines = [line for line in out.splitlines() if line.strip()]
            details["dirty_paths"] = len(lines)
            if lines:
                errors.append(f"working tree is not clean ({len(lines)} path(s))")

    if args.diff_check:
        if args.base and args.head:
            argv = ["diff", "--check", f"{args.base}..{args.head}"]
        elif args.base:
            argv = ["diff", "--check", args.base]
        else:
            argv = ["diff", "--check", "HEAD"]
        code, out, err = run_git(root, argv)
        if code not in (0, 1):
            # Git returns 2 for fatal diff errors; 1 can occur with trailing output? Normalize below.
            if out.strip() == "" and err.strip():
                errors.append(f"git diff --check failed: {err.strip()}")
        check_lines = [line.strip() for line in out.splitlines() if line.strip()]
        details["diff_check_errors"] = len(check_lines)
        for line in check_lines:
            errors.append(f"diff check: {line}")
        if code not in (0, 1) and not check_lines and err.strip():
            # Already appended above; keep deterministic.
            pass

    allowed = [normalize_rel(item) for item in args.allowed if item.strip()]
    if allowed:
        for path in changed:
            if not any(path_match(path, pattern) for pattern in allowed):
                errors.append(f"out-of-scope changed path: {path}")

    unchanged = [normalize_rel(item) for item in args.unchanged if item.strip()]
    if unchanged:
        for path in changed:
            if any(path_match(path, pattern) for pattern in unchanged):
                errors.append(f"locked/unchanged path changed: {path}")

    return errors, details


def run_notes_checks(root: Path) -> Tuple[List[str], Dict[str, Any]]:
    script = Path(__file__).resolve().parents[2] / "agent-notes" / "scripts" / "agent_notes.py"
    details: Dict[str, Any] = {"enabled": True, "validator": str(script)}
    if not script.is_file():
        return [f"notes validator not found: {script}"], details
    try:
        result = subprocess.run(
            [sys.executable, str(script), "validate", "--root", str(root), "--json"],
            cwd=str(root),
            text=True,
            capture_output=True,
            check=False,
        )
    except OSError as exc:
        return [f"notes validator failed to run: {exc}"], details
    try:
        payload = json.loads(result.stdout)
    except json.JSONDecodeError as exc:
        return [f"notes validator returned invalid JSON: {exc}"], details
    details["notes_checked"] = payload.get("notes_checked", 0)
    details["errors"] = payload.get("total_errors", len(payload.get("errors", [])))
    errors = [
        f"notes: {item.get('path', '?')}: {item.get('message', '')}"
        for item in payload.get("errors", [])
        if isinstance(item, dict)
    ]
    if result.returncode != 0 and not errors:
        errors.append("notes validator reported failure without diagnostics")
    return errors, details


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="check_repo.py",
        description=(
            "Generic read-only advisory checks for Markdown links/format, indexed notes, and "
            "configurable Git changed-path scope. Review remains authoritative."
        ),
        epilog="Use --help on this command; outputs are compact and bounded by default with --json/--verbose opt-in.",
    )
    parser.add_argument(
        "--root",
        help="Repository root (default: git top-level or cwd).",
    )
    parser.add_argument(
        "--include",
        action="append",
        default=[],
        help="Markdown file/path glob relative to root (repeatable; default **/*.md).",
    )
    parser.add_argument(
        "--exclude",
        action="append",
        default=[],
        help="Path/glob to exclude relative to root (repeatable).",
    )
    parser.add_argument(
        "--notes",
        action="store_true",
        help="Delegate note validation to the sibling agent-notes validator.",
    )
    parser.add_argument("--base", help="Git base revision for changed-path/scope checks.")
    parser.add_argument("--head", help="Optional Git head revision with --base for committed range.")
    parser.add_argument(
        "--allowed",
        action="append",
        default=[],
        help="Allowed changed path/glob (repeatable); every changed path must match one.",
    )
    parser.add_argument(
        "--unchanged",
        action="append",
        default=[],
        help="Locked/unchanged path/glob (repeatable); matching changed paths fail.",
    )
    parser.add_argument(
        "--require-clean", action="store_true", help="Require a clean git status."
    )
    parser.add_argument(
        "--diff-check", action="store_true", help="Run git diff --check and report whitespace/conflict markers."
    )
    parser.add_argument(
        "--limit", type=int, default=20, help="Maximum text errors to print; 0 = unlimited (default 20)."
    )
    parser.add_argument("--json", action="store_true", help="Emit structured JSON results.")
    parser.add_argument("--verbose", action="store_true", help="Print all text errors (still summarized in JSON).")
    return parser


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    root = resolve_root(args.root)
    errors: List[str] = []
    checks: Dict[str, Any] = {}

    files = discover_markdown_files(root, args.include, args.exclude)
    checks["markdown"] = {"files_checked": len(files)}
    for path in files:
        errors.extend(check_markdown_file(path, root))

    if args.notes:
        note_errors, note_details = run_notes_checks(root)
        errors.extend(note_errors)
        checks["notes"] = note_details

    scope_errors, scope_details = run_scope_checks(root, args)
    errors.extend(scope_errors)
    if scope_details.get("enabled"):
        checks["scope"] = scope_details

    ok = not errors
    if args.json:
        print(
            json.dumps(
                {
                    "root": str(root),
                    "ok": ok,
                    "files_checked": len(files),
                    "total_errors": len(errors),
                    "errors": errors,
                    "checks": checks,
                },
                indent=2,
                sort_keys=True,
            )
        )
        return 0 if ok else 1

    if ok:
        summary = f"OK: {len(files)} Markdown file(s) checked"
        if args.notes:
            summary += "; notes validated"
        if scope_details.get("enabled"):
            summary += f"; scope checked ({scope_details.get('changed_paths', 0)} changed path(s))"
        print(summary)
        return 0

    print(f"FAILED: {len(errors)} issue(s)")
    limit = max(0, args.limit)
    shown = errors if (args.verbose or limit == 0) else errors[:limit]
    for item in shown:
        print(item)
    if not args.verbose and limit and len(errors) > limit:
        print(f"... {len(errors) - limit} more (use --verbose or --json)")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
