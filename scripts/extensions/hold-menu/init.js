// Reference opt-in PsychoScript extension: slot-driven screen-space hold menu.
// Mount via `--extensions scripts/extensions`.
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const input = require("@app/input");
const camera = require("@app/camera");
const ui = require("@rune/ui");

const OVERLAY_ID = "ext.hold-menu";

function buildSurface(items, openCtx) {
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
  if (items.length === 0) {
    children.push(
      ui.text("No actions available", {
        key: "empty",
        pin: { left: pad + 4, top: pad + 14 },
        color: "#94a3b8",
        size: 12,
      })
    );
  }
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
            const base = item.args && typeof item.args === "object" ? item.args : {};
            const merged = Object.assign({}, base, openCtx);
            cmds.run(item.command, merged);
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
  const rawX = args && typeof args.x === "number" && isFinite(args.x) ? args.x : 120;
  const rawY = args && typeof args.y === "number" && isFinite(args.y) ? args.y : 120;
  const cam = camera.get() || {};
  const vw = typeof cam.viewportWidth === "number" && isFinite(cam.viewportWidth) && cam.viewportWidth > 0 ? cam.viewportWidth : 960;
  const vh = typeof cam.viewportHeight === "number" && isFinite(cam.viewportHeight) && cam.viewportHeight > 0 ? cam.viewportHeight : 640;
  const w = 220;
  const h = 8 * 2 + Math.max(1, items.length) * (32 + 4) + 12;
  const x = Math.max(8, Math.min(vw - w - 8, rawX));
  const y = Math.max(8, Math.min(vh - h - 8, rawY));
  const openCtx = { x: rawX, y: rawY };
  if (args && typeof args.worldX === "number" && isFinite(args.worldX)) openCtx.worldX = args.worldX;
  if (args && typeof args.worldY === "number" && isFinite(args.worldY)) openCtx.worldY = args.worldY;
  overlays.open(OVERLAY_ID, {
    anchorX: x,
    anchorY: y,
    modal: true,
    blocksInput: true,
    zOrder: 50,
    surface: buildSurface(items, openCtx),
  });
};

exports.onClose = function() {
  overlays.close(OVERLAY_ID);
};
