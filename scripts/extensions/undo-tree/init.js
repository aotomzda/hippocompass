// Reference opt-in PsychoScript extension: visual undo-tree explorer & functional transform editor.
// Mount via `--extensions scripts/extensions`.
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const history = require("@app/history");
const ui = require("@rune/ui");

const OVERLAY_ID = "ext.undoTree";
const PANEL_W = 420;
const PANEL_H = 380;

let isOpen = false;
let anchorX = 520;
let anchorY = 64;
let snapshot = null;

function refreshSnapshot() {
  snapshot = history.tree();
}

function nodeDepth(nodeMap, id) {
  let d = 0;
  let cur = nodeMap[id];
  let guard = 0;
  while (cur && cur.parent !== null && guard < 128) {
    d += 1;
    cur = nodeMap[cur.parent];
    guard += 1;
  }
  return d;
}

function flattenTree(tree) {
  if (!tree || !Array.isArray(tree.nodes)) return [];
  const nodeMap = {};
  for (let i = 0; i < tree.nodes.length; i += 1) {
    const n = tree.nodes[i];
    nodeMap[n.id] = n;
  }
  const rows = [];
  const stack = [{ id: tree.root, depth: 0 }];
  while (stack.length > 0 && rows.length < 160) {
    const item = stack.pop();
    const n = nodeMap[item.id];
    if (!n) continue;
    rows.push({ node: n, depth: item.depth });
    if (Array.isArray(n.children)) {
      for (let i = n.children.length - 1; i >= 0; i -= 1) {
        stack.push({ id: n.children[i], depth: item.depth + 1 });
      }
    }
  }
  return rows;
}

function buildConnectorPrims(rows) {
  const prims = [];
  const rowIndex = {};
  for (let i = 0; i < rows.length; i += 1) {
    rowIndex[rows[i].node.id] = i;
  }
  const stepX = 16;
  const stepY = 22;
  for (let i = 0; i < rows.length; i += 1) {
    const r = rows[i];
    const x = 10 + Math.min(r.depth, 10) * stepX;
    const y = 10 + i * stepY;
    if (r.node.parent !== null && rowIndex[r.node.parent] !== undefined) {
      const pi = rowIndex[r.node.parent];
      const pr = rows[pi];
      const px = 10 + Math.min(pr.depth, 10) * stepX;
      const py = 10 + pi * stepY;
      prims.push(ui.line(px, py, px, y, { width: 1.5, color: "#64748b" }));
      prims.push(ui.line(px, y, x, y, { width: 1.5, color: "#64748b" }));
    }
    const dotCol = r.node.id === snapshot.current ? "#f59e0b" : (r.node.onActivePath ? "#60a5fa" : "#475569");
    prims.push(ui.ring(x, y, 4, 0, Math.PI * 2, 1, { width: 2, color: dotCol }));
  }
  return prims;
}

function buildRow(item, curId) {
  const n = item.node;
  const isCurrent = n.id === curId;
  const domains = Array.isArray(n.domains) && n.domains.length > 0 ? " [" + n.domains.join(",") + "]" : "";
  const prov = n.sourceId !== null ? " <- #" + n.sourceId : "";
  const prefix = isCurrent ? "* " : (n.onActivePath ? "| " : "  ");
  const title = prefix + "#" + n.id + " " + (n.label || "edit") + domains + prov;
  const actions = [];
  if (n.id !== 0 && n.onActivePath) {
    actions.push(
      ui.kitButton({
        key: "ut.drop." + n.id,
        label: "Drop",
        size: "sm",
        kind: "ghost",
        onPress: () => {
          history.drop(n.id);
        },
      })
    );
  } else if (n.id !== 0 && !n.onActivePath) {
    actions.push(
      ui.kitButton({
        key: "ut.pick." + n.id,
        label: "Apply",
        size: "sm",
        kind: "ghost",
        onPress: () => {
          history.cherryPick(n.id);
        },
      })
    );
  }
  return ui.row(
    {
      key: "ut.row." + n.id,
      w: "fill",
      gap: 6,
      padX: 6,
      padY: 3,
      align: "center",
      radius: 4,
      fill: isCurrent ? "$surface.selected" : (n.onActivePath ? "$surface.raised" : "$surface.base"),
    },
    [
      ui.box(
        {
          key: "ut.go." + n.id,
          role: "button",
          w: n.id === 0 ? 340 : 270,
          h: 24,
          radius: 4,
          label: title,
          color: isCurrent ? "$accent" : "$text",
          onPress: () => {
            history.goto(n.id);
          },
        },
        [ui.text(title, { color: isCurrent ? "$accent" : "$text", size: 12 })]
      ),
    ].concat(actions)
  );
}

function buildSurface() {
  if (!snapshot) refreshSnapshot();
  const rows = flattenTree(snapshot);
  const prims = buildConnectorPrims(rows);
  const rowNodes = [];
  for (let i = 0; i < rows.length; i += 1) {
    rowNodes.push(buildRow(rows[i], snapshot.current));
  }
  const graphH = Math.max(40, rows.length * 22);
  return ui.box({ key: "ut.root" }, [
    ui.col(
      {
        key: "ut.panel",
        pin: { left: 0, top: 0 },
        w: PANEL_W,
        h: PANEL_H,
        gap: 6,
        pad: 10,
        radius: 10,
        fill: "$surface.overlay",
        border: "$border",
        borderWidth: 1,
        mouseFilter: "stop",
      },
      [
        ui.row({ key: "ut.header", w: "fill", gap: 6, align: "center", justify: "between" }, [
          ui.text("Undo Tree (" + snapshot.count + ")", { key: "ut.title", color: "$text", size: 14 }),
          ui.row({ key: "ut.controls", gap: 4, align: "center" }, [
            ui.kitButton({
              key: "ut.undo",
              label: "Undo",
              size: "sm",
              disabled: !snapshot.canUndo,
              onPress: () => { history.undo(); },
            }),
            ui.kitButton({
              key: "ut.redo",
              label: "Redo",
              size: "sm",
              disabled: !snapshot.canRedo,
              onPress: () => { history.redo(); },
            }),
            ui.kitButton({
              key: "ut.prev",
              label: "<",
              size: "sm",
              kind: "ghost",
              onPress: () => { history.switchBranch(-1); },
            }),
            ui.kitButton({
              key: "ut.next",
              label: ">",
              size: "sm",
              kind: "ghost",
              onPress: () => { history.switchBranch(1); },
            }),
            ui.kitButton({
              key: "ut.close",
              label: "x",
              size: "sm",
              kind: "ghost",
              onPress: () => { closePanel(); },
            }),
          ]),
        ]),
        ui.scroll({ key: "ut.scroll", w: "fill", h: "fill", gap: 4 }, [
          ui.row({ key: "ut.body", w: "fill", gap: 6, align: "start" }, [
            ui.canvas({ key: "ut.graph", w: 48, h: graphH, mouseFilter: "ignore" }, prims),
            ui.col({ key: "ut.list", w: "fill", gap: 2 }, rowNodes),
          ]),
        ]),
      ]
    ),
  ]);
}

function renderPanel() {
  if (!isOpen) return;
  refreshSnapshot();
  overlays.open(OVERLAY_ID, {
    anchorX,
    anchorY,
    modal: false,
    blocksInput: false,
    zOrder: 55,
    surface: buildSurface(),
  });
}

function closePanel() {
  isOpen = false;
  overlays.close(OVERLAY_ID);
}

exports.enter = function () {
  cmds.register("undoTree.toggle", "onToggle");
  cmds.register("undoTree.open", "onOpen");
  cmds.register("undoTree.close", "onClose");
  history.onChange("onHistoryChange");
  slots.contribute({
    slot: "menu.hold",
    id: "undoTree.toggle",
    label: "Undo Tree",
    command: "undoTree.toggle",
    order: 50,
  });
};

exports.onToggle = function () {
  if (isOpen) {
    closePanel();
  } else {
    isOpen = true;
    renderPanel();
  }
};

exports.onOpen = function (args) {
  if (args && typeof args.x === "number") anchorX = args.x;
  if (args && typeof args.y === "number") anchorY = args.y;
  isOpen = true;
  renderPanel();
};

exports.onClose = closePanel;

exports.onHistoryChange = function (next) {
  snapshot = next;
  if (isOpen) renderPanel();
};
