const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const config = require("@app/config");
let entered = 0;
let renders = 0;
module.exports = {
  render(view, props) {
    renders += 1;
    console.log("node-card-render:" + JSON.stringify(props));
    return ui.box({ w: 20, h: 20, fill: ui.hex((props && props.color) || "#22c55e") }, [
      ui.text("card", { key: "node.card.text" }),
    ]);
  },
  renderChild(view, props) {
    console.log("node-child-render:" + JSON.stringify(props));
    return ui.box({ w: 8, h: 8, fill: ui.hex((props && props.color) || "#f97316") });
  },
  renderBoom(view, props) {
    throw new Error("node child boom " + "y".repeat(500));
  },
  renderNullChild(view, props) {
    return null;
  },
  enter() { entered += 1; console.log("node-card-enter"); config.changed.Connect((value) => console.log("node-card-config:" + JSON.stringify(value))); },
  ready() { console.log("node-card-ready"); },
  exit() { console.log("node-card-exit"); },
  state() { return { entered, renders, config: config.get() }; },
  rootInfo() {
    return { root: nodes.root(), list: nodes.list(), getRoot: nodes.get(nodes.root().id) };
  },
  attachChild(props, options) {
    const root = nodes.root();
    return nodes.attachElement(root.id, "renderChild", props, options);
  },
  attachChildAt(parentId, props) { return nodes.attachElement(parentId, "renderChild", props); },
  setRoot(payload) { return nodes.setElement(nodes.root().id, payload); },
  removeRoot() { return nodes.removeElement(nodes.root().id); },
  pauseSelf(mode) { return nodes.pauseElement(nodes.root().id, mode); },
  resumeSelf() { return nodes.resumeElement(nodes.root().id); },
  wakeSelf() { return nodes.wakeElement(nodes.root().id); },
  pauseGroup(group, mode) { return nodes.pauseGroup(group, mode); },
  resumeGroup(group) { return nodes.resumeGroup(group); },
  wakeGroup(group) { return nodes.wakeGroup(group); },
  nodesInGroup(group) { return nodes.nodesInGroup(group); },
  controllerOps() {
    return {
      attach: typeof nodes.attachController,
      remove: typeof nodes.removeController,
      command: typeof nodes.command,
      events: typeof nodes.events,
    };
  },
  getAt(id) { return nodes.get(id); },
  attachAt(id, props) { return nodes.attachElement(id, "renderChild", props); },
  setAt(id, payload) { return nodes.setElement(id, payload); },
  removeAt(id) { return nodes.removeElement(id); },
  configValue() { return config.get(); },
  connectConfig() {
    config.changed.Connect((value) => console.log("node-card-config:" + JSON.stringify(value)));
    return true;
  },
};
