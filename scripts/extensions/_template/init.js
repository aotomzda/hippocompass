// Template extension. Copy this directory to scripts/extensions/<name>/ and rename.
// Keep `caps: []` (PsychoScript has no fs/net/process); use @app/* capabilities only.
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const ui = require("@rune/ui");

const OVERLAY_ID = "ext.template";
let isOpen = false;

function buildSurface() {
  return ui.col(
    {
      key: "template.root",
      w: 240,
      pad: 12,
      gap: 8,
      radius: 10,
      fill: "$surface.overlay",
      border: "$border",
      borderWidth: 1,
      mouseFilter: "stop",
    },
    [
      ui.row({ key: "template.hdr", w: "fill", align: "center", justify: "between" }, [
        ui.text("Template extension", { color: "$text", size: 12, face: "semibold" }),
        ui.kitButton({ key: "template.close", label: "×", size: "sm", kind: "ghost", onPress: closePanel }),
      ]),
      ui.text("Replace this surface with your extension UI.", { color: "$muted", size: 11 }),
    ]
  );
}

function openPanel() {
  isOpen = true;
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
  isOpen = false;
  overlays.close(OVERLAY_ID);
}

// Define named functions (hoisted) before enter so enter can call them.
function onToggle() {
  if (isOpen) closePanel();
  else openPanel();
}

exports.enter = function () {
  cmds.register("template.toggle", "onToggle");
  cmds.register("template.close", "onClose");
  slots.contribute({
    slot: "menu.main",
    id: "template.item",
    label: "Template",
    command: "template.toggle",
    order: 60,
  });
  if (isOpen) openPanel();
};

exports.exit = function () {
  closePanel();
};

exports.onToggle = onToggle;

exports.onClose = closePanel;

exports.saveHotState = function () {
  return { isOpen };
};

exports.loadHotState = function (saved) {
  if (saved && typeof saved.isOpen === "boolean") isOpen = saved.isOpen;
};
