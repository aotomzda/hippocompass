// Reference opt-in PsychoScript extension: slot-driven screen-space hold menu.
// Mount via `--extensions scripts/extensions`.
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const input = require("@app/input");
const ui = require("@rune/ui");

const OVERLAY_ID = "ext.hold-menu";

function buildSurface(items) {
  const rowH = 32;
  const pad = 8;
  const w = 220;
  const h = pad * 2 + Math.max(1, items.length) * (rowH + 4) + 12;
  const children = [
    ui.box({
      key: "bg",
      pin: { left: 0, top: 0 },
      w,
      h,
      radius: 8,
      fill: "#22252c",
      border: "#444956",
      borderWidth: 1,
    }, []),
    ui.canvas(
      { key: "accent", pin: { left: 0, top: 0 }, w, h: 4 },
      [ui.line(8, 2, w - 8, 2, { width: 2, color: "#60a5fa" })]
    ),
  ];
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    const top = pad + 8 + i * (rowH + 4);
    children.push(
      ui.box(
        {
          key: "item." + item.id,
          pin: { left: pad, top },
          w: w - pad * 2,
          h: rowH,
          radius: 6,
          fill: "#2e323c",
          role: "button",
          label: item.label,
          onPress: () => {
            overlays.close(OVERLAY_ID);
            cmds.run(item.command, item.args || {});
          },
        },
        [ui.text(item.label, { color: "#ebeef4" })]
      )
    );
  }
  return ui.box({ key: "root" }, children);
}

exports.enter = function() {
  input.setContext("holdMenu.enabled", "true");
  slots.contribute({
    slot: "menu.hold",
    id: "camera.reset",
    label: "Reset Camera",
    command: "camera.reset",
    order: 100,
  });
  cmds.register("holdMenu.open", "onOpen");
  cmds.register("holdMenu.close", "onClose");
};

exports.onOpen = function(args) {
  const items = slots.list("menu.hold", { filterWhen: true }) || [];
  const x = args && typeof args.x === "number" ? args.x : 120;
  const y = args && typeof args.y === "number" ? args.y : 120;
  overlays.open(OVERLAY_ID, {
    anchorX: x,
    anchorY: y,
    modal: true,
    blocksInput: true,
    zOrder: 50,
    surface: buildSurface(items),
  });
};

exports.onClose = function() {
  overlays.close(OVERLAY_ID);
};
