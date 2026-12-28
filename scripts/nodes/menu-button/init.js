// Configurable RootScene node: viewport-anchored round hamburger menu button + slide-out drawer.
// Configured via `scene.nodes` in `config.json`.
const cmds = require("@app/commands");
const overlays = require("@app/overlays");
const slots = require("@app/slots");
const camera = require("@app/camera");
const ink = require("@app/ink");
const history = require("@app/history");
const clipboard = require("@app/clipboard");
const ui = require("@rune/ui");

const BUTTON_OVERLAY_ID = "scene.menu-button";
const PANEL_OVERLAY_ID = "scene.menu-panel";

const DEFAULT_PROPS = {
  anchor: "top-left",
  margin: 20,
  size: 40,
  title: "Menu",
  command: "menu.toggle",
  slot: "menu.main",
  drawerWidth: 280,
};

const WIDTH_PRESETS = [2, 4, 8];
const COLOR_PRESETS = [
  { id: "auto", label: "A", value: null, fill: "$text", textColor: "$bg" },
  { id: "blue", label: "", value: "#60a5fa", fill: "#60a5fa", textColor: null },
  { id: "red", label: "", value: "#ef4444", fill: "#ef4444", textColor: null },
  { id: "green", label: "", value: "#22c55e", fill: "#22c55e", textColor: null },
  { id: "amber", label: "", value: "#f59e0b", fill: "#f59e0b", textColor: null },
  { id: "purple", label: "", value: "#a855f7", fill: "#a855f7", textColor: null },
];

let activeCfg = DEFAULT_PROPS;
let statusMsg = "";

function resolveAnchor(anchor) {
  switch (anchor) {
    case "top-left":
      return { align: "start", justify: "start" };
    case "top-right":
      return { align: "end", justify: "start" };
    case "bottom-left":
      return { align: "start", justify: "end" };
    case "bottom-right":
    default:
      return { align: "end", justify: "end" };
  }
}

function resolveDrawerEdge(anchor) {
  return anchor === "top-right" || anchor === "bottom-right" ? "right" : "left";
}

function normalizeProps(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const anchor = typeof src.anchor === "string" ? src.anchor : DEFAULT_PROPS.anchor;
  const margin = typeof src.margin === "number" && isFinite(src.margin) && src.margin >= 0 ? src.margin : DEFAULT_PROPS.margin;
  const size = typeof src.size === "number" && isFinite(src.size) && src.size >= 16 ? src.size : DEFAULT_PROPS.size;
  const title = typeof src.title === "string" && src.title.length > 0 ? src.title : DEFAULT_PROPS.title;
  const command = typeof src.command === "string" && src.command.length > 0 ? src.command : DEFAULT_PROPS.command;
  const slot = typeof src.slot === "string" && src.slot.length > 0 ? src.slot : DEFAULT_PROPS.slot;
  const drawerWidth =
    typeof src.drawerWidth === "number" && isFinite(src.drawerWidth) && src.drawerWidth >= 200
      ? src.drawerWidth
      : DEFAULT_PROPS.drawerWidth;
  return { anchor, margin, size, title, command, slot, drawerWidth };
}

function isPanelOpen() {
  const list = overlays.list();
  if (!Array.isArray(list)) return false;
  for (let i = 0; i < list.length; i += 1) {
    if (list[i] && list[i].id === PANEL_OVERLAY_ID) return true;
  }
  return false;
}

function closestWidthIndex(width) {
  const w = typeof width === "number" && isFinite(width) ? width : WIDTH_PRESETS[1];
  let bestIdx = 0;
  let bestDist = Math.abs(w - WIDTH_PRESETS[0]);
  for (let i = 1; i < WIDTH_PRESETS.length; i += 1) {
    const d = Math.abs(w - WIDTH_PRESETS[i]);
    if (d < bestDist) {
      bestDist = d;
      bestIdx = i;
    }
  }
  return bestIdx;
}

function byteToHex(n) {
  const v = Math.max(0, Math.min(255, Math.round(n)));
  const s = v.toString(16);
  return s.length < 2 ? "0" + s : s;
}

function linearToSrgbByte(c) {
  if (typeof c !== "number" || !isFinite(c)) return 0;
  const clamped = Math.max(0, Math.min(1, c));
  const s =
    clamped <= 0.0031308
      ? clamped * 12.92
      : 1.055 * Math.pow(clamped, 1 / 2.4) - 0.055;
  return Math.max(0, Math.min(255, Math.round(s * 255)));
}

function colorMatchesPreset(style, preset) {
  if (!style || !style.customColor) return preset.value === null;
  if (preset.value === null || !style.color) return false;
  const hex =
    "#" +
    byteToHex(linearToSrgbByte(style.color.r)) +
    byteToHex(linearToSrgbByte(style.color.g)) +
    byteToHex(linearToSrgbByte(style.color.b));
  return hex.toLowerCase() === preset.value.toLowerCase();
}

function buildButtonSurface(cfg) {
  const pos = resolveAnchor(cfg.anchor);
  const sz = cfg.size;
  const barW = Math.max(12, Math.round(sz * 0.4));
  const barH = 2;
  const bars = [];
  for (let i = 0; i < 3; i += 1) {
    bars.push(
      ui.box(
        {
          key: "menu.bar." + i,
          w: barW,
          h: barH,
          radius: 1,
          fill: "$text",
          mouseFilter: "ignore",
        },
        []
      )
    );
  }
  return ui.col(
    {
      key: "menu.anchor",
      w: "fill",
      h: "fill",
      align: pos.align,
      justify: pos.justify,
      pad: cfg.margin,
    },
    [
      ui.stack(
        {
          key: "menu.btn.wrap",
          w: sz,
          h: sz,
        },
        [
          ui.box(
            {
              key: "menu.btn",
              w: sz,
              h: sz,
              radius: sz / 2,
              fill: "$surface.overlay",
              hoverBg: "$surface.selected",
              pressedBg: "$surface.raised",
              border: "$border",
              borderWidth: 1,
              role: "button",
              label: "",
              onPress: () => {
                cmds.run(cfg.command);
              },
            },
            []
          ),
          ui.col(
            {
              key: "menu.icon",
              w: sz,
              h: sz,
              gap: 4,
              align: "center",
              justify: "center",
              mouseFilter: "ignore",
            },
            bars
          ),
        ]
      ),
    ]
  );
}

function buildMenuPanel(cfg) {
  const cam = camera.get() || {};
  const zoom = typeof cam.zoom === "number" && isFinite(cam.zoom) ? cam.zoom : 1;
  const vw = typeof cam.viewportWidth === "number" && isFinite(cam.viewportWidth) ? cam.viewportWidth : 960;
  const vh = typeof cam.viewportHeight === "number" && isFinite(cam.viewportHeight) ? cam.viewportHeight : 640;
  const zoomPct = Math.round(zoom * 100);
  const canUndo = Boolean(history.canUndo());
  const canRedo = Boolean(history.canRedo());
  const style = ink.getStyle() || {};
  const rawCount = ink.count();
  const strokeCount = typeof rawCount === "number" && isFinite(rawCount) ? rawCount : 0;
  const sizeIdx = closestWidthIndex(style.width);
  const slotItems = slots.list(cfg.slot, { filterWhen: true }) || [];

  const children = [];

  if (statusMsg.length > 0) {
    children.push(
      ui.text(statusMsg, {
        key: "menu.status",
        color: "$ok",
        size: 12,
      })
    );
  }

  // Workspace
  children.push(
    ui.text("Workspace", { key: "menu.ws.hdr", color: "$muted", size: 12, face: "semibold" }),
    ui.kitButton({
      key: "menu.save",
      label: "Save Workspace",
      kind: "primary",
      size: "sm",
      fill: true,
      onPress: () => {
        cmds.run("workspace.save");
        statusMsg = "Workspace saved";
        refreshPanel();
      },
    })
  );

  // View
  children.push(
    ui.divider({ key: "menu.div.view", orientation: "horizontal" }),
    ui.row(
      { key: "menu.view.hdr", w: "fill", align: "center", justify: "space-between" },
      [
        ui.text("View", { color: "$muted", size: 12, face: "semibold" }),
        ui.badge({ key: "menu.zoom.badge", label: zoomPct + "%", tone: "neutral" }),
      ]
    ),
    ui.row(
      { key: "menu.view.row", w: "fill", gap: 6, align: "center" },
      [
        ui.kitButton({
          key: "menu.zoom.out",
          label: "Zoom Out",
          kind: "secondary",
          size: "sm",
          onPress: () => {
            camera.zoomAt(vw * 0.5, vh * 0.5, 0.8);
            refreshPanel();
          },
        }),
        ui.kitButton({
          key: "menu.zoom.reset",
          label: "Reset",
          kind: "secondary",
          size: "sm",
          onPress: () => {
            camera.reset();
            refreshPanel();
          },
        }),
        ui.kitButton({
          key: "menu.zoom.in",
          label: "Zoom In",
          kind: "secondary",
          size: "sm",
          onPress: () => {
            camera.zoomAt(vw * 0.5, vh * 0.5, 1.25);
            refreshPanel();
          },
        }),
      ]
    )
  );

  // History
  children.push(
    ui.divider({ key: "menu.div.history", orientation: "horizontal" }),
    ui.text("History", { key: "menu.history.hdr", color: "$muted", size: 12, face: "semibold" }),
    ui.row(
      { key: "menu.history.row", w: "fill", gap: 6, align: "center" },
      [
        ui.kitButton({
          key: "menu.undo",
          label: "Undo",
          kind: "secondary",
          size: "sm",
          disabled: !canUndo,
          onPress: () => {
            history.undo();
            refreshPanel();
          },
        }),
        ui.kitButton({
          key: "menu.redo",
          label: "Redo",
          kind: "secondary",
          size: "sm",
          disabled: !canRedo,
          onPress: () => {
            history.redo();
            refreshPanel();
          },
        }),
      ]
    )
  );

  // Ink
  const swatches = [];
  for (let i = 0; i < COLOR_PRESETS.length; i += 1) {
    const preset = COLOR_PRESETS[i];
    const selected = colorMatchesPreset(style, preset);
    const swatchKids = preset.label.length > 0
      ? [ui.text(preset.label, { color: preset.textColor, size: 11 })]
      : [];
    swatches.push(
      ui.box(
        {
          key: "menu.ink.color." + preset.id,
          w: 24,
          h: 24,
          radius: 12,
          fill: preset.fill,
          border: selected ? "$accent" : "$border",
          borderWidth: selected ? 2 : 1,
          role: "button",
          label: preset.label,
          onPress: () => {
            ink.setStyle({ color: preset.value });
            refreshPanel();
          },
        },
        swatchKids
      )
    );
  }

  children.push(
    ui.divider({ key: "menu.div.ink", orientation: "horizontal" }),
    ui.row(
      { key: "menu.ink.hdr", w: "fill", align: "center", justify: "space-between" },
      [
        ui.text("Ink", { color: "$muted", size: 12, face: "semibold" }),
        ui.badge({
          key: "menu.ink.count",
          label: strokeCount === 1 ? "1 stroke" : strokeCount + " strokes",
          tone: "neutral",
        }),
      ]
    ),
    ui.segments({
      key: "menu.ink.size",
      options: ["Fine", "Medium", "Bold"],
      selected: sizeIdx,
      w: cfg.drawerWidth - 48,
      onChange: (ix) => {
        if (typeof ix === "number" && ix >= 0 && ix < WIDTH_PRESETS.length) {
          ink.setStyle({ width: WIDTH_PRESETS[ix] });
          refreshPanel();
        }
      },
    }),
    ui.row(
      { key: "menu.ink.colors", w: "fill", gap: 6, align: "center" },
      swatches
    ),
    ui.switch({
      key: "menu.ink.widthMode",
      label: "Screen-Relative Pen",
      compact: true,
      checked: Boolean(style && style.screenRelative),
      onChange: () => {
        const cur = ink.getStyle();
        const next = cur && cur.screenRelative ? "world" : "screen";
        ink.setStyle({ widthMode: next });
        refreshPanel();
      },
    }),
    ui.kitButton({
      key: "menu.ink.exportSvg",
      label: "Copy Ink as SVG",
      kind: "secondary",
      size: "sm",
      fill: true,
      disabled: strokeCount === 0,
      onPress: () => {
        const svg = ink.exportSvg(16);
        if (typeof svg === "string" && svg.length > 0 && clipboard.writeText(svg)) {
          statusMsg = "Copied SVG to clipboard";
        } else {
          statusMsg = "Could not copy SVG";
        }
        refreshPanel();
      },
    }),
    ui.kitButton({
      key: "menu.ink.clear",
      label: "Clear Ink",
      kind: "danger",
      size: "sm",
      fill: true,
      disabled: strokeCount === 0,
      onPress: () => {
        ink.clear();
        statusMsg = "Ink cleared (Undo to restore)";
        refreshPanel();
      },
    })
  );

  // Extensions (slot contributions)
  if (Array.isArray(slotItems) && slotItems.length > 0) {
    children.push(
      ui.divider({ key: "menu.div.slot", orientation: "horizontal" }),
      ui.text("Extensions", { key: "menu.slot.hdr", color: "$muted", size: 12, face: "semibold" })
    );
    for (let i = 0; i < slotItems.length; i += 1) {
      const item = slotItems[i];
      if (!item || typeof item.command !== "string") continue;
      children.push(
        ui.kitButton({
          key: "menu.slot." + item.id,
          label: typeof item.label === "string" ? item.label : item.command,
          kind: "ghost",
          size: "sm",
          fill: true,
          onPress: () => {
            closeMenu();
            cmds.run(item.command, item.args || {});
          },
        })
      );
    }
  }

  // Footer
  children.push(
    ui.divider({ key: "menu.div.footer", orientation: "horizontal" }),
    ui.kitButton({
      key: "menu.help",
      label: "Help",
      kind: "ghost",
      size: "sm",
      fill: true,
      onPress: () => {
        closeMenu();
        cmds.run("help.toggle");
      },
    })
  );

  return ui.drawer(
    {
      key: "menu.drawer",
      open: true,
      title: cfg.title,
      edge: resolveDrawerEdge(cfg.anchor),
      w: cfg.drawerWidth,
      dismissOnScrim: true,
      dismissOnEscape: true,
      onClose: closeMenu,
    },
    [
      ui.scroll(
        {
          key: "menu.scroll",
          w: "fill",
          h: "fill",
          gap: 10,
        },
        children
      ),
    ]
  );
}

function refreshPanel() {
  overlays.open(PANEL_OVERLAY_ID, {
    anchorX: 0,
    anchorY: 0,
    modal: true,
    blocksInput: true,
    zOrder: 50,
    surface: buildMenuPanel(activeCfg),
  });
}

function openMenu() {
  statusMsg = "";
  refreshPanel();
}

function closeMenu() {
  overlays.close(PANEL_OVERLAY_ID);
}

exports.enter = function (props) {
  const cfg = normalizeProps(props);
  activeCfg = cfg;
  statusMsg = "";
  cmds.register(cfg.command, "onMenuToggle", { fallback: true });
  closeMenu();
  overlays.open(BUTTON_OVERLAY_ID, {
    anchorX: 0,
    anchorY: 0,
    modal: false,
    blocksInput: false,
    zOrder: 40,
    surface: buildButtonSurface(cfg),
  });
};

exports.onMenuToggle = function () {
  if (isPanelOpen()) {
    closeMenu();
  } else {
    openMenu();
  }
};

exports.exit = function () {
  closeMenu();
  overlays.close(BUTTON_OVERLAY_ID);
};
