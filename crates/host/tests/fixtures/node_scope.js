const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const config = require("@app/config");
function log(name, value) { console.log(name + ":" + JSON.stringify(value)); }
let childId = null;
module.exports = {
  render(view, props) {
    log("node-scope-render", props);
    return ui.box({ w: 10, h: 10 });
  },
  renderChild(view, props) {
    log("node-scope-child-render", props);
    return ui.box({ w: 4, h: 4 });
  },
  enter() {
    const root = nodes.root();
    const selfId = root.id;
    const list = nodes.list();
    const outsideId = config.get() && config.get().outsideId;
    const info = {
      selfId,
      rootKind: root.kind,
      listRoot: list.root,
      listIds: list.nodes.map((n) => n.id),
      outsideGet: nodes.get(outsideId),
      outsideSet: nodes.setElement(outsideId, { props: { x: 1 } }),
      outsideRemove: nodes.removeElement(outsideId),
      outsideAttach: nodes.attachElement(outsideId, "renderChild", {}),
      controllerOps: {
        attach: String(typeof nodes.attachController),
        remove: String(typeof nodes.removeController),
        command: String(typeof nodes.command),
        events: String(typeof nodes.events),
      },
      removeRoot: nodes.removeElement(selfId),
      pauseBadMode: nodes.pauseElement(selfId, "off"),
      pauseRoot: nodes.pauseElement(selfId, "render"),
      resumeRoot: nodes.resumeElement(selfId),
      wakeRoot: nodes.wakeElement(selfId),
      nodesInGroupEmpty: nodes.nodesInGroup("empty"),
      pauseGroupEmpty: nodes.pauseGroup("empty", "render"),
      setRootProps: nodes.setElement(selfId, { props: { label: "from-node" } }),
      setRootScript: nodes.setElement(selfId, { script: "node_card.js" }),
    };
    log("node-scope-enter", info);
    childId = nodes.attachElement(selfId, "renderChild", { color: "#112233" }, { groups: ["scopegrp"] });
    log("node-scope-child", {
      childId,
      nodesInGroup: nodes.nodesInGroup("scopegrp"),
      rootChildren: nodes.get(selfId).children,
    });
    const grandChild = nodes.attachElement(childId, "renderChild", { color: "#445566" });
    log("node-scope-grand", { grandChild, nodesInGroup: nodes.nodesInGroup("scopegrp") });
    log("node-scope-pause-group", {
      changed: nodes.pauseGroup("scopegrp", "render"),
      inGroup: nodes.nodesInGroup("scopegrp"),
    });
    log("node-scope-resume-group", { changed: nodes.resumeGroup("scopegrp") });
  },
  ready() {
    log("node-scope-ready", { root: nodes.root().id, inGroup: nodes.nodesInGroup("scopegrp") });
  },
  exit() { console.log("node-scope-exit"); },
};
