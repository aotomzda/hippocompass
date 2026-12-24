const ui = require("@rune/ui");
const nodes = require("@app/nodes");
module.exports = {
  render(view, props) { return ui.box({ w: 4, h: 4 }); },
  renderChild(view, props) { return ui.box({ w: 2, h: 2 }); },
  enter() {
    console.log("nested-parent-enter");
    const root = nodes.root();
    const child = nodes.attachElement(root.id, "renderChild", {}, {
      script: "node_child.js",
      bounds: { x: -5, y: -5, width: 10, height: 10 },
    });
    console.log("nested-child-id:" + JSON.stringify({ child }));
  },
  exit() { console.log("nested-parent-exit"); },
};
