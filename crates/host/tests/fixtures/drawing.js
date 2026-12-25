// Test-owned synthetic content fixture for host freehand drawing tests.
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const tools = require("@app/tools");

let presses = 0;
let drags = [];
let mode = "pass";
const consumer = tools.register("consumer", "handleToolInput");

module.exports = {
  render() {
    return ui.box({ key: "draw.world", w: 1, h: 1 }, []);
  },
  renderDraggable(view, props) {
    return ui.box({ key: "draw.control.root", w: 1, h: 1 }, [
      ui.box(
        {
          key: "draw.control",
          role: "button",
          label: "Draggable",
          focusable: true,
          pin: { left: props.x, top: props.y },
          w: props.w,
          h: props.h,
          fill: ui.hex("#60a5fa"),
          onPress() {
            presses += 1;
            console.log("draw-press:" + presses);
          },
          onDrag(e) {
            drags.push(e.phase);
            console.log("draw-drag:" + e.phase);
          },
        },
        [],
      ),
    ]);
  },
  attachElement(parentId, exportName, props, bounds) {
    const options = bounds === null || bounds === undefined ? null : { bounds };
    return nodes.attachElement(parentId, exportName, props, options);
  },
  pressCount() {
    return presses;
  },
  drags() {
    return drags;
  },
  clearDrags() {
    drags = [];
  },
  setMode(next) {
    mode = next;
  },
  registration() {
    return { consumer };
  },
  handleToolInput(ev) {
    if (mode === "consume" && ev.kind === "drag") {
      return true;
    }
    return false;
  },
};
