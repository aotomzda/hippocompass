// Latency probe content unit: compares the low-latency (raw) pointer lane vs the
// managed pointer lane. Mount with `--tool scripts/latency`.
//
// To drive it, add to config.json:
//   "input": { "keymap": [
//     { "trigger": "pointer.move", "when": "latency.mode == 'raw'", "command": "latency.rawMove" },
//     { "trigger": "pointer.move", "when": "latency.mode == 'managed'", "command": "latency.managedMove" }
//   ]}
// Then toggle mode via the on-screen buttons; each pointer move logs its lane + timestamp.
// Note: `pointer.move` is always immediate on Idle hover; `lane` only affects button `.drag`.
const ui = require("@rune/ui");
const cmds = require("@app/commands");
const input = require("@app/input");
const overlays = require("@app/overlays");

const OVERLAY_ID = "latency.probe";

let mode = "raw";
let rawCount = 0;
let managedCount = 0;
let lastRawTs = 0;
let lastManagedTs = 0;

function stamp() {
  try { return Date.now(); } catch (e) { return 0; }
}

function applyMode(next) {
  mode = next;
  input.setContext("latency.mode", mode);
  refreshOverlay();
}

function buildSurface() {
  return ui.box({ key: "root" }, [
    ui.box({
      key: "panel",
      pin: { left: 20, top: 20 },
      w: 380,
      h: 200,
      radius: 12,
      fill: "#0f172a",
      border: "#4ade80",
      borderWidth: 1,
    }, [
      ui.text("Latency probe: " + mode, {
        key: "title",
        pin: { left: 12, top: 12 },
        size: 16,
        weight: "semibold",
        color: "#f8fafc",
      }),
      ui.box({
        key: "rawBtn",
        role: "button",
        label: "Raw mode",
        pin: { left: 12, top: 44 },
        w: 100,
        h: 32,
        radius: 8,
        fill: "#4ade80",
        align: "center",
        justify: "center",
        onPress() { applyMode("raw"); },
      }, [ui.text("Raw", { size: 13, weight: "semibold", color: "#0f172a" })]),
      ui.box({
        key: "managedBtn",
        role: "button",
        label: "Managed mode",
        pin: { left: 124, top: 44 },
        w: 120,
        h: 32,
        radius: 8,
        fill: "#60a5fa",
        align: "center",
        justify: "center",
        onPress() { applyMode("managed"); },
      }, [ui.text("Managed", { size: 13, weight: "semibold", color: "#0f172a" })]),
      ui.text("raw moves: " + rawCount + "  last: " + lastRawTs, {
        key: "rawStat",
        pin: { left: 12, top: 90 },
        size: 13,
        color: "#f8fafc",
      }),
      ui.text("managed moves: " + managedCount + "  last: " + lastManagedTs, {
        key: "managedStat",
        pin: { left: 12, top: 112 },
        size: 13,
        color: "#f8fafc",
      }),
      ui.text("Move the pointer to compare dispatch latency.", {
        key: "hint",
        pin: { left: 12, top: 140 },
        size: 12,
        color: "#94a3b8",
      }),
    ]),
  ]);
}

function refreshOverlay() {
  overlays.update(OVERLAY_ID, { surface: buildSurface() });
}

exports.onRawMove = function(payload) {
  rawCount += 1;
  lastRawTs = stamp();
  console.log("latency: raw #" + rawCount + " t=" + lastRawTs + " " + JSON.stringify(payload));
  refreshOverlay();
};

exports.onManagedMove = function(payload) {
  managedCount += 1;
  lastManagedTs = stamp();
  console.log("latency: managed #" + managedCount + " t=" + lastManagedTs + " " + JSON.stringify(payload));
  refreshOverlay();
};

function render(view) {
  return ui.box({ w: 1, h: 1 }, []);
}

function enter() {
  cmds.register("latency.rawMove", "onRawMove", { lane: "raw" });
  cmds.register("latency.managedMove", "onManagedMove", { lane: "managed" });
  applyMode(mode);
  overlays.open(OVERLAY_ID, {
    anchorX: 0,
    anchorY: 0,
    modal: false,
    blocksInput: false,
    zOrder: 40,
    surface: buildSurface(),
  });
  console.log("latency:enter");
}

function ready() {
  console.log("latency:ready");
}

function exit() {
  overlays.close(OVERLAY_ID);
  console.log("latency:exit");
}

function saveHotState() {
  return { mode, rawCount, managedCount, lastRawTs, lastManagedTs };
}

function loadHotState(saved) {
  if (saved && typeof saved === "object") {
    mode = typeof saved.mode === "string" ? saved.mode : mode;
    rawCount = typeof saved.rawCount === "number" ? saved.rawCount : rawCount;
    managedCount = typeof saved.managedCount === "number" ? saved.managedCount : managedCount;
    lastRawTs = typeof saved.lastRawTs === "number" ? saved.lastRawTs : lastRawTs;
    lastManagedTs = typeof saved.lastManagedTs === "number" ? saved.lastManagedTs : lastManagedTs;
  }
  applyMode(mode);
}

module.exports = {
  render,
  enter,
  ready,
  exit,
  saveHotState,
  loadHotState,
  onRawMove: exports.onRawMove,
  onManagedMove: exports.onManagedMove,
};
