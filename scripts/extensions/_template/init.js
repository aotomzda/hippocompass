// Template extension. Copy this directory to scripts/extensions/<name>/ and rename.
// Keep `caps: []` (PsychoScript has no fs/net/process); use @app/* capabilities only.
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const camera = require("@app/camera");
const ui = require("@rune/ui");

const OVERLAY_ID = "ext.template";

function buildSurface() {
  return ui.box({ key: "template.root" }, [
    ui.text("Template extension", { color: "$text", size: 12 }),
  ]);
}

function openPanel() {
  overlays.open(OVERLAY_ID, {
    anchorX: 100,
    anchorY: 100,
    modal: false,
    blocksInput: false,
    zOrder: 50,
    surface: buildSurface(),
  });
}

function closePanel() {
  overlays.close(OVERLAY_ID);
}

// Define named functions (hoisted) before enter so enter can call them.
function onToggle() {
  // toggle state here
  openPanel();
}

exports.enter = function (props) {
  cmds.register("template.toggle", "onToggle");
  cmds.register("template.close", "onClose");
  slots.contribute({
    slot: "menu.main",
    id: "template.item",
    label: "Template",
    command: "template.toggle",
    order: 60,
  });
};

exports.onToggle = onToggle;

exports.onClose = closePanel;

exports.saveHotState = function () {
  return {};
};

exports.loadHotState = function (saved) {
  // restore state here
};
