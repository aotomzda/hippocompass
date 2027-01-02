// Configurable RootScene node: top-left round hamburger button that morphs into a non-modal panel.
// Uses `@rune/ui`'s reusable `ui.morphPanel` + direct-fold `ui.morphIcon` presets.
// Configured via `scene.nodes` in `config.json`.
const cmds = require("@app/commands");
const overlays = require("@app/overlays");
const slots = require("@app/slots");
const camera = require("@app/camera");
const ink = require("@app/ink");
const history = require("@app/history");
const clipboard = require("@app/clipboard");
const ui = require("@rune/ui");

const OVERLAY_ID = "scene.menu-button";

const DEFAULT_PROPS = {
  overlayId: OVERLAY_ID,
  anchor: "top-left",
  margin: 20,
  size: 40,
  title: "Menu",
  command: "menu.toggle",
  slot: "menu.main",
  panelWidth: 280,
  maxHeight: 560,
  autoCloseNarrow: true,
  autoCloseWidth: 900,
};

const WIDTH_PRESETS = [2, 4, 8];
const COLOR_PRESETS = [
  { id: "auto", label: "Auto", glyph: "A", value: null, fill: "$text", textColor: "$bg" },
  { id: "blue", label: "Blue", glyph: "", value: "#60a5fa", fill: "#60a5fa", textColor: null },
  { id: "red", label: "Red", glyph: "", value: "#ef4444", fill: "#ef4444", textColor: null },
  { id: "green", label: "Green", glyph: "", value: "#22c55e", fill: "#22c55e", textColor: null },
  { id: "amber", label: "Amber", glyph: "", value: "#f59e0b", fill: "#f59e0b", textColor: null },
  { id: "purple", label: "Purple", glyph: "", value: "#a855f7", fill: "#a855f7", textColor: null },
];

let activeCfg = DEFAULT_PROPS;
let isOpen = false;
let restoredOpen = null;
let autoCloseNarrow = DEFAULT_PROPS.autoCloseNarrow;
let restoredAutoCloseNarrow = null;
let restoredPropAutoCloseNarrow = null;
let vpConn = null;
let entered = false;
let statusMsg = "";
let lastZoomLabel = "";
let lastMaxH = 0;
let lastNarrow = false;

function formatZoomLabel(zoom) {
  const z = typeof zoom === "number" && isFinite(zoom) && zoom > 0 ? zoom : 1;
  const pct = z * 100;
  if (pct >= 1) return Math.round(pct) + "%";
  let digits = 1;
  if (pct < 0.0001) digits = 5;
  else if (pct < 0.001) digits = 4;
  else if (pct < 0.01) digits = 3;
  else if (pct < 0.1) digits = 2;
  let s = pct.toFixed(digits);
  if (s.indexOf(".") >= 0) {
    let end = s.length;
    while (end > 0 && s.charAt(end - 1) === "0") end -= 1;
    if (end > 0 && s.charAt(end - 1) === ".") end -= 1;
    s = s.slice(0, end);
  }
  return s + "%";
}

function normalizeProps(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const overlayId = typeof src.overlayId === "string" && src.overlayId.length > 0 ? src.overlayId : DEFAULT_PROPS.overlayId;
  const anchor = typeof src.anchor === "string" ? src.anchor : DEFAULT_PROPS.anchor;
  const margin = typeof src.margin === "number" && isFinite(src.margin) && src.margin >= 0 ? src.margin : DEFAULT_PROPS.margin;
  const size = typeof src.size === "number" && isFinite(src.size) && src.size >= 16 ? src.size : DEFAULT_PROPS.size;
  const title = typeof src.title === "string" && src.title.length > 0 ? src.title : DEFAULT_PROPS.title;
  const command = typeof src.command === "string" && src.command.length > 0 ? src.command : DEFAULT_PROPS.command;
  const slot = typeof src.slot === "string" && src.slot.length > 0 ? src.slot : DEFAULT_PROPS.slot;
  const rawW = typeof src.panelWidth === "number" ? src.panelWidth : src.drawerWidth;
  const panelWidth =
    typeof rawW === "number" && isFinite(rawW) && rawW >= 200
      ? rawW
      : DEFAULT_PROPS.panelWidth;
  const rawMaxH = typeof src.maxHeight === "number" ? src.maxHeight : src.panelHeight;
  const maxHeight =
    typeof rawMaxH === "number" && isFinite(rawMaxH) && rawMaxH >= 240
      ? rawMaxH
      : DEFAULT_PROPS.maxHeight;
  const autoCloseNarrow =
    typeof src.autoCloseNarrow === "boolean"
      ? src.autoCloseNarrow
      : DEFAULT_PROPS.autoCloseNarrow;
  const autoCloseWidth =
    typeof src.autoCloseWidth === "number" && isFinite(src.autoCloseWidth) && src.autoCloseWidth > 0
      ? src.autoCloseWidth
      : DEFAULT_PROPS.autoCloseWidth;
  return {
    overlayId,
    anchor,
    margin,
    size,
    title,
    command,
    slot,
    panelWidth,
    maxHeight,
    autoCloseNarrow,
    autoCloseWidth,
  };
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

function formatCameraScale(cam) {
  if (cam && typeof cam.depthExp === "number" && cam.depthExp !== 0 && typeof cam.scaleLabel === "string" && cam.scaleLabel.length > 0) {
    return cam.scaleLabel;
  }
  return formatZoomLabel(cam && typeof cam.zoom === "number" ? cam.zoom : 1);
}

function buildMenuBody(cfg, cam) {
  const vw = typeof cam.viewportWidth === "number" && isFinite(cam.viewportWidth) ? cam.viewportWidth : 960;
  const vh = typeof cam.viewportHeight === "number" && isFinite(cam.viewportHeight) ? cam.viewportHeight : 640;
  const zoomLabel = formatCameraScale(cam);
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
        const ok = cmds.run("workspace.save");
        statusMsg = ok ? "Workspace saved" : "Could not save workspace";
        renderOverlay();
      },
    })
  );

  // View
  children.push(
    ui.divider({ key: "menu.div.view", orientation: "horizontal" }),
    ui.row(
      { key: "menu.view.hdr", w: "fill", align: "center", justify: "between" },
      [
        ui.text("View", { color: "$muted", size: 12, face: "semibold" }),
        ui.badge({ key: "menu.zoom.badge", label: zoomLabel, tone: "neutral" }),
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
            renderOverlay();
          },
        }),
        ui.kitButton({
          key: "menu.zoom.reset",
          label: "Reset",
          kind: "secondary",
          size: "sm",
          onPress: () => {
            camera.reset();
            renderOverlay();
          },
        }),
        ui.kitButton({
          key: "menu.zoom.in",
          label: "Zoom In",
          kind: "secondary",
          size: "sm",
          onPress: () => {
            camera.zoomAt(vw * 0.5, vh * 0.5, 1.25);
            renderOverlay();
          },
        }),
      ]
    ),
    ui.switch({
      key: "menu.view.autoClose",
      label: "Auto-close (<" + Math.round(cfg.autoCloseWidth) + "px)",
      compact: true,
      checked: Boolean(autoCloseNarrow),
      onChange: () => {
        autoCloseNarrow = !autoCloseNarrow;
        renderOverlay();
      },
    })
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
            renderOverlay();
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
            renderOverlay();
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
    const swatchKids = preset.glyph.length > 0
      ? [ui.text(preset.glyph, { color: preset.textColor, size: 11 })]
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
            renderOverlay();
          },
        },
        swatchKids
      )
    );
  }

  children.push(
    ui.divider({ key: "menu.div.ink", orientation: "horizontal" }),
    ui.row(
      { key: "menu.ink.hdr", w: "fill", align: "center", justify: "between" },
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
      w: cfg.panelWidth - 40,
      onChange: (ix) => {
        if (typeof ix === "number" && ix >= 0 && ix < WIDTH_PRESETS.length) {
          ink.setStyle({ width: WIDTH_PRESETS[ix] });
          renderOverlay();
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
        renderOverlay();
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
        renderOverlay();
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
        renderOverlay();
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
            setOpen(false);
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
        setOpen(false);
        cmds.run("help.toggle");
      },
    })
  );

  return children;
}

function renderOverlay() {
  const cam = camera.get() || {};
  const vw = typeof cam.viewportWidth === "number" && isFinite(cam.viewportWidth) ? cam.viewportWidth : 960;
  const vh = typeof cam.viewportHeight === "number" && isFinite(cam.viewportHeight) ? cam.viewportHeight : 640;
  const maxH = Math.max(240, Math.min(activeCfg.maxHeight, Math.round(vh - activeCfg.margin * 2)));
  const isNarrow = vw < activeCfg.autoCloseWidth;
  lastZoomLabel = formatCameraScale(cam);
  lastMaxH = maxH;
  lastNarrow = isNarrow;
  const surface = ui.morphPanel(
    {
      key: "menu",
      open: isOpen,
      anchor: activeCfg.anchor,
      margin: activeCfg.margin,
      size: activeCfg.size,
      panelWidth: activeCfg.panelWidth,
      maxHeight: maxH,
      title: activeCfg.title,
      onToggle: () => {
        cmds.run(activeCfg.command);
      },
    },
    isOpen ? buildMenuBody(activeCfg, cam) : []
  );
  const overlayOpts = {
    anchorX: 0,
    anchorY: 0,
    modal: false,
    blocksInput: false,
    zOrder: 40,
    surface,
  };
  if (isOpen && autoCloseNarrow && isNarrow) {
    overlayOpts.onOutsidePress = () => {
      if (isOpen) setOpen(false);
    };
  }
  overlays.open(activeCfg.overlayId, overlayOpts);
}

function setOpen(next) {
  isOpen = Boolean(next);
  if (isOpen) statusMsg = "";
  renderOverlay();
}

exports.enter = function (props) {
  activeCfg = normalizeProps(props);
  isOpen = restoredOpen !== null ? restoredOpen : false;
  restoredOpen = null;
  autoCloseNarrow =
    restoredAutoCloseNarrow !== null && restoredPropAutoCloseNarrow === activeCfg.autoCloseNarrow
      ? restoredAutoCloseNarrow
      : activeCfg.autoCloseNarrow;
  restoredAutoCloseNarrow = null;
  restoredPropAutoCloseNarrow = null;
  entered = true;
  statusMsg = "";
  cmds.register(activeCfg.command, "onMenuToggle", { fallback: true });
  history.onChange("onHistoryChange");
  if (camera.viewportChanged && typeof camera.viewportChanged.Connect === "function") {
    vpConn = camera.viewportChanged.Connect((info) => {
      if (!isOpen) return;
      const nextZoom = formatCameraScale(info);
      const vw = info && typeof info.viewportWidth === "number" && isFinite(info.viewportWidth) ? info.viewportWidth : 960;
      const vh = info && typeof info.viewportHeight === "number" && isFinite(info.viewportHeight) ? info.viewportHeight : 640;
      const nextMaxH = Math.max(240, Math.min(activeCfg.maxHeight, Math.round(vh - activeCfg.margin * 2)));
      const nextNarrow = vw < activeCfg.autoCloseWidth;
      if (nextZoom !== lastZoomLabel || nextMaxH !== lastMaxH || nextNarrow !== lastNarrow) {
        renderOverlay();
      }
    });
  }
  renderOverlay();
};

exports.onHistoryChange = function () {
  if (isOpen) renderOverlay();
};

exports.onMenuToggle = function () {
  setOpen(!isOpen);
};

exports.saveHotState = function () {
  return { open: isOpen, autoCloseNarrow, propAutoCloseNarrow: activeCfg.autoCloseNarrow };
};

exports.loadHotState = function (state) {
  if (!state || typeof state !== "object") return;
  let dirty = false;
  if (typeof state.open === "boolean") {
    if (entered) {
      isOpen = state.open;
      dirty = true;
    } else {
      restoredOpen = state.open;
    }
  }
  if (typeof state.autoCloseNarrow === "boolean") {
    if (entered) {
      autoCloseNarrow = state.autoCloseNarrow;
      dirty = true;
    } else {
      restoredAutoCloseNarrow = state.autoCloseNarrow;
      restoredPropAutoCloseNarrow =
        typeof state.propAutoCloseNarrow === "boolean" ? state.propAutoCloseNarrow : null;
    }
  }
  if (dirty) renderOverlay();
};

exports.exit = function () {
  if (vpConn && typeof vpConn.Disconnect === "function") vpConn.Disconnect();
  vpConn = null;
  overlays.close(activeCfg.overlayId);
};
