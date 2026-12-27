// Simple latency probe scene: compares the low-latency (raw) pointer lane vs the
// managed pointer lane. Mount with `--tool scripts/latency`.
//
// To drive it, add to config.json:
//   "input": { "keymap": [
//     { "trigger": "pointer.move", "when": "latency.mode == 'raw'", "command": "latency.rawMove", "lane": "raw" },
//     { "trigger": "pointer.move", "when": "latency.mode == 'managed'", "command": "latency.managedMove", "lane": "managed" }
//   ]}
// Then toggle mode via the on-screen buttons; each pointer move logs its lane + timestamp.
const ui = require("@rune/ui");
const cmds = require("@app/commands");
const input = require("@app/input");

let mode = "raw";
let rawCount = 0;
let managedCount = 0;
let lastRawTs = 0;
let lastManagedTs = 0;

function stamp() {
  try { return Date.now(); } catch (e) { return 0; }
}

function handleRaw(payload) {
  rawCount += 1;
  lastRawTs = stamp();
  console.log("latency: raw #" + rawCount + " t=" + lastRawTs + " " + JSON.stringify(payload));
}

function handleManaged(payload) {
  managedCount += 1;
  lastManagedTs = stamp();
  console.log("latency: managed #" + managedCount + " t=" + lastManagedTs + " " + JSON.stringify(payload));
}

function applyMode(next) {
  mode = next;
  input.setContext("latency.mode", mode);
}

function render(view) {
  return ui.box({ w: 1, h: 1 }, [
    ui.box({
      key: "panel",
      pin: { left: 20, top: 20 },
      w: 360,
      h: 180,
      radius: 12,
      fill: ui.hex("#0f172a"),
      border: ui.hex("#4ade80"),
      borderWidth: 1,
    }, [
      ui.text("Latency probe: " + mode, {
        key: "title",
        pin: { left: 12, top: 12 },
        size: 16,
        weight: "semibold",
        color: ui.hex("#f8fafc"),
      }),
      ui.box({
        key: "rawBtn",
        role: "button",
        label: "Raw mode",
        pin: { left: 12, top: 44 },
        w: 100,
        h: 32,
        radius: 8,
        fill: ui.hex("#4ade80"),
        align: "center",
        justify: "center",
        onPress() { applyMode("raw"); },
      }, [ui.text("Raw", { size: 13, weight: "semibold", color: ui.hex("#0f172a") })]),
      ui.box({
        key: "managedBtn",
        role: "button",
        label: "Managed mode",
        pin: { left: 124, top: 44 },
        w: 120,
        h: 32,
        radius: 8,
        fill: ui.hex("#60a5fa"),
        align: "center",
        justify: "center",
        onPress() { applyMode("managed"); },
      }, [ui.text("Managed", { size: 13, weight: "semibold", color: ui.hex("#0f172a") })]),
      ui.text("raw moves: " + rawCount + "  last: " + lastRawTs, {
        key: "rawStat",
        pin: { left: 12, top: 90 },
        size: 13,
        color: ui.hex("#f8fafc"),
      }),
      ui.text("managed moves: " + managedCount + "  last: " + lastManagedTs, {
        key: "managedStat",
        pin: { left: 12, top: 112 },
        size: 13,
        color: ui.hex("#f8fafc"),
      }),
      ui.text("Move the pointer to compare dispatch latency.", {
        key: "hint",
        pin: { left: 12, top: 140 },
        size: 12,
        color: ui.hex("#94a3b8"),
      }),
    ]),
  ]);
}

function enter() {
  cmds.register("latency.rawMove", handleRaw, { lane: "raw" });
  cmds.register("latency.managedMove", handleManaged, { lane: "managed" });
  applyMode(mode);
  console.log("latency:enter");
}

function ready() {
  console.log("latency:ready");
}

function exit() {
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
};
