// Reference opt-in PsychoScript extension: ink stroke editing modes, restyle presets, and undo/redo.
// Mount via `--extensions scripts/extensions`.
// Pair with `config.json` keymap rules using `ink.mode == 'move'` / `ink.mode == 'erase'`.
const cmds = require("@app/commands");
const slots = require("@app/slots");
const input = require("@app/input");
const ink = require("@app/ink");

exports.enter = function() {
  input.setContext("ink.mode", "pen");

  cmds.register("inkEditor.modePen", "onModePen");
  cmds.register("inkEditor.modeMove", "onModeMove");
  cmds.register("inkEditor.modeErase", "onModeErase");
  cmds.register("inkEditor.restyleBlue", "onRestyleBlue");
  cmds.register("inkEditor.restyleRed", "onRestyleRed");
  cmds.register("inkEditor.restyleBold", "onRestyleBold");

  slots.contribute({ slot: "menu.hold", id: "ink.mode.pen", label: "Mode: Pen", command: "inkEditor.modePen", order: 10 });
  slots.contribute({ slot: "menu.hold", id: "ink.mode.move", label: "Mode: Move Stroke", command: "inkEditor.modeMove", order: 11 });
  slots.contribute({ slot: "menu.hold", id: "ink.mode.erase", label: "Mode: Eraser", command: "inkEditor.modeErase", order: 12 });
  slots.contribute({ slot: "menu.hold", id: "ink.restyle.blue", label: "Stroke: Blue", command: "inkEditor.restyleBlue", when: "inkSelection", order: 20 });
  slots.contribute({ slot: "menu.hold", id: "ink.restyle.red", label: "Stroke: Red", command: "inkEditor.restyleRed", when: "inkSelection", order: 21 });
  slots.contribute({ slot: "menu.hold", id: "ink.restyle.bold", label: "Stroke: Bold (6px)", command: "inkEditor.restyleBold", when: "inkSelection", order: 22 });
  slots.contribute({ slot: "menu.hold", id: "ink.delete", label: "Delete Stroke", command: "ink.delete", when: "inkSelection", order: 25 });
  slots.contribute({ slot: "menu.hold", id: "ink.undo", label: "Undo Ink", command: "ink.undo", order: 30 });
  slots.contribute({ slot: "menu.hold", id: "ink.redo", label: "Redo Ink", command: "ink.redo", order: 31 });
};

exports.onModePen = function() { input.setContext("ink.mode", "pen"); };
exports.onModeMove = function() { input.setContext("ink.mode", "move"); };
exports.onModeErase = function() { input.setContext("ink.mode", "erase"); };

exports.onRestyleBlue = function() {
  const id = ink.selected();
  if (id !== null) ink.restyleStroke(id, { color: "#60a5fa" });
};

exports.onRestyleRed = function() {
  const id = ink.selected();
  if (id !== null) ink.restyleStroke(id, { color: "#ef4444" });
};

exports.onRestyleBold = function() {
  const id = ink.selected();
  if (id !== null) ink.restyleStroke(id, { width: 6 });
};
