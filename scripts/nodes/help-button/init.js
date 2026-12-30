// Configurable RootScene node: viewport-anchored round help button + concise Quick Help card.
// Configured via `scene.nodes` in `config.json`.
const camera = require("@app/camera");
const cmds = require("@app/commands");
const overlays = require("@app/overlays");
const ui = require("@rune/ui");

const OVERLAY_ID = "scene.help-button";
const PANEL_W = 296;
const PANEL_H = 396;

const DEFAULT_PROPS = {
  overlayId: OVERLAY_ID,
  anchor: "bottom-right",
  margin: 20,
  size: 40,
  label: "?",
  command: "help.toggle",
};

const SECTIONS = [
  {
    title: "CANVAS",
    rows: [
      { key: "Wheel", desc: "Zoom at cursor" },
      { key: "Middle Drag", desc: "Pan canvas" },
      { key: "Hold Left", desc: "Quick menu" },
      { key: "Ctrl+Z / Shift+Z", desc: "Undo / Redo" },
      { key: "Delete", desc: "Remove selected" },
    ],
  },
  {
    title: "DRAWING",
    rows: [
      { key: "Sel", desc: "Move or marquee" },
      { key: "Pen / Erase", desc: "Freehand ink" },
      { key: "Shapes", desc: "Rect, Panel, Arrow…" },
      { key: "Region", desc: "Select area for AI" },
    ],
  },
  {
    title: "AGENT STUDIO",
    rows: [
      { key: "Build", desc: "Sketch → live app" },
      { key: "Beam / Iceman", desc: "Free Go models" },
      { key: "Sketches", desc: "Restore wireframes" },
    ],
  },
];

let cfg = Object.assign({}, DEFAULT_PROPS);
let panelOpen = false;
let entered = false;
let restoredOpen = null;
let vpConn = null;

function panelOverlayId() {
  return cfg.overlayId + ".panel";
}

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

function normalizeProps(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const overlayId = typeof src.overlayId === "string" && src.overlayId.length > 0 ? src.overlayId : DEFAULT_PROPS.overlayId;
  const anchor = typeof src.anchor === "string" ? src.anchor : DEFAULT_PROPS.anchor;
  const margin = typeof src.margin === "number" && isFinite(src.margin) && src.margin >= 0 ? src.margin : DEFAULT_PROPS.margin;
  const size = typeof src.size === "number" && isFinite(src.size) && src.size >= 16 ? src.size : DEFAULT_PROPS.size;
  const label = typeof src.label === "string" && src.label.length > 0 ? src.label : DEFAULT_PROPS.label;
  const command = typeof src.command === "string" && src.command.length > 0 ? src.command : DEFAULT_PROPS.command;
  return { overlayId, anchor, margin, size, label, command };
}

function viewportSize() {
  const cam = camera.get();
  if (cam && typeof cam.viewportWidth === "number" && cam.viewportWidth > 0) {
    return {
      w: cam.viewportWidth,
      h: typeof cam.viewportHeight === "number" && cam.viewportHeight > 0 ? cam.viewportHeight : 640,
    };
  }
  return { w: 960, h: 640 };
}

function buildButtonSurface() {
  const pos = resolveAnchor(cfg.anchor);
  const sz = cfg.size;
  const glyphSize = Math.max(14, Math.round(sz * 0.45));
  return ui.col(
    {
      key: "help.anchor",
      w: "fill",
      h: "fill",
      align: pos.align,
      justify: pos.justify,
      pad: cfg.margin,
    },
    [
      ui.box(
        {
          key: "help.btn",
          w: sz,
          h: sz,
          radius: sz / 2,
          fill: panelOpen ? "#1e3a8a" : "$surface.overlay",
          hoverBg: panelOpen ? "#1d4ed8" : "$surface.selected",
          pressedBg: "$surface.raised",
          border: panelOpen ? "#60a5fa" : "$border",
          borderWidth: 1,
          role: "button",
          label: cfg.label,
          onPress: () => {
            cmds.run(cfg.command);
          },
        },
        [
          ui.text(cfg.label, {
            key: "help.glyph",
            color: panelOpen ? "#dbeafe" : "$text",
            size: glyphSize,
          }),
        ]
      ),
    ]
  );
}

function buildPanelSurface() {
  const vp = viewportSize();
  const isLeft = cfg.anchor === "top-left" || cfg.anchor === "bottom-left";
  const isTop = cfg.anchor === "top-left" || cfg.anchor === "top-right";
  const rawLeft = isLeft ? cfg.margin : vp.w - PANEL_W - cfg.margin;
  const rawTop = isTop ? cfg.margin + cfg.size + 10 : vp.h - PANEL_H - cfg.margin - cfg.size - 10;
  const left = Math.max(12, Math.min(vp.w - PANEL_W - 12, Math.round(rawLeft)));
  const top = Math.max(12, Math.min(vp.h - PANEL_H - 12, Math.round(rawTop)));

  const children = [
    ui.row({ key: "help.hdr", w: "fill", align: "center", justify: "between" }, [
      ui.text("Quick Help", { color: "$text", size: 13, face: "semibold" }),
      ui.box(
        {
          key: "help.close",
          role: "button",
          label: "×",
          w: 26,
          h: 24,
          radius: 6,
          fill: "transparent",
          hoverBg: "$surface.hover",
          pressedBg: "$surface.selected",
          onPress: () => {
            panelOpen = false;
            syncOverlays();
          },
        },
        [ui.text("×", { color: "$muted", size: 12, face: "medium" })]
      ),
    ]),
  ];

  for (let s = 0; s < SECTIONS.length; s += 1) {
    const sec = SECTIONS[s];
    children.push(ui.box({ key: "help.div." + s, w: "fill", h: 1, fill: "$border" }, []));
    const secRows = [ui.text(sec.title, { color: "$muted", size: 9, face: "semibold" })];
    for (let r = 0; r < sec.rows.length; r += 1) {
      const item = sec.rows[r];
      secRows.push(
        ui.row({ key: "help.r." + s + "." + r, w: "fill", gap: 8, align: "center", justify: "between" }, [
          ui.row(
            {
              padX: 6,
              padY: 2,
              radius: 5,
              fill: "$surface.raised",
              border: "$border",
              borderWidth: 1,
              align: "center",
            },
            [ui.text(item.key, { color: "#93c5fd", size: 10, face: "mono" })]
          ),
          ui.text(item.desc, { color: "$text", size: 10 }),
        ])
      );
    }
    children.push(ui.col({ key: "help.sec." + s, w: "fill", gap: 4 }, secRows));
  }

  return ui.col(
    {
      key: "help.panel",
      pin: { left, top },
      w: PANEL_W,
      h: "hug",
      pad: 14,
      gap: 8,
      radius: 12,
      fill: "$surface.overlay",
      border: "$border",
      borderWidth: 1,
      mouseFilter: "stop",
      shadow: { blur: 16, dy: 5, alpha: 0.36 },
    },
    children
  );
}

function syncOverlays() {
  overlays.open(cfg.overlayId, {
    anchorX: 0,
    anchorY: 0,
    modal: false,
    blocksInput: false,
    zOrder: 40,
    surface: buildButtonSurface(),
  });
  if (panelOpen) {
    overlays.open(panelOverlayId(), {
      anchorX: 0,
      anchorY: 0,
      modal: false,
      blocksInput: false,
      zOrder: 45,
      surface: buildPanelSurface(),
    });
  } else {
    overlays.close(panelOverlayId());
  }
}

exports.enter = function (props) {
  cfg = normalizeProps(props);
  panelOpen = restoredOpen !== null ? restoredOpen : false;
  restoredOpen = null;
  entered = true;
  cmds.register(cfg.command, "onHelpToggle", { fallback: true });
  if (camera.viewportChanged && typeof camera.viewportChanged.Connect === "function") {
    vpConn = camera.viewportChanged.Connect(() => {
      if (panelOpen) syncOverlays();
    });
  }
  syncOverlays();
};

exports.exit = function () {
  if (vpConn && typeof vpConn.Disconnect === "function") vpConn.Disconnect();
  vpConn = null;
  overlays.close(panelOverlayId());
  overlays.close(cfg.overlayId);
};

exports.saveHotState = function () {
  return { open: panelOpen };
};

exports.loadHotState = function (saved) {
  if (saved && typeof saved.open === "boolean") {
    if (entered) {
      panelOpen = saved.open;
      syncOverlays();
    } else {
      restoredOpen = saved.open;
    }
  }
};

exports.onHelpToggle = function () {
  panelOpen = !panelOpen;
  syncOverlays();
};
