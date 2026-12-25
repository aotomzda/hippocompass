// Test-owned synthetic content fixture for host click selection and bindings.
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const config = require("@app/config");
const tools = require("@app/tools");

let presses = 0;
let configSeen = [];

config.changed.Connect((next) => {
  configSeen.push(next);
  console.log("selection-config:" + JSON.stringify(next));
});

module.exports = {
  render() {
    return ui.box({ w: 1, h: 1 }, []);
  },
  renderBox(view, props) {
    return ui.box({
      key: "box." + ((props && props.tag) || "x"),
      w: 10,
      h: 10,
      fill: ui.hex("#60a5fa"),
    });
  },
  renderClickable(view, props) {
    return ui.box({ key: "click.root", w: 1, h: 1 }, [
      ui.box(
        {
          key: "click.button",
          role: "button",
          label: "Clickable",
          focusable: true,
          pin: { left: props.bx, top: props.by },
          w: props.bw,
          h: props.bh,
          fill: ui.hex("#60a5fa"),
          onPress() {
            presses += 1;
            console.log("selection-press:" + presses);
          },
        },
        [ui.text("Clickable", { key: "click.button.text", size: 12, color: ui.hex("#111827") })],
      ),
      ui.box({
        key: "click.plain",
        pin: { left: props.px, top: props.py },
        w: 20,
        h: 20,
        fill: ui.hex("#22c55e"),
      }),
    ]);
  },
  attachElement(parentId, exportName, props, bounds) {
    const options = bounds === null || bounds === undefined ? null : { bounds };
    return nodes.attachElement(parentId, exportName, props, options);
  },
  remove(id) {
    return nodes.removeElement(id);
  },
  setBounds(id, bounds) {
    return nodes.setElement(id, { bounds });
  },
  pause(id, mode) {
    return nodes.pauseElement(id, mode || "render");
  },
  resume(id) {
    return nodes.resumeElement(id);
  },
  pressCount() {
    return presses;
  },
  configSeen() {
    return configSeen;
  },
  currentConfig() {
    return config.get();
  },
  selectNode(id) {
    return tools.selectNode(id);
  },
  session() {
    return tools.session();
  },
};
