#!/usr/bin/env python3
"""Fast isolated headless checks for Hippocompass content and workspace controller.

Uses an already built host binary plus Rune's headless tooling flags. It never
invokes Cargo, builds Rust, or touches the repository or user config/state: each
scenario runs in a fresh temporary workspace under a TemporaryDirectory with
copied proof content and workspace controller, temp config, and temp state.

The workspace controller is loaded from disk at host startup, so controller
scenarios can edit the temp controller copy and verify live source reload
without rebuilding the host.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
PROOF_DIR = REPO_ROOT / "scripts" / "proof"
WORKSPACE_DIR = REPO_ROOT / "scripts" / "workspace"
HOST_EXE = "hippocompass-host"

EMPTY_WORKSPACE_KEYS = ("editor.viewport", "editor.background", "editor.grid")
CONTROLLER_DENOM_SNIPPET = "WHEEL_POINTS_PER_ZOOM_UNIT = 200;"
CONTROLLER_RELOADED_DENOM_SNIPPET = "WHEEL_POINTS_PER_ZOOM_UNIT = 100;"
WHEEL_CURSOR = (640.0, 220.0)
VIEWPORT_CENTER = (480.0, 320.0)

REQUIRED_PROOF_KEYS = (
    "editor.viewport",
    "editor.background",
    "editor.grid",
    "editor.content",
    "js:content:render",
    "proof.world",
    "proof.card",
    "proof.spinner",
    "proof.press",
    "proof.label",
)

PRESS_LABEL_SNIPPET = 'label: "Press proof"'
RELOADED_PRESS_LABEL_SNIPPET = 'label: "Press proof (reloaded)"'

_MISSING = object()


class HostBinaryError(Exception):
    pass


class ScenarioFailure(Exception):
    pass


@dataclass(frozen=True)
class Workspace:
    root: Path
    tool: Path
    controller: Path
    config: Path
    state: Path
    events: Path
    tree: Path


def resolve_host_binary() -> Path:
    override = os.environ.get("HIPPOCOMPASS_HOST_BIN") or ""
    if override:
        raw = Path(override).expanduser()
        checked = raw if raw.is_absolute() else (Path.cwd() / raw)
        checked = checked.resolve()
        if not (checked.is_file() and os.access(checked, os.X_OK)):
            resolved_note = (
                ""
                if raw.is_absolute()
                else f"\n  (relative HIPPOCOMPASS_HOST_BIN resolves from invocation directory {Path.cwd()})"
            )
            raise HostBinaryError(
                f"HIPPOCOMPASS_HOST_BIN is set but is not an executable file: {checked}{resolved_note}\n"
                "Build the host once with: cargo build -p hippocompass-host\n"
                "Set HIPPOCOMPASS_HOST_BIN to a prebuilt hippocompass-host binary; "
                "custom target triples need this override."
            )
        return checked

    cargo_target = os.environ.get("CARGO_TARGET_DIR") or ""
    if cargo_target:
        raw_target = Path(cargo_target).expanduser()
        base = raw_target if raw_target.is_absolute() else (REPO_ROOT / raw_target)
        checked = base / "debug" / HOST_EXE
        source_note = f"CARGO_TARGET_DIR={cargo_target!r}"
        if not raw_target.is_absolute():
            source_note += (
                f" (relative CARGO_TARGET_DIR resolves from the repository root {REPO_ROOT})"
            )
    else:
        checked = REPO_ROOT / "target" / "debug" / HOST_EXE
        source_note = f"default target dir under repository root {REPO_ROOT}"

    if checked.is_file() and os.access(checked, os.X_OK):
        return checked.resolve()
    raise HostBinaryError(
        f"Prebuilt host binary not found or not executable: {checked}\n"
        f"  resolved from {source_note}\n"
        "Build it once with: cargo build -p hippocompass-host\n"
        "This harness never invokes Cargo. Set HIPPOCOMPASS_HOST_BIN to a prebuilt "
        "binary path (required for custom target triples or non-standard layouts)."
    )


def write_atomic_text(path: Path, text: str, scratch_dir: Path) -> None:
    fd, tmp_name = tempfile.mkstemp(prefix=".fast-content-check-", dir=str(scratch_dir))
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            handle.write(text)
        os.replace(tmp_path, path)
    except BaseException:
        try:
            tmp_path.unlink()
        except OSError:
            pass
        raise


def write_json_file(path: Path, value, scratch_dir: Path) -> None:
    write_atomic_text(path, json.dumps(value, indent=2) + "\n", scratch_dir)


def proof_config(label: str, accent: str, spin_seconds: float) -> dict:
    return {
        "proof": {
            "label": label,
            "accent": accent,
            "spinSeconds": spin_seconds,
        }
    }


def create_workspace(ws_root: Path, *, label: str, accent: str, spin_seconds: float) -> Workspace:
    if not PROOF_DIR.is_dir():
        raise ScenarioFailure(f"proof content directory not found: {PROOF_DIR}")
    if not WORKSPACE_DIR.is_dir():
        raise ScenarioFailure(f"workspace controller directory not found: {WORKSPACE_DIR}")
    ws_root.mkdir(parents=True, exist_ok=False)
    tool = ws_root / "tool"
    shutil.copytree(PROOF_DIR, tool)
    controller = ws_root / "controller"
    shutil.copytree(WORKSPACE_DIR, controller)
    config = ws_root / "config.json"
    write_json_file(config, proof_config(label, accent, spin_seconds), ws_root)
    state = ws_root / "state" / "workspace-view.json"
    state.parent.mkdir(parents=True, exist_ok=True)
    events = ws_root / "events.json"
    tree = ws_root / "tree.json"
    return Workspace(
        root=ws_root,
        tool=tool,
        controller=controller,
        config=config,
        state=state,
        events=events,
        tree=tree,
    )


def isolated_env(ws: Workspace) -> dict:
    env = os.environ.copy()
    env.pop("HIPPOCOMPASS_TOOL", None)
    env["HIPPOCOMPASS_CONFIG"] = str(ws.config)
    env["HIPPOCOMPASS_STATE"] = str(ws.state)
    env["HIPPOCOMPASS_WORKSPACE"] = str(ws.controller)
    return env


def is_finite_number(value) -> bool:
    return (
        not isinstance(value, bool)
        and isinstance(value, (int, float))
        and math.isfinite(value)
    )


def close_failure(label: str, expected: float, actual, tolerance: float):
    if not is_finite_number(actual):
        return (
            f"{label}: expected {expected:.6g} within {tolerance:g}, "
            f"actual {actual!r} (not a finite number)"
        )
    difference = abs(actual - expected)
    if difference > tolerance:
        return (
            f"{label}: expected {expected:.6g} within {tolerance:g}, "
            f"actual {actual:.6g} (difference {difference:.3g})"
        )
    return None


def expect_close(label: str, expected: float, actual, tolerance: float) -> None:
    failure = close_failure(label, expected, actual, tolerance)
    if failure is not None:
        raise ScenarioFailure(failure)


def load_state(path: Path, name: str) -> dict:
    try:
        raw = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise ScenarioFailure(
            f"{name}: expected persisted state at {path} was not written: {exc}"
        )
    try:
        state = json.loads(raw)
    except json.JSONDecodeError as exc:
        raise ScenarioFailure(f"{name}: invalid JSON in persisted state {path}: {exc}")
    if not isinstance(state, dict):
        raise ScenarioFailure(f"{name}: persisted state {path} is not a JSON object")
    schema_version = state.get("schema_version")
    if isinstance(schema_version, bool) or schema_version != 1:
        raise ScenarioFailure(
            f"{name}: persisted state schema_version: expected 1, "
            f"actual {schema_version!r}"
        )
    center = state.get("center")
    if (
        not isinstance(center, list)
        or len(center) != 2
        or not all(is_finite_number(value) for value in center)
    ):
        raise ScenarioFailure(
            f"{name}: persisted state center: expected 2 finite numbers, actual {center!r}"
        )
    zoom = state.get("zoom")
    if not is_finite_number(zoom) or zoom <= 0:
        raise ScenarioFailure(
            f"{name}: persisted state zoom: expected finite positive number, actual {zoom!r}"
        )
    return state


def wheel_event(t: float, dy: float, *, phase: str = "ended") -> dict:
    return {
        "t": t,
        "type": "wheel",
        "x": WHEEL_CURSOR[0],
        "y": WHEEL_CURSOR[1],
        "dx": 0,
        "dy": dy,
        "precise": False,
        "phase": phase,
    }


def wheel_zoom_center(zoom: float) -> tuple:
    """Camera center keeping the cursor world point fixed for a zoom from the default pose."""
    # The camera starts at center (0, 0), zoom 1; WHEEL_CURSOR maps to world
    # (WHEEL_CURSOR - VIEWPORT_CENTER) and must stay under the same viewport point.
    anchor_x = WHEEL_CURSOR[0] - VIEWPORT_CENTER[0]
    anchor_y = WHEEL_CURSOR[1] - VIEWPORT_CENTER[1]
    offset_x = WHEEL_CURSOR[0] - VIEWPORT_CENTER[0]
    offset_y = WHEEL_CURSOR[1] - VIEWPORT_CENTER[1]
    return (anchor_x - offset_x / zoom, anchor_y - offset_y / zoom)


def expect_wheel_state(
    ws: Workspace,
    name: str,
    expected_zoom: float,
    *,
    zoom_tolerance: float,
    center_tolerance: float,
) -> None:
    state = load_state(ws.state, name)
    expect_close(f"{name}: persisted zoom", expected_zoom, state["zoom"], zoom_tolerance)
    center_x, center_y = wheel_zoom_center(expected_zoom)
    expect_close(
        f"{name}: persisted center[0]", center_x, state["center"][0], center_tolerance
    )
    expect_close(
        f"{name}: persisted center[1]", center_y, state["center"][1], center_tolerance
    )


def text_excerpt(text, limit: int = 2000) -> str:
    if text is None:
        return "<empty>"
    if isinstance(text, bytes):
        text = text.decode("utf-8", "replace")
    stripped = text.strip()
    if not stripped:
        return "<empty>"
    if len(stripped) > limit:
        omitted = len(stripped) - limit
        return f"...[{omitted} chars omitted]...\n{stripped[-limit:]}"
    return stripped


def file_excerpt(path: Path, limit: int = 2000) -> str:
    try:
        return text_excerpt(path.read_text(encoding="utf-8", errors="replace"), limit)
    except OSError as exc:
        return f"<unreadable stderr file: {exc}>"


def run_static(host_bin: Path, ws: Workspace, args: list, step: str, timeout: float = 30.0):
    try:
        completed = subprocess.run(
            [str(host_bin), *args],
            cwd=str(REPO_ROOT),
            env=isolated_env(ws),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
        )
    except subprocess.TimeoutExpired as exc:
        raise ScenarioFailure(
            f"{step}: host timed out after {timeout:g}s\n"
            f"stderr excerpt:\n{text_excerpt(exc.stderr)}"
        )
    except OSError as exc:
        raise ScenarioFailure(f"{step}: could not start host binary: {exc}")
    if completed.returncode != 0:
        raise ScenarioFailure(
            f"{step}: host exited with code {completed.returncode}\n"
            f"stderr excerpt:\n{text_excerpt(completed.stderr)}"
        )
    return completed


def run_realtime(
    host_bin: Path,
    ws: Workspace,
    args: list,
    step: str,
    expected_marks: list,
    on_mark,
    timeout: float = 15.0,
):
    stderr_path = ws.root / "host-stderr.log"
    stdout_lines = []
    marks = []
    timed_out = False
    callback_error = None

    with open(stderr_path, "w", encoding="utf-8") as stderr_file:
        proc = subprocess.Popen(
            [str(host_bin), *args],
            cwd=str(REPO_ROOT),
            env=isolated_env(ws),
            stdout=subprocess.PIPE,
            stderr=stderr_file,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        line_queue: queue.Queue = queue.Queue()

        def reader():
            try:
                for line in proc.stdout:
                    line_queue.put(line)
            finally:
                line_queue.put(None)

        reader_thread = threading.Thread(target=reader, name="fast-content-check-stdout", daemon=True)
        reader_thread.start()
        deadline = time.monotonic() + timeout
        try:
            while True:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    timed_out = True
                    break
                try:
                    line = line_queue.get(timeout=remaining)
                except queue.Empty:
                    timed_out = True
                    break
                if line is None:
                    break
                line = line.rstrip("\r\n")
                stdout_lines.append(line)
                if line.startswith("rune-mark "):
                    parts = line.split()
                    if len(parts) >= 2:
                        mark = parts[1]
                        marks.append(mark)
                        if on_mark is not None:
                            try:
                                on_mark(mark)
                            except Exception as exc:
                                callback_error = f"error while handling mark {mark!r}: {exc}"
                                break
            if not timed_out and callback_error is None:
                remaining = max(0.0, deadline - time.monotonic())
                try:
                    proc.wait(timeout=remaining)
                except subprocess.TimeoutExpired:
                    timed_out = True
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=2.0)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    try:
                        proc.wait(timeout=2.0)
                    except subprocess.TimeoutExpired:
                        pass
            reader_thread.join(timeout=2.0)
            if proc.stdout is not None:
                try:
                    proc.stdout.close()
                except OSError:
                    pass

    stderr_excerpt = file_excerpt(stderr_path)
    if callback_error is not None:
        raise ScenarioFailure(f"{step}: {callback_error}\nstderr excerpt:\n{stderr_excerpt}")
    if timed_out:
        seen = ", ".join(marks) if marks else "<none>"
        raise ScenarioFailure(
            f"{step}: host timed out after {timeout:g}s (marks seen: {seen})\n"
            f"stderr excerpt:\n{stderr_excerpt}"
        )
    if proc.returncode != 0:
        raise ScenarioFailure(
            f"{step}: host exited with code {proc.returncode}\n"
            f"stderr excerpt:\n{stderr_excerpt}"
        )
    missing = [mark for mark in expected_marks if mark not in marks]
    if missing:
        raise ScenarioFailure(
            f"{step}: missing expected rune-mark line(s) {missing}; marks seen: {marks}\n"
            f"stdout excerpt:\n{text_excerpt(chr(10).join(stdout_lines))}\n"
            f"stderr excerpt:\n{stderr_excerpt}"
        )
    return marks, stdout_lines


class TreeChecker:
    def __init__(self, tree: dict, name: str):
        self.name = name
        self.elements = tree["elements"]
        self.by_key = {}
        for element in self.elements:
            if isinstance(element, dict):
                key = element.get("key")
                if isinstance(key, str):
                    self.by_key[key] = element
        self.failures = []
        self._missing_keys = set()

    def element(self, key: str):
        element = self.by_key.get(key)
        if element is None and key not in self._missing_keys:
            self._missing_keys.add(key)
            self.failures.append(
                f"{self.name}: elements[key={key}]: expected present, actual missing"
            )
        return element

    def require_keys(self, keys) -> None:
        for key in keys:
            self.element(key)

    def expect(self, key: str, field: str, expected) -> None:
        element = self.element(key)
        if element is None:
            return
        actual = element.get(field, _MISSING)
        if actual != expected:
            actual_text = "<missing field>" if actual is _MISSING else repr(actual)
            self.failures.append(
                f"{self.name}: elements[key={key}].{field}: "
                f"expected {expected!r}, actual {actual_text}"
            )

    def expect_no_error_keys(self) -> None:
        error_keys = sorted(
            key for key in self.by_key if key.startswith("js-error")
        )
        if error_keys:
            self.failures.append(
                f"{self.name}: expected no elements with key prefix 'js-error', "
                f"actual keys {error_keys}"
            )

    def rect_width(self, key: str, expected: float, tolerance: float) -> None:
        element = self.element(key)
        if element is None:
            return
        rect = element.get("rect")
        if (
            not isinstance(rect, list)
            or len(rect) != 4
            or not all(is_finite_number(value) for value in rect)
        ):
            self.failures.append(
                f"{self.name}: elements[key={key}].rect: "
                f"expected 4 finite numbers, actual {rect!r}"
            )
            return
        failure = close_failure(
            f"{self.name}: elements[key={key}].rect[2] width",
            expected,
            rect[2],
            tolerance,
        )
        if failure is not None:
            self.failures.append(failure)


def load_tree(path: Path, name: str) -> TreeChecker:
    try:
        raw = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise ScenarioFailure(
            f"{name}: expected tree JSON at {path} was not written: {exc}"
        )
    try:
        tree = json.loads(raw)
    except json.JSONDecodeError as exc:
        raise ScenarioFailure(f"{name}: invalid JSON in {path}: {exc}")
    if not isinstance(tree, dict) or not isinstance(tree.get("elements"), list):
        raise ScenarioFailure(f"{name}: {path} is not an element tree with an 'elements' list")
    return TreeChecker(tree, name)


def empty_tree_checker(tree_path: Path, name: str) -> TreeChecker:
    checker = load_tree(tree_path, name)
    keys = [
        element.get("key") if isinstance(element, dict) else None
        for element in checker.elements
    ]
    if len(keys) != len(EMPTY_WORKSPACE_KEYS) or sorted(map(str, keys)) != sorted(
        EMPTY_WORKSPACE_KEYS
    ):
        checker.failures.append(
            f"{name}: expected exactly keys {list(EMPTY_WORKSPACE_KEYS)}, "
            f"actual {keys!r}"
        )
    for element in checker.elements:
        if not isinstance(element, dict):
            continue
        key = element.get("key", "<unkeyed>")
        if element.get("text") is not None:
            checker.failures.append(
                f"{name}: elements[key={key}].text: expected none, "
                f"actual {element.get('text')!r}"
            )
        if element.get("label") is not None:
            checker.failures.append(
                f"{name}: elements[key={key}].label: expected none, "
                f"actual {element.get('label')!r}"
            )
        if element.get("focusable"):
            checker.failures.append(
                f"{name}: elements[key={key}].focusable: expected false, "
                f"actual {element.get('focusable')!r}"
            )
    return checker


def rune_color(color: str) -> str:
    color = color.lower()
    # Rune serializes #rrggbb as #rrggbbff in tree JSON.
    return color + "ff" if len(color) == 7 else color


def label_text(label: str, presses: int) -> str:
    return f"{label} \u00b7 presses {presses}"


def check_proof_core(checker: TreeChecker, expected_label: str, accent: str) -> None:
    checker.require_keys(REQUIRED_PROOF_KEYS)
    checker.expect_no_error_keys()
    checker.expect("proof.label", "text", expected_label)
    expected_color = rune_color(accent)
    checker.expect("proof.card", "borderColor", expected_color)
    checker.expect("proof.spinner", "fill", expected_color)
    checker.expect("proof.press", "fill", expected_color)


def raise_if_failures(checkers) -> None:
    failures = []
    for checker in checkers:
        failures.extend(checker.failures)
    if failures:
        raise ScenarioFailure("\n".join(failures))


def tree_checkpoint_path(tree_path: Path, index: int) -> Path:
    return tree_path.with_name(f"{tree_path.stem}.{index}{tree_path.suffix}")


def scenario_baseline(host_bin: Path, ws_root: Path) -> None:
    label, accent, spin = "Baseline label", "#38bdf8", 7
    ws = create_workspace(ws_root, label=label, accent=accent, spin_seconds=spin)
    run_static(
        host_bin,
        ws,
        ["--tool", str(ws.tool), "--tree", str(ws.tree)],
        "baseline",
    )
    checker = load_tree(ws.tree, "baseline")
    check_proof_core(checker, label_text(label, 0), accent)
    checker.expect("proof.press", "role", "button")
    checker.expect("proof.press", "label", "Press proof")
    raise_if_failures([checker])


def scenario_press(host_bin: Path, ws_root: Path) -> None:
    label, accent, spin = "Press label", "#38bdf8", 7
    ws = create_workspace(ws_root, label=label, accent=accent, spin_seconds=spin)
    write_json_file(
        ws.events,
        [
            {"t": 0.05, "type": "tap", "key": "proof.press"},
            {"t": 0.15, "type": "tap", "key": "proof.press"},
        ],
        ws.root,
    )
    run_static(
        host_bin,
        ws,
        [
            "--tool",
            str(ws.tool),
            "--script",
            str(ws.events),
            "--tree",
            str(ws.tree),
        ],
        "press",
    )
    checker = load_tree(ws.tree, "press")
    check_proof_core(checker, label_text(label, 2), accent)
    checker.expect("proof.press", "role", "button")
    checker.expect("proof.press", "label", "Press proof")
    raise_if_failures([checker])


def scenario_config_reload(host_bin: Path, ws_root: Path) -> None:
    before_label, before_accent, spin = "Before config reload", "#38bdf8", 7
    after_label, after_accent = "After config reload", "#f472b6"
    ws = create_workspace(ws_root, label=before_label, accent=before_accent, spin_seconds=spin)
    write_json_file(
        ws.events,
        [
            {"t": 0.05, "type": "tap", "key": "proof.press"},
            {"t": 0.25, "type": "mark", "name": "before"},
            {"t": 0.50, "type": "mark", "name": "edit-config"},
            {"t": 0.95, "type": "mark", "name": "after-config"},
            {"t": 1.05, "type": "tap", "key": "proof.press"},
            {"t": 1.25, "type": "mark", "name": "end"},
        ],
        ws.root,
    )
    after_config_text = json.dumps(proof_config(after_label, after_accent, spin), indent=2) + "\n"

    def on_mark(mark: str) -> None:
        if mark == "edit-config":
            write_atomic_text(ws.config, after_config_text, ws.root)

    run_realtime(
        host_bin,
        ws,
        [
            "--tool",
            str(ws.tool),
            "--script",
            str(ws.events),
            "--tree",
            str(ws.tree),
            "--tree-at",
            "mark:before",
            "--at",
            "mark:end",
            "--realtime",
        ],
        "config-reload",
        ["before", "edit-config", "after-config", "end"],
        on_mark,
    )
    before_checker = load_tree(
        tree_checkpoint_path(ws.tree, 0), "config-reload checkpoint (mark:before)"
    )
    check_proof_core(before_checker, label_text(before_label, 1), before_accent)
    final_checker = load_tree(ws.tree, "config-reload final (mark:end)")
    check_proof_core(final_checker, label_text(after_label, 2), after_accent)
    raise_if_failures([before_checker, final_checker])


def scenario_source_reload(host_bin: Path, ws_root: Path) -> None:
    label, accent, spin = "Source reload", "#38bdf8", 7
    ws = create_workspace(ws_root, label=label, accent=accent, spin_seconds=spin)
    source_path = ws.tool / "init.js"
    original_source = source_path.read_text(encoding="utf-8")
    occurrences = original_source.count(PRESS_LABEL_SNIPPET)
    if occurrences != 1:
        raise ScenarioFailure(
            f"source-reload: expected exactly one {PRESS_LABEL_SNIPPET!r} in copied "
            f"scripts/proof/init.js, found {occurrences}; update fast-content-check.py "
            "for the new proof contract"
        )
    reloaded_source = original_source.replace(
        PRESS_LABEL_SNIPPET, RELOADED_PRESS_LABEL_SNIPPET, 1
    )
    write_json_file(
        ws.events,
        [
            {"t": 0.05, "type": "tap", "key": "proof.press"},
            {"t": 0.25, "type": "mark", "name": "before"},
            {"t": 0.50, "type": "mark", "name": "edit-source"},
            {"t": 0.95, "type": "mark", "name": "after-source"},
            {"t": 1.05, "type": "tap", "key": "proof.press"},
            {"t": 1.25, "type": "mark", "name": "end"},
        ],
        ws.root,
    )

    def on_mark(mark: str) -> None:
        if mark == "edit-source":
            # Temp file lives outside tool/ so the source watcher only sees init.js change.
            write_atomic_text(source_path, reloaded_source, ws.root)

    run_realtime(
        host_bin,
        ws,
        [
            "--tool",
            str(ws.tool),
            "--script",
            str(ws.events),
            "--tree",
            str(ws.tree),
            "--tree-at",
            "mark:before",
            "--at",
            "mark:end",
            "--realtime",
        ],
        "source-reload",
        ["before", "edit-source", "after-source", "end"],
        on_mark,
    )
    before_checker = load_tree(
        tree_checkpoint_path(ws.tree, 0), "source-reload checkpoint (mark:before)"
    )
    check_proof_core(before_checker, label_text(label, 1), accent)
    before_checker.expect("proof.press", "label", "Press proof")
    final_checker = load_tree(ws.tree, "source-reload final (mark:end)")
    check_proof_core(final_checker, label_text(label, 2), accent)
    final_checker.expect("proof.press", "label", "Press proof (reloaded)")
    raise_if_failures([before_checker, final_checker])


def scenario_controller_wheel_zoom(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root, label="Controller wheel zoom", accent="#38bdf8", spin_seconds=7
    )
    write_json_file(ws.events, [wheel_event(0.05, 40.0)], ws.root)
    run_static(
        host_bin,
        ws,
        ["--script", str(ws.events), "--tree", str(ws.tree)],
        "controller-wheel-zoom",
    )
    checker = empty_tree_checker(ws.tree, "controller-wheel-zoom")
    raise_if_failures([checker])
    expect_wheel_state(
        ws,
        "controller-wheel-zoom",
        math.exp(40.0 / 200.0),
        zoom_tolerance=1e-4,
        center_tolerance=1e-2,
    )


def scenario_controller_wheel_cancel(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root, label="Controller wheel cancel", accent="#38bdf8", spin_seconds=7
    )
    events = []
    for index in range(8):
        dy = 40.0 if index % 2 == 0 else -40.0
        events.append(
            wheel_event(
                0.05 + 0.05 * index,
                dy,
                phase="ended" if index == 7 else "moved",
            )
        )
    write_json_file(ws.events, events, ws.root)
    run_static(
        host_bin,
        ws,
        ["--script", str(ws.events), "--tree", str(ws.tree)],
        "controller-wheel-cancel",
    )
    checker = empty_tree_checker(ws.tree, "controller-wheel-cancel")
    raise_if_failures([checker])
    expect_wheel_state(
        ws,
        "controller-wheel-cancel",
        1.0,
        zoom_tolerance=1e-4,
        center_tolerance=1e-3,
    )


def scenario_controller_reload(host_bin: Path, ws_root: Path) -> None:
    label, accent, spin = "Controller reload", "#38bdf8", 7
    ws = create_workspace(ws_root, label=label, accent=accent, spin_seconds=spin)
    controller_path = ws.controller / "init.js"
    try:
        original_source = controller_path.read_text(encoding="utf-8")
    except OSError as exc:
        raise ScenarioFailure(
            f"controller-reload: could not read copied controller source "
            f"{controller_path}: {exc}"
        )
    occurrences = original_source.count(CONTROLLER_DENOM_SNIPPET)
    if occurrences != 1:
        raise ScenarioFailure(
            f"controller-reload: expected exactly one {CONTROLLER_DENOM_SNIPPET!r} in "
            f"copied scripts/workspace/init.js, found {occurrences}; update "
            "fast-content-check.py for the new controller contract"
        )
    reloaded_source = original_source.replace(
        CONTROLLER_DENOM_SNIPPET, CONTROLLER_RELOADED_DENOM_SNIPPET, 1
    )
    write_json_file(
        ws.events,
        [
            wheel_event(0.05, 40.0),
            {"t": 0.25, "type": "mark", "name": "before"},
            {"t": 0.50, "type": "mark", "name": "edit-controller"},
            {"t": 0.95, "type": "mark", "name": "after-controller"},
            wheel_event(1.05, -40.0),
            {"t": 1.25, "type": "mark", "name": "end"},
        ],
        ws.root,
    )

    def on_mark(mark: str) -> None:
        if mark == "edit-controller":
            # Temp file lives outside controller/ so the source watcher only sees init.js change.
            write_atomic_text(controller_path, reloaded_source, ws.root)

    run_realtime(
        host_bin,
        ws,
        [
            "--tool",
            str(ws.tool),
            "--script",
            str(ws.events),
            "--tree",
            str(ws.tree),
            "--tree-at",
            "mark:before",
            "--at",
            "mark:end",
            "--realtime",
        ],
        "controller-reload",
        ["before", "edit-controller", "after-controller", "end"],
        on_mark,
    )
    before_checker = load_tree(
        tree_checkpoint_path(ws.tree, 0),
        "controller-reload checkpoint (mark:before)",
    )
    check_proof_core(before_checker, label_text(label, 0), accent)
    before_checker.expect("proof.press", "label", "Press proof")
    before_checker.rect_width("proof.card", 340.0 * math.exp(0.2), 0.25)
    final_checker = load_tree(ws.tree, "controller-reload final (mark:end)")
    check_proof_core(final_checker, label_text(label, 0), accent)
    final_checker.expect("proof.press", "label", "Press proof")
    final_checker.rect_width("proof.card", 340.0 * math.exp(-0.2), 0.25)
    raise_if_failures([before_checker, final_checker])
    expect_wheel_state(
        ws,
        "controller-reload",
        math.exp(-0.2),
        zoom_tolerance=1e-4,
        center_tolerance=1e-2,
    )


SCENARIOS = [
    (
        "baseline",
        "isolated proof mount renders expected keys, label, button, and accent",
        scenario_baseline,
    ),
    (
        "press",
        "two headless taps on proof.press reach two presses",
        scenario_press,
    ),
    (
        "config-reload",
        "live config edit updates label/accent and preserves press count",
        scenario_config_reload,
    ),
    (
        "source-reload",
        "live source reload replaces press label and preserves press count",
        scenario_source_reload,
    ),
    (
        "controller-wheel-zoom",
        "plain wheel zooms at cursor via disk-loaded temp controller and persists state",
        scenario_controller_wheel_zoom,
    ),
    (
        "controller-wheel-cancel",
        "equal opposite plain wheel pairs cancel with no persisted drift",
        scenario_controller_wheel_cancel,
    ),
    (
        "controller-reload",
        "live controller source reload applies new wheel policy without rebuild",
        scenario_controller_reload,
    ),
]


def parse_args(argv=None):
    parser = argparse.ArgumentParser(
        prog="fast-content-check.py",
        description=(
            "Fast isolated headless checks for Hippocompass content and workspace-controller "
            "PsychoScript using a prebuilt host binary. Never invokes Cargo or builds Rust."
        ),
        epilog=(
            "Host binary resolution: non-empty HIPPOCOMPASS_HOST_BIN (relative paths "
            "resolve from the invocation directory), else "
            "$CARGO_TARGET_DIR/debug/hippocompass-host (relative CARGO_TARGET_DIR "
            "resolves from the repository root), else "
            "<repo-root>/target/debug/hippocompass-host. Custom target triples need "
            "HIPPOCOMPASS_HOST_BIN. Scenarios run in fresh temporary workspaces with "
            "copied proof content and workspace controller, isolated config/state, and "
            "never touch repository or user state."
        ),
    )
    parser.add_argument(
        "--list",
        action="store_true",
        help="list scenario names and descriptions, then exit (no host binary needed)",
    )
    parser.add_argument(
        "scenarios",
        nargs="*",
        metavar="SCENARIO",
        help="scenario name(s) to run (default: all)",
    )
    return parser.parse_args(argv)


def main(argv=None) -> int:
    args = parse_args(argv)
    if args.list:
        for name, description, _ in SCENARIOS:
            print(f"{name:14} {description}")
        return 0

    known_names = [name for name, _, _ in SCENARIOS]
    unknown = [name for name in args.scenarios if name not in known_names]
    if unknown:
        print(
            f"error: unknown scenario(s): {', '.join(unknown)}; "
            f"available: {', '.join(known_names)}",
            file=sys.stderr,
        )
        return 2
    requested = set(args.scenarios)
    selected = [
        entry for entry in SCENARIOS if not requested or entry[0] in requested
    ]

    try:
        host_bin = resolve_host_binary()
    except HostBinaryError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    print(f"Host binary: {host_bin}", flush=True)
    passed = 0
    failed = 0
    with tempfile.TemporaryDirectory(prefix="hippocompass-fast-content-") as tmp:
        work_root = Path(tmp)
        for index, (name, description, scenario) in enumerate(selected):
            try:
                scenario(host_bin, work_root / f"{index:02d}-{name}")
            except ScenarioFailure as exc:
                failed += 1
                print(f"FAIL {name}: {description}", flush=True)
                for line in str(exc).splitlines() or [""]:
                    print(f"    {line}", flush=True)
            except Exception as exc:
                failed += 1
                print(f"FAIL {name}: {description}", flush=True)
                print(
                    f"    unexpected harness error: {type(exc).__name__}: {exc}",
                    flush=True,
                )
            else:
                passed += 1
                print(f"PASS {name}: {description}", flush=True)

    print(f"\n{passed}/{len(selected)} scenarios passed.")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
