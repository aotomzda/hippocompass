#!/usr/bin/env python3
"""Fast isolated headless checks for Hippocompass content, native input, host tool menu, direct input hooks, and M2 editor script capabilities.

Uses an already built host binary plus Rune's headless tooling flags. It never
invokes Cargo, builds Rust, or touches the repository or user config/state: each
scenario runs in a fresh temporary workspace under a TemporaryDirectory with
copied proof content, isolated temp config and state, and (for hook scenarios) a
temp hooks root selected via HIPPOCOMPASS_HOOKS.

Content scenarios mount proof content (two scripted card root Elements whose node
VMs attach plain spinner/press/label/stopwatch/background-toggle/sync/stop children)
and cover baseline rendering of both cards and their bottom controls, independent
press taps, live config reload for both cards, and live source reload of the
copied card.js node script without rebuilding the host;
native scenarios (wheel default and mouse middle-button drag pan) mount no tool or
hooks; the hold-left-menu scenario mounts proof content and drives a timed mouse
hold / release / menu item tap to prove the host-owned menu, press suppression,
and menu-item closing; hook scenarios write temp hook units and can edit the temp
hook source to prove live hook source reload without rebuilding the host. The
node-controller and scripted-tool scenarios replace the copy's init.js with a
temp script exercising @app/nodes controller commands (background fill override,
grid hide/colors) and a scripted tool that consumes wheel input without moving the
camera.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import queue
import re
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
HOST_EXE = "hippocompass-host"

EMPTY_WORKSPACE_KEYS = ("editor.viewport", "editor.background", "editor.grid")
WHEEL_CURSOR = (640.0, 220.0)
VIEWPORT_CENTER = (480.0, 320.0)

HOOK_PASS_THROUGH_SOURCE = """module.exports = {
  handleInput(event) {
    return false;
  },
};
"""
HOOK_HANDLES_SOURCE = """const camera = require("@app/camera");

module.exports = {
  handleInput(event) {
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
"""
HOOK_STATEFUL_SOURCE = """const camera = require("@app/camera");

let calls = 0;

module.exports = {
  handleInput(event) {
    calls += 1;
    if (calls === 1) return false;
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    return true;
  },
};
"""
HOOK_ERROR_SOURCE = """const camera = require("@app/camera");

module.exports = {
  handleInput(event) {
    camera.zoomAt(event.event.x, event.event.y, 2.0);
    throw new Error("hook failed after mutating camera");
  },
};
"""

REQUIRED_ORIGINAL_PROOF_KEYS = (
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
    "proof.stopwatch",
    "proof.toggle",
    "proof.sync",
    "proof.stop",
)

PROOF_COPY_KEYS = (
    "proof.copy.world",
    "proof.copy.card",
    "proof.copy.spinner",
    "proof.copy.press",
    "proof.copy.label",
    "proof.copy.stopwatch",
    "proof.copy.toggle",
    "proof.copy.sync",
    "proof.copy.stop",
)

REQUIRED_PROOF_KEYS = REQUIRED_ORIGINAL_PROOF_KEYS + PROOF_COPY_KEYS

# (world, card, (spinner, press, label, stopwatch, toggle, sync, stop)) keys for
# each scripted card root, in pre-order: original card first, then the copy below it.
PROOF_CARD_KEYS = (
    (
        "proof.world",
        "proof.card",
        (
            "proof.spinner",
            "proof.press",
            "proof.label",
            "proof.stopwatch",
            "proof.toggle",
            "proof.sync",
            "proof.stop",
        ),
    ),
    (
        "proof.copy.world",
        "proof.copy.card",
        (
            "proof.copy.spinner",
            "proof.copy.press",
            "proof.copy.label",
            "proof.copy.stopwatch",
            "proof.copy.toggle",
            "proof.copy.sync",
            "proof.copy.stop",
        ),
    ),
)

STOPWATCH_TEXT_RE = re.compile(r"^\d+:\d{2}\.\d$")

MENU_KEYS = ("editor.menu", "editor.menu.item1", "editor.menu.item2")
MENU_ITEM_LABELS = ("Placeholder item 1", "Placeholder item 2")
RETIRED_PROOF_MENU_KEYS = ("proof.surface", "proof.menu")
# Default 960x640 viewport at camera center (0, 0), zoom 1: proof.press world rect
# [-48, 10, 140, 56] centers at screen (502, 358).
PROOF_PRESS_SCREEN = (502.0, 358.0)

NODE_CONTROLLER_SOURCE = """const ui = require("@rune/ui");
const nodes = require("@app/nodes");
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.tile", pin: { left: 0, top: 0 }, w: 10, h: 10, fill: ui.hex("#60a5fa") }),
    ]);
  },
  enter() {
    const scene = nodes.list();
    const bg = scene.nodes.find((node) => node.kind === "background");
    const grid = scene.nodes.find((node) => node.kind === "grid");
    const bgCtrl = nodes.attachController(bg.id, "harness-bg");
    const gridCtrl = nodes.attachController(grid.id, "harness-grid");
    nodes.command(bgCtrl, "setColor", [1, 0, 0, 1]);
    nodes.command(gridCtrl, "setColors", {
      minor: [1, 0, 0, 1],
      major: { r: 0, g: 1, b: 0, a: 1 },
    });
    nodes.command(gridCtrl, "setVisible", false);
  },
};
"""
SCRIPTED_TOOL_SOURCE = """const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");
let bgCtrl = null;
module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({ key: "probe.tile", pin: { left: 0, top: 0 }, w: 10, h: 10, fill: ui.hex("#60a5fa") }),
    ]);
  },
  enter() {
    tools.register("consume-wheel");
    const bg = nodes.list().nodes.find((node) => node.kind === "background");
    bgCtrl = nodes.attachController(bg.id, "consumer");
  },
  handleToolInput(ev) {
    if (ev.kind !== "wheel") return false;
    nodes.command(bgCtrl, "setColor", [0, 1, 0, 1]);
    return { handled: true };
  },
};
"""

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
    hooks: Path | None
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


def create_workspace(
    ws_root: Path,
    *,
    label: str,
    accent: str,
    spin_seconds: float,
    hooks: bool = False,
) -> Workspace:
    if not PROOF_DIR.is_dir():
        raise ScenarioFailure(f"proof content directory not found: {PROOF_DIR}")
    ws_root.mkdir(parents=True, exist_ok=False)
    tool = ws_root / "tool"
    shutil.copytree(PROOF_DIR, tool)
    hooks_root = ws_root / "hooks" if hooks else None
    if hooks_root is not None:
        hooks_root.mkdir()
    config = ws_root / "config.json"
    write_json_file(config, proof_config(label, accent, spin_seconds), ws_root)
    state = ws_root / "state" / "workspace-view.json"
    state.parent.mkdir(parents=True, exist_ok=True)
    events = ws_root / "events.json"
    tree = ws_root / "tree.json"
    return Workspace(
        root=ws_root,
        tool=tool,
        hooks=hooks_root,
        config=config,
        state=state,
        events=events,
        tree=tree,
    )


def write_hook_unit(
    ws: Workspace,
    unit_dir: str,
    *,
    hook_id: str,
    priority: int,
    source: str,
    points: tuple = ("wheel",),
) -> Path:
    if ws.hooks is None:
        raise ScenarioFailure("hook scenario workspace has no temp hooks root")
    if not ws.hooks.is_dir():
        raise ScenarioFailure(f"temp hooks root missing: {ws.hooks}")
    if (
        not isinstance(unit_dir, str)
        or not unit_dir
        or unit_dir in (".", "..")
        or "/" in unit_dir
        or "\\" in unit_dir
    ):
        raise ScenarioFailure(f"invalid hook unit directory name: {unit_dir!r}")
    if not isinstance(hook_id, str) or not hook_id:
        raise ScenarioFailure(f"invalid hook id: {hook_id!r}")
    if isinstance(priority, bool) or not isinstance(priority, int):
        raise ScenarioFailure(f"invalid hook priority: {priority!r}")
    if not points or not all(isinstance(point, str) and point for point in points):
        raise ScenarioFailure(f"invalid hook points: {points!r}")
    unit = ws.hooks / unit_dir
    unit.mkdir(parents=True, exist_ok=True)
    manifest = {
        "schema_version": 1,
        "id": hook_id,
        "priority": priority,
        "points": list(points),
    }
    write_json_file(unit / "hook.json", manifest, ws.root)
    write_atomic_text(unit / "init.js", source, ws.root)
    return unit


def isolated_env(ws: Workspace) -> dict:
    env = os.environ.copy()
    env.pop("HIPPOCOMPASS_TOOL", None)
    env.pop("HIPPOCOMPASS_HOOKS", None)
    env["HIPPOCOMPASS_CONFIG"] = str(ws.config)
    env["HIPPOCOMPASS_STATE"] = str(ws.state)
    if ws.hooks is not None:
        env["HIPPOCOMPASS_HOOKS"] = str(ws.hooks)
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

    def expect_absent(self, key: str) -> None:
        if key in self.by_key:
            self.failures.append(
                f"{self.name}: elements[key={key}]: expected absent, actual present"
            )

    def expect_no_host_menu(self) -> None:
        menu_keys = sorted(
            key
            for key in self.by_key
            if key == "editor.menu" or key.startswith("editor.menu.")
        )
        if menu_keys:
            self.failures.append(
                f"{self.name}: expected no host menu keys, actual {menu_keys}"
            )
        for retired in RETIRED_PROOF_MENU_KEYS:
            if retired in self.by_key:
                self.failures.append(
                    f"{self.name}: retired proof workaround key {retired} must be absent"
                )

    def expect_host_menu(self) -> None:
        self.require_keys(MENU_KEYS)
        self.expect("editor.menu", "role", "menu")
        self.expect("editor.menu", "label", "Tool menu")
        for key, label in zip(MENU_KEYS[1:], MENU_ITEM_LABELS):
            self.expect(key, "role", "menuitem")
            self.expect(key, "label", label)
        for label in MENU_ITEM_LABELS:
            if not any(
                isinstance(element, dict) and element.get("text") == label
                for element in self.elements
            ):
                self.failures.append(
                    f"{self.name}: expected a menu text element {label!r}"
                )
        for retired in RETIRED_PROOF_MENU_KEYS:
            if retired in self.by_key:
                self.failures.append(
                    f"{self.name}: retired proof workaround key {retired} must be absent"
                )
        menu_rect = (self.by_key.get("editor.menu") or {}).get("rect")
        if (
            not isinstance(menu_rect, list)
            or len(menu_rect) != 4
            or not all(is_finite_number(value) for value in menu_rect)
        ):
            self.failures.append(
                f"{self.name}: editor.menu rect expected 4 finite numbers, "
                f"actual {menu_rect!r}"
            )
        else:
            for key in MENU_KEYS[1:]:
                item_rect = (self.by_key.get(key) or {}).get("rect")
                if (
                    not isinstance(item_rect, list)
                    or len(item_rect) != 4
                    or not all(is_finite_number(value) for value in item_rect)
                ):
                    self.failures.append(
                        f"{self.name}: {key} rect expected 4 finite numbers, "
                        f"actual {item_rect!r}"
                    )
                    continue
                if (
                    item_rect[0] < menu_rect[0] - 0.5
                    or item_rect[1] < menu_rect[1] - 0.5
                    or item_rect[0] + item_rect[2] > menu_rect[0] + menu_rect[2] + 0.5
                    or item_rect[1] + item_rect[3] > menu_rect[1] + menu_rect[3] + 0.5
                ):
                    self.failures.append(
                        f"{self.name}: {key} rect {item_rect!r} must fit inside "
                        f"editor.menu rect {menu_rect!r}"
                    )

    def expect_key_after(self, earlier: str, later: str) -> None:
        def index_of(key: str):
            for index, element in enumerate(self.elements):
                if isinstance(element, dict) and element.get("key") == key:
                    return index
            return None

        earlier_index = index_of(earlier)
        later_index = index_of(later)
        if earlier_index is None:
            self.failures.append(
                f"{self.name}: missing element {earlier} for order check"
            )
            return
        if later_index is None:
            return
        if later_index <= earlier_index:
            self.failures.append(
                f"{self.name}: expected {later} after {earlier} (UI/menus first), "
                f"actual indices {later_index} <= {earlier_index}"
            )

    def expect_order(self, earlier: str, later: str) -> None:
        def index_of(key: str):
            for index, element in enumerate(self.elements):
                if isinstance(element, dict) and element.get("key") == key:
                    return index
            return None

        earlier_index = index_of(earlier)
        later_index = index_of(later)
        if earlier_index is None:
            self.failures.append(
                f"{self.name}: missing element {earlier} for order check"
            )
            return
        if later_index is None:
            self.failures.append(
                f"{self.name}: missing element {later} for order check"
            )
            return
        if later_index <= earlier_index:
            self.failures.append(
                f"{self.name}: expected {later} after {earlier}, "
                f"actual indices {later_index} <= {earlier_index}"
            )

    def expect_button(self, key: str, expected_label: str) -> None:
        self.expect(key, "role", "button")
        self.expect(key, "label", expected_label)

    def expect_rect(self, key: str, expected: tuple, tolerance: float) -> None:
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
        for index, name in enumerate(("x", "y", "width", "height")):
            failure = close_failure(
                f"{self.name}: elements[key={key}].rect[{index}] {name}",
                expected[index],
                rect[index],
                tolerance,
            )
            if failure is not None:
                self.failures.append(failure)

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

    def rect_height(self, key: str, expected: float, tolerance: float) -> None:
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
            f"{self.name}: elements[key={key}].rect[3] height",
            expected,
            rect[3],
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


def _check_proof_item_layout(
    checker: TreeChecker,
    key: str,
    *,
    root_id: str | None = None,
    seen_wrappers: set,
):
    """Validate the Element wrapper/export chain leading to key and check order.

    Without root_id, key is a scripted card root whose wrapper is
    editor.node.<rootId> under export root js:node:<rootId>:element-<rootId>.
    With root_id, key is a plain child under its own wrapper editor.node.<childId>
    and export root js:node:<rootId>:element-<childId>.
    """
    element = checker.by_key.get(key)
    if not isinstance(element, dict):
        return None
    path = element.get("path")
    if not isinstance(path, str) or not path.endswith("/" + key):
        checker.failures.append(
            f"{checker.name}: {key} path expected to end with {'/' + key!r}, "
            f"actual {path!r}"
        )
        return None
    wrapper_path, _, export_key = path[: -(len(key) + 1)].rpartition("/")
    _, _, wrapper_key = wrapper_path.rpartition("/")
    export_path = f"{wrapper_path}/{export_key}"
    wrapper_prefix = "editor.node."
    if not wrapper_key.startswith(wrapper_prefix):
        checker.failures.append(
            f"{checker.name}: {key} wrapper key expected prefix {wrapper_prefix!r}, "
            f"actual {wrapper_key!r}"
        )
        return None
    item_id = wrapper_key[len(wrapper_prefix):]
    if not item_id.isdigit():
        checker.failures.append(
            f"{checker.name}: {key} wrapper key expected numeric node id, "
            f"actual {wrapper_key!r}"
        )
        return None
    if root_id is None:
        effective_root_id = item_id
        expected_export_key = f"js:node:{effective_root_id}:element-{effective_root_id}"
    else:
        effective_root_id = root_id
        expected_export_key = f"js:node:{effective_root_id}:element-{item_id}"
    if export_key != expected_export_key:
        checker.failures.append(
            f"{checker.name}: {key} export key expected {expected_export_key!r}, "
            f"actual {export_key!r}"
        )
    wrapper = checker.by_key.get(wrapper_key)
    if not isinstance(wrapper, dict):
        checker.element(wrapper_key)
    else:
        if wrapper.get("path") != wrapper_path:
            checker.failures.append(
                f"{checker.name}: {wrapper_key} wrapper path expected "
                f"{wrapper_path!r}, actual {wrapper.get('path')!r}"
            )
        if wrapper_key in seen_wrappers:
            checker.failures.append(
                f"{checker.name}: Element wrapper {wrapper_key} reused by {key}"
            )
        seen_wrappers.add(wrapper_key)
    export = checker.by_key.get(export_key)
    if not isinstance(export, dict):
        checker.element(export_key)
    else:
        expected_export_path = f"{wrapper_path}/{export_key}"
        if export.get("path") != expected_export_path:
            checker.failures.append(
                f"{checker.name}: {export_key} export path expected "
                f"{expected_export_path!r}, actual {export.get('path')!r}"
            )
    checker.expect_order(wrapper_key, export_key)
    checker.expect_order(export_key, key)
    return wrapper_key, effective_root_id, wrapper_path, export_path


def _check_press_text_child(checker: TreeChecker, press_key: str) -> None:
    press = checker.by_key.get(press_key)
    if not isinstance(press, dict) or not isinstance(press.get("path"), str):
        return
    press_path = press["path"]
    matching = [
        element
        for element in checker.elements
        if isinstance(element, dict)
        and isinstance(element.get("path"), str)
        and element["path"].startswith(press_path + "/")
        and element.get("role") == "text"
        and element.get("text") == "Press"
    ]
    if len(matching) != 1:
        checker.failures.append(
            f"{checker.name}: {press_key} expected exactly one 'Press' text child, "
            f"actual {len(matching)}"
        )
        return
    press_rect = press.get("rect")
    text_rect = matching[0].get("rect")
    if (
        not isinstance(press_rect, list)
        or len(press_rect) != 4
        or not all(is_finite_number(value) for value in press_rect)
        or not isinstance(text_rect, list)
        or len(text_rect) != 4
        or not all(is_finite_number(value) for value in text_rect)
    ):
        checker.failures.append(
            f"{checker.name}: {press_key} and its 'Press' text child rects expected "
            f"4 finite numbers, actual {press_rect!r}/{text_rect!r}"
        )
        return
    for axis, axis_name in ((0, "x"), (1, "y")):
        press_center = press_rect[axis] + press_rect[axis + 2] / 2.0
        text_center = text_rect[axis] + text_rect[axis + 2] / 2.0
        difference = abs(press_center - text_center)
        if difference > 1.0:
            checker.failures.append(
                f"{checker.name}: {press_key} 'Press' text child {axis_name} center "
                f"expected centered within 1, actual {text_center:.6g} vs press "
                f"center {press_center:.6g} (difference {difference:.3g})"
            )


def _check_text_child(checker: TreeChecker, parent_key: str, expected_text: str) -> None:
    parent = checker.by_key.get(parent_key)
    if not isinstance(parent, dict) or not isinstance(parent.get("path"), str):
        return
    parent_path = parent["path"]
    matching = [
        element
        for element in checker.elements
        if isinstance(element, dict)
        and isinstance(element.get("path"), str)
        and element["path"].startswith(parent_path + "/")
        and element.get("role") == "text"
        and element.get("text") == expected_text
    ]
    if len(matching) != 1:
        checker.failures.append(
            f"{checker.name}: {parent_key} expected exactly one {expected_text!r} "
            f"text child, actual {len(matching)}"
        )


def _check_stopwatch_text(checker: TreeChecker, key: str) -> None:
    element = checker.by_key.get(key)
    if not isinstance(element, dict):
        return
    if element.get("role") != "text":
        checker.failures.append(
            f"{checker.name}: {key} role expected 'text', "
            f"actual {element.get('role')!r}"
        )
    text = element.get("text")
    if not isinstance(text, str) or not STOPWATCH_TEXT_RE.fullmatch(text):
        checker.failures.append(
            f"{checker.name}: {key} text expected M:SS.t format, actual {text!r}"
        )


def _check_proof_card(
    checker: TreeChecker,
    world_key: str,
    card_key: str,
    child_keys: tuple,
    expected_color: str,
    seen_wrappers: set,
):
    layout = _check_proof_item_layout(checker, world_key, seen_wrappers=seen_wrappers)
    if layout is None:
        return None
    root_wrapper, root_id, _, root_export_path = layout
    card_wrappers = [root_wrapper]
    export_paths = {root_export_path}

    world = checker.by_key.get(world_key)
    card = checker.by_key.get(card_key)
    if isinstance(world, dict) and isinstance(world.get("path"), str):
        expected_card_path = f"{world['path']}/{card_key}"
        actual_card_path = card.get("path") if isinstance(card, dict) else None
        if actual_card_path != expected_card_path:
            checker.failures.append(
                f"{checker.name}: {card_key} path expected {expected_card_path!r}, "
                f"actual {actual_card_path!r}"
            )
    checker.expect_order(world_key, card_key)
    checker.expect(card_key, "borderColor", expected_color)

    for child_key in child_keys:
        child_layout = _check_proof_item_layout(
            checker, child_key, root_id=root_id, seen_wrappers=seen_wrappers
        )
        if child_layout is None:
            continue
        child_wrapper, _, _, child_export_path = child_layout
        card_wrappers.append(child_wrapper)
        if child_export_path in export_paths:
            checker.failures.append(
                f"{checker.name}: {child_key} export root {child_export_path!r} "
                f"must be distinct within card {world_key}"
            )
        export_paths.add(child_export_path)

    spinner_key, press_key, _label_key, stopwatch_key, toggle_key, sync_key, stop_key = (
        child_keys
    )
    checker.expect(spinner_key, "fill", expected_color)
    checker.expect(press_key, "fill", expected_color)
    checker.expect(toggle_key, "fill", expected_color)
    checker.expect(sync_key, "fill", expected_color)
    checker.expect(stop_key, "fill", expected_color)
    checker.expect(press_key, "role", "button")
    checker.expect_button(toggle_key, "Background logic")
    checker.expect_button(sync_key, "Sync time")
    checker.expect_button(stop_key, "Stop timer")
    _check_press_text_child(checker, press_key)
    _check_text_child(checker, toggle_key, "BG logic OFF")
    _check_text_child(checker, sync_key, "Sync")
    _check_text_child(checker, stop_key, "Stop")
    _check_stopwatch_text(checker, stopwatch_key)
    return card_wrappers


def check_proof_core(
    checker: TreeChecker,
    base_label: str,
    accent: str,
    original_presses: int,
    copy_presses: int,
    *,
    copy_visible: bool = True,
    default_view: bool = True,
) -> None:
    required_keys = (
        REQUIRED_PROOF_KEYS if copy_visible else REQUIRED_ORIGINAL_PROOF_KEYS
    )
    checker.require_keys(required_keys)
    if not copy_visible:
        for key in PROOF_COPY_KEYS:
            checker.expect_absent(key)
    checker.expect_no_error_keys()
    for retired in RETIRED_PROOF_MENU_KEYS:
        checker.expect_absent(retired)
    checker.expect("proof.label", "text", label_text(base_label, original_presses))
    if copy_visible:
        checker.expect(
            "proof.copy.label", "text", label_text(base_label, copy_presses)
        )
    expected_color = rune_color(accent)

    actual_wrappers = [
        element.get("key")
        for element in checker.elements
        if isinstance(element, dict)
        and isinstance(element.get("key"), str)
        and element["key"].startswith("editor.node.")
    ]
    expected_wrapper_count = 16 if copy_visible else 8
    if len(actual_wrappers) != expected_wrapper_count:
        checker.failures.append(
            f"{checker.name}: expected exactly {expected_wrapper_count} "
            f"'editor.node.' Element wrapper keys, actual {actual_wrappers!r}"
        )

    seen_wrappers = set()
    expected_wrapper_order = []
    card_defs = PROOF_CARD_KEYS if copy_visible else PROOF_CARD_KEYS[:1]
    for card_index, (world_key, card_key, child_keys) in enumerate(card_defs):
        card_wrappers = _check_proof_card(
            checker,
            world_key,
            card_key,
            child_keys,
            expected_color,
            seen_wrappers,
        )
        if card_wrappers is not None:
            expected_wrapper_order.extend(card_wrappers)
        if default_view:
            stopwatch_key, toggle_key, sync_key, stop_key = child_keys[3:7]
            card_offset = 184.0 if card_index == 1 else 0.0
            checker.expect_rect(card_key, (310.0, 272.0 + card_offset, 420.0, 164.0), 0.5)
            checker.expect_rect(
                stopwatch_key, (348.0, 396.0 + card_offset, 100.0, 24.0), 0.5
            )
            checker.expect_rect(
                toggle_key, (458.0, 394.0 + card_offset, 96.0, 30.0), 0.5
            )
            checker.expect_rect(sync_key, (564.0, 394.0 + card_offset, 76.0, 30.0), 0.5)
            checker.expect_rect(stop_key, (650.0, 394.0 + card_offset, 64.0, 30.0), 0.5)

    if len(actual_wrappers) == expected_wrapper_count:
        if (
            len(expected_wrapper_order) == expected_wrapper_count
            and actual_wrappers != expected_wrapper_order
        ):
            checker.failures.append(
                f"{checker.name}: Element wrappers expected in pre-order "
                f"{expected_wrapper_order!r}, actual {actual_wrappers!r}"
            )
        if set(actual_wrappers) != seen_wrappers:
            checker.failures.append(
                f"{checker.name}: Element wrappers expected exactly "
                f"{sorted(seen_wrappers)!r}, actual {actual_wrappers!r}"
            )

    ordered_keys = ["editor.content", "js:content:render"]
    for world_key, card_key, child_keys in card_defs:
        ordered_keys.append(world_key)
        ordered_keys.append(card_key)
        ordered_keys.extend(child_keys)
    for earlier, later in zip(ordered_keys, ordered_keys[1:]):
        checker.expect_order(earlier, later)
    if expected_wrapper_order:
        checker.expect_order("js:content:render", expected_wrapper_order[0])

    render = checker.by_key.get("js:content:render")
    if isinstance(render, dict) and isinstance(render.get("path"), str):
        render_path = render["path"]
        descendants = sorted(
            str(element.get("key") or element.get("path"))
            for element in checker.elements
            if isinstance(element, dict)
            and isinstance(element.get("path"), str)
            and element["path"].startswith(render_path + "/")
        )
        if descendants:
            checker.failures.append(
                f"{checker.name}: js:content:render expected no descendant elements, "
                f"actual {descendants!r}"
            )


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
    check_proof_core(checker, label, accent, 0, 0)
    for key in ("proof.press", "proof.copy.press"):
        checker.expect_button(key, "Press proof")
    for key in ("proof.stopwatch", "proof.copy.stopwatch"):
        checker.expect(key, "text", "0:00.0")
    raise_if_failures([checker])


def scenario_press(host_bin: Path, ws_root: Path) -> None:
    label, accent, spin = "Press label", "#38bdf8", 7
    ws = create_workspace(ws_root, label=label, accent=accent, spin_seconds=spin)
    write_json_file(
        ws.events,
        [
            {"t": 0.05, "type": "tap", "key": "proof.press"},
            {"t": 0.15, "type": "tap", "key": "proof.press"},
            {"t": 0.25, "type": "tap", "key": "proof.copy.press"},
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
    check_proof_core(checker, label, accent, 2, 1)
    for key in ("proof.press", "proof.copy.press"):
        checker.expect_button(key, "Press proof")
    raise_if_failures([checker])


def scenario_config_reload(host_bin: Path, ws_root: Path) -> None:
    before_label, before_accent, spin = "Before config reload", "#38bdf8", 7
    after_label, after_accent = "After config reload", "#f472b6"
    ws = create_workspace(ws_root, label=before_label, accent=before_accent, spin_seconds=spin)
    write_json_file(
        ws.events,
        [
            {"t": 0.05, "type": "tap", "key": "proof.press"},
            {"t": 0.15, "type": "tap", "key": "proof.copy.press"},
            {"t": 0.25, "type": "mark", "name": "before"},
            {"t": 0.50, "type": "mark", "name": "edit-config"},
            {"t": 0.95, "type": "mark", "name": "after-config"},
            {"t": 1.05, "type": "tap", "key": "proof.press"},
            {"t": 1.15, "type": "tap", "key": "proof.copy.press"},
            {"t": 1.30, "type": "mark", "name": "end"},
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
    check_proof_core(before_checker, before_label, before_accent, 1, 1)
    for key in ("proof.press", "proof.copy.press"):
        before_checker.expect_button(key, "Press proof")
    final_checker = load_tree(ws.tree, "config-reload final (mark:end)")
    check_proof_core(final_checker, after_label, after_accent, 2, 2)
    for key in ("proof.press", "proof.copy.press"):
        final_checker.expect_button(key, "Press proof")
    raise_if_failures([before_checker, final_checker])


def scenario_source_reload(host_bin: Path, ws_root: Path) -> None:
    label, accent, spin = "Source reload", "#38bdf8", 7
    ws = create_workspace(ws_root, label=label, accent=accent, spin_seconds=spin)
    source_path = ws.tool / "card.js"
    original_source = source_path.read_text(encoding="utf-8")
    occurrences = original_source.count(PRESS_LABEL_SNIPPET)
    if occurrences != 1:
        raise ScenarioFailure(
            f"source-reload: expected exactly one {PRESS_LABEL_SNIPPET!r} in copied "
            f"scripts/proof/card.js, found {occurrences}; update fast-content-check.py "
            "for the new proof contract"
        )
    reloaded_source = original_source.replace(
        PRESS_LABEL_SNIPPET, RELOADED_PRESS_LABEL_SNIPPET, 1
    )
    write_json_file(
        ws.events,
        [
            {"t": 0.05, "type": "tap", "key": "proof.press"},
            {"t": 0.15, "type": "tap", "key": "proof.copy.press"},
            {"t": 0.25, "type": "mark", "name": "before"},
            {"t": 0.50, "type": "mark", "name": "edit-source"},
            {"t": 0.95, "type": "mark", "name": "after-source"},
            {"t": 1.05, "type": "tap", "key": "proof.press"},
            {"t": 1.15, "type": "tap", "key": "proof.copy.press"},
            {"t": 1.30, "type": "mark", "name": "end"},
        ],
        ws.root,
    )

    def on_mark(mark: str) -> None:
        if mark == "edit-source":
            # Temp file lives outside tool/ so the source watcher only sees card.js change.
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
    check_proof_core(before_checker, label, accent, 1, 1)
    for key in ("proof.press", "proof.copy.press"):
        before_checker.expect_button(key, "Press proof")
    final_checker = load_tree(ws.tree, "source-reload final (mark:end)")
    check_proof_core(final_checker, label, accent, 2, 2)
    for key in ("proof.press", "proof.copy.press"):
        final_checker.expect_button(key, "Press proof (reloaded)")
    raise_if_failures([before_checker, final_checker])


def scenario_native_wheel_zoom(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root, label="Native wheel zoom", accent="#38bdf8", spin_seconds=7
    )
    write_json_file(ws.events, [wheel_event(0.05, 40.0)], ws.root)
    run_static(
        host_bin,
        ws,
        ["--script", str(ws.events), "--tree", str(ws.tree)],
        "native-wheel-zoom",
    )
    checker = empty_tree_checker(ws.tree, "native-wheel-zoom")
    raise_if_failures([checker])
    expect_wheel_state(
        ws,
        "native-wheel-zoom",
        math.exp(0.2),
        zoom_tolerance=1e-4,
        center_tolerance=1e-2,
    )


def scenario_native_wheel_cancel(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root, label="Native wheel cancel", accent="#38bdf8", spin_seconds=7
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
        "native-wheel-cancel",
    )
    checker = empty_tree_checker(ws.tree, "native-wheel-cancel")
    raise_if_failures([checker])
    expect_wheel_state(
        ws,
        "native-wheel-cancel",
        1.0,
        zoom_tolerance=1e-4,
        center_tolerance=1e-3,
    )


def scenario_native_middle_drag_pan(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root, label="Native middle drag pan", accent="#38bdf8", spin_seconds=7
    )
    write_json_file(
        ws.events,
        [
            # Primary drag: reserved for content/interaction, must not pan. Use a
            # different delta than the middle drag so a primary-pans regression cannot
            # alias to the expected center.
            {"t": 0.05, "type": "down", "button": "primary", "x": 480, "y": 320},
            {"t": 0.08, "type": "move", "x": 540, "y": 390},
            {"t": 0.10, "type": "up", "button": "primary", "x": 540, "y": 390},
            # Middle click without movement: must be a no-op.
            {"t": 0.15, "type": "down", "button": "middle", "x": 300, "y": 200},
            {"t": 0.18, "type": "up", "button": "middle", "x": 300, "y": 200},
            # Middle-button hold-drag dx=40, dy=30: pans to (-40, -30) at zoom 1.
            {"t": 0.22, "type": "down", "button": "middle", "x": 480, "y": 320},
            {"t": 0.25, "type": "move", "x": 520, "y": 350},
            {"t": 0.28, "type": "up", "button": "middle", "x": 520, "y": 350},
            # No-button move after release: must not pan.
            {"t": 0.32, "type": "move", "x": 600, "y": 420},
        ],
        ws.root,
    )
    run_static(
        host_bin,
        ws,
        ["--script", str(ws.events), "--tree", str(ws.tree)],
        "native-middle-drag-pan",
    )
    checker = empty_tree_checker(ws.tree, "native-middle-drag-pan")
    raise_if_failures([checker])
    state = load_state(ws.state, "native-middle-drag-pan")
    expect_close(
        "native-middle-drag-pan: persisted zoom", 1.0, state["zoom"], 1e-4
    )
    expect_close(
        "native-middle-drag-pan: persisted center[0]", -40.0, state["center"][0], 1e-3
    )
    expect_close(
        "native-middle-drag-pan: persisted center[1]", -30.0, state["center"][1], 1e-3
    )


def scenario_hook_pass_through(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root,
        label="Hook pass through",
        accent="#38bdf8",
        spin_seconds=7,
        hooks=True,
    )
    write_hook_unit(
        ws,
        "pass",
        hook_id="pass-through",
        priority=0,
        source=HOOK_PASS_THROUGH_SOURCE,
    )
    write_json_file(ws.events, [wheel_event(0.05, 40.0)], ws.root)
    run_static(
        host_bin,
        ws,
        ["--script", str(ws.events), "--tree", str(ws.tree)],
        "hook-pass-through",
    )
    checker = empty_tree_checker(ws.tree, "hook-pass-through")
    raise_if_failures([checker])
    expect_wheel_state(
        ws,
        "hook-pass-through",
        math.exp(0.2),
        zoom_tolerance=1e-4,
        center_tolerance=1e-2,
    )


def scenario_hook_handles(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root,
        label="Hook handles",
        accent="#38bdf8",
        spin_seconds=7,
        hooks=True,
    )
    write_hook_unit(
        ws,
        "handles",
        hook_id="handles",
        priority=0,
        source=HOOK_HANDLES_SOURCE,
    )
    write_json_file(ws.events, [wheel_event(0.05, 40.0)], ws.root)
    run_static(
        host_bin,
        ws,
        ["--script", str(ws.events), "--tree", str(ws.tree)],
        "hook-handles",
    )
    checker = empty_tree_checker(ws.tree, "hook-handles")
    raise_if_failures([checker])
    expect_wheel_state(
        ws,
        "hook-handles",
        2.0,
        zoom_tolerance=1e-4,
        center_tolerance=1e-2,
    )


def scenario_hook_stateful(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root,
        label="Hook stateful",
        accent="#38bdf8",
        spin_seconds=7,
        hooks=True,
    )
    write_hook_unit(
        ws,
        "stateful",
        hook_id="stateful",
        priority=0,
        source=HOOK_STATEFUL_SOURCE,
    )
    write_json_file(
        ws.events,
        [wheel_event(0.05, 40.0), wheel_event(0.15, 40.0)],
        ws.root,
    )
    run_static(
        host_bin,
        ws,
        ["--script", str(ws.events), "--tree", str(ws.tree)],
        "hook-stateful",
    )
    checker = empty_tree_checker(ws.tree, "hook-stateful")
    raise_if_failures([checker])
    expect_wheel_state(
        ws,
        "hook-stateful",
        math.exp(0.2) * 2.0,
        zoom_tolerance=1e-4,
        center_tolerance=1e-2,
    )


def scenario_hook_error_consumes(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root,
        label="Hook error consumes",
        accent="#38bdf8",
        spin_seconds=7,
        hooks=True,
    )
    write_hook_unit(
        ws,
        "boom",
        hook_id="boom",
        priority=0,
        source=HOOK_ERROR_SOURCE,
    )
    write_json_file(ws.events, [wheel_event(0.05, 40.0)], ws.root)
    run_static(
        host_bin,
        ws,
        ["--script", str(ws.events), "--tree", str(ws.tree)],
        "hook-error-consumes",
    )
    checker = empty_tree_checker(ws.tree, "hook-error-consumes")
    raise_if_failures([checker])
    expect_wheel_state(
        ws,
        "hook-error-consumes",
        2.0,
        zoom_tolerance=1e-4,
        center_tolerance=1e-2,
    )


def scenario_node_controller(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root, label="Node controller", accent="#38bdf8", spin_seconds=7
    )
    write_atomic_text(ws.tool / "init.js", NODE_CONTROLLER_SOURCE, ws.root)
    run_static(
        host_bin,
        ws,
        ["--tool", str(ws.tool), "--tree", str(ws.tree)],
        "node-controller",
    )
    checker = load_tree(ws.tree, "node-controller")
    checker.require_keys(("editor.viewport", "editor.background", "editor.content"))
    checker.expect_no_error_keys()
    checker.expect("editor.background", "fill", "#ff0000ff")
    checker.expect_absent("editor.grid")
    raise_if_failures([checker])


def scenario_scripted_tool(host_bin: Path, ws_root: Path) -> None:
    ws = create_workspace(
        ws_root, label="Scripted tool", accent="#38bdf8", spin_seconds=7
    )
    write_atomic_text(ws.tool / "init.js", SCRIPTED_TOOL_SOURCE, ws.root)
    write_json_file(ws.events, [wheel_event(0.05, 40.0)], ws.root)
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
        "scripted-tool",
    )
    checker = load_tree(ws.tree, "scripted-tool")
    checker.require_keys(("editor.viewport", "editor.background", "editor.content"))
    checker.expect_no_error_keys()
    checker.expect("editor.background", "fill", "#00ff00ff")
    if ws.state.exists():
        state = load_state(ws.state, "scripted-tool")
        expect_close("scripted-tool: persisted zoom", 1.0, state["zoom"], 1e-4)
        expect_close(
            "scripted-tool: persisted center[0]",
            0.0,
            state["center"][0],
            1e-3,
        )
        expect_close(
            "scripted-tool: persisted center[1]",
            0.0,
            state["center"][1],
            1e-3,
        )
    raise_if_failures([checker])


def scenario_hold_left_menu(host_bin: Path, ws_root: Path) -> None:
    label, accent, spin = "Hold menu", "#38bdf8", 7
    ws = create_workspace(ws_root, label=label, accent=accent, spin_seconds=spin)
    press_x, press_y = PROOF_PRESS_SCREEN
    write_json_file(
        ws.events,
        [
            # Short click on the proof button: no menu and presses == 1.
            {"t": 0.05, "type": "tap", "key": "proof.press"},
            {"t": 0.25, "type": "mark", "name": "short"},
            # Stationary mouse hold over the proof button > 350 ms opens the host menu.
            {"t": 0.30, "type": "down", "button": "primary", "x": press_x, "y": press_y},
            {"t": 0.85, "type": "mark", "name": "opened"},
            # Release keeps the menu open and suppresses the held proof press.
            {"t": 0.90, "type": "up", "button": "primary", "x": press_x, "y": press_y},
            {"t": 1.00, "type": "mark", "name": "released"},
            # Clicking a host menu item closes the menu without pressing the proof button.
            {"t": 1.10, "type": "tap", "key": "editor.menu.item1"},
            {"t": 1.35, "type": "mark", "name": "closed"},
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
            "--tree-at",
            "mark:short,mark:opened,mark:released,mark:closed",
        ],
        "hold-left-menu",
    )
    short_checker = load_tree(
        tree_checkpoint_path(ws.tree, 0), "hold-left-menu checkpoint (mark:short)"
    )
    check_proof_core(short_checker, label, accent, 1, 0)
    short_checker.expect_no_host_menu()

    opened_checker = load_tree(
        tree_checkpoint_path(ws.tree, 1), "hold-left-menu checkpoint (mark:opened)"
    )
    check_proof_core(opened_checker, label, accent, 1, 0)
    opened_checker.expect_host_menu()
    opened_checker.expect_key_after("proof.label", "editor.menu")

    released_checker = load_tree(
        tree_checkpoint_path(ws.tree, 2), "hold-left-menu checkpoint (mark:released)"
    )
    check_proof_core(released_checker, label, accent, 1, 0)
    released_checker.expect_host_menu()

    closed_checker = load_tree(
        tree_checkpoint_path(ws.tree, 3), "hold-left-menu checkpoint (mark:closed)"
    )
    check_proof_core(closed_checker, label, accent, 1, 0)
    closed_checker.expect_no_host_menu()

    final_checker = load_tree(ws.tree, "hold-left-menu final")
    check_proof_core(final_checker, label, accent, 1, 0)
    final_checker.expect_no_host_menu()
    raise_if_failures([
        short_checker,
        opened_checker,
        released_checker,
        closed_checker,
        final_checker,
    ])


def scenario_hook_reload(host_bin: Path, ws_root: Path) -> None:
    label, accent, spin = "Hook reload", "#38bdf8", 7
    ws = create_workspace(
        ws_root, label=label, accent=accent, spin_seconds=spin, hooks=True
    )
    hook_dir = write_hook_unit(
        ws,
        "reloadable",
        hook_id="reloadable",
        priority=0,
        source=HOOK_PASS_THROUGH_SOURCE,
    )
    hook_source_path = hook_dir / "init.js"
    write_json_file(
        ws.events,
        [
            wheel_event(0.05, 40.0),
            {"t": 0.25, "type": "mark", "name": "before"},
            {"t": 0.50, "type": "mark", "name": "edit-hook"},
            {"t": 0.95, "type": "mark", "name": "after-hook"},
            wheel_event(1.05, -40.0),
            {"t": 1.25, "type": "mark", "name": "end"},
        ],
        ws.root,
    )

    def on_mark(mark: str) -> None:
        if mark == "edit-hook":
            # Temp file lives outside hooks/ so the source watcher only sees init.js change.
            write_atomic_text(hook_source_path, HOOK_HANDLES_SOURCE, ws.root)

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
        "hook-reload",
        ["before", "edit-hook", "after-hook", "end"],
        on_mark,
    )
    before_checker = load_tree(
        tree_checkpoint_path(ws.tree, 0),
        "hook-reload checkpoint (mark:before)",
    )
    check_proof_core(before_checker, label, accent, 0, 0, default_view=False)
    for key in ("proof.press", "proof.copy.press"):
        before_checker.expect_button(key, "Press proof")
    before_checker.rect_width("proof.card", 420.0 * math.exp(0.2), 0.25)
    before_checker.rect_height("proof.card", 164.0 * math.exp(0.2), 0.25)
    expected_zoom = math.exp(0.2) * 2.0
    final_checker = load_tree(ws.tree, "hook-reload final (mark:end)")
    # The final zoom culls the lower copy card under its Element bounds, so only
    # the original card's wrappers are rendered.
    check_proof_core(final_checker, label, accent, 0, 0, copy_visible=False, default_view=False)
    final_checker.expect_button("proof.press", "Press proof")
    final_checker.rect_width("proof.card", 420.0 * expected_zoom, 0.25)
    final_checker.rect_height("proof.card", 164.0 * expected_zoom, 0.25)
    raise_if_failures([before_checker, final_checker])
    expect_wheel_state(
        ws,
        "hook-reload",
        expected_zoom,
        zoom_tolerance=1e-4,
        center_tolerance=1e-2,
    )


SCENARIOS = [
    (
        "baseline",
        "isolated proof mount renders both 16-Element card scenes (original + copy), labels, buttons, bottom controls (toggle/sync/stop), and accent",
        scenario_baseline,
    ),
    (
        "press",
        "two headless taps on proof.press and one on proof.copy.press reach independent counts",
        scenario_press,
    ),
    (
        "config-reload",
        "live config edit updates both cards' label/accent and controls and preserves both press counts",
        scenario_config_reload,
    ),
    (
        "source-reload",
        "live card.js source reload replaces both cards' press labels and preserves both press counts and controls",
        scenario_source_reload,
    ),
    (
        "native-wheel-zoom",
        "plain wheel zooms at cursor via native default and persists state (no hooks)",
        scenario_native_wheel_zoom,
    ),
    (
        "native-wheel-cancel",
        "equal opposite plain wheel pairs cancel through native default with no drift",
        scenario_native_wheel_cancel,
    ),
    (
        "native-middle-drag-pan",
        "middle-button hold-drag pans and persists; primary drag, middle click, and post-release move do not pan",
        scenario_native_middle_drag_pan,
    ),
    (
        "node-controller",
        "content @app/nodes controllers override background fill and hide grid via narrow commands",
        scenario_node_controller,
    ),
    (
        "scripted-tool",
        "scripted @app/tools handler consumes wheel before native default with camera unchanged",
        scenario_scripted_tool,
    ),
    (
        "hold-left-menu",
        "host hold-left menu opens on mouse hold, stays after release, suppresses the held press, and closes on item click",
        scenario_hold_left_menu,
    ),
    (
        "hook-pass-through",
        "pass-through wheel hook lets native default run once and persists state",
        scenario_hook_pass_through,
    ),
    (
        "hook-handles",
        "handled wheel hook mutates camera directly, skips native default, persists",
        scenario_hook_handles,
    ),
    (
        "hook-stateful",
        "stateful hook passes first wheel to native default then handles second directly",
        scenario_hook_stateful,
    ),
    (
        "hook-error-consumes",
        "hook error after camera mutation consumes event, skips default, keeps mutation",
        scenario_hook_error_consumes,
    ),
    (
        "hook-reload",
        "live hook source reload changes wheel handling without rebuild (proof width/state)",
        scenario_hook_reload,
    ),
]


def parse_args(argv=None):
    parser = argparse.ArgumentParser(
        prog="fast-content-check.py",
        description=(
            "Fast isolated headless checks for Hippocompass content, native wheel default, "
            "native middle-button drag pan, host hold-left menu, direct input hooks, and "
            "M2 @app/nodes/@app/tools script capabilities using a prebuilt host binary. "
            "Never invokes Cargo or builds Rust."
        ),
        epilog=(
            "Host binary resolution: non-empty HIPPOCOMPASS_HOST_BIN (relative paths "
            "resolve from the invocation directory), else "
            "$CARGO_TARGET_DIR/debug/hippocompass-host (relative CARGO_TARGET_DIR "
            "resolves from the repository root), else "
            "<repo-root>/target/debug/hippocompass-host. Custom target triples need "
            "HIPPOCOMPASS_HOST_BIN. Scenarios run in fresh temporary workspaces with "
            "copied proof content, isolated temp config/state, and temp hooks roots "
            "selected via HIPPOCOMPASS_HOOKS for hook scenarios; they never touch "
            "repository or user state."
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
        width = max(len(name) for name, _, _ in SCENARIOS)
        for name, description, _ in SCENARIOS:
            print(f"{name:{width}}  {description}")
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
