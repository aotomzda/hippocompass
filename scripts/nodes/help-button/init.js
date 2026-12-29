// Configurable RootScene node: viewport-anchored round help button.
// Configured via `scene.nodes` in `config.json`.
const cmds = require("@app/commands");
const overlays = require("@app/overlays");
const ui = require("@rune/ui");

const OVERLAY_ID = "scene.help-button";

const DEFAULT_PROPS = {
  overlayId: OVERLAY_ID,
  anchor: "bottom-right",
  margin: 20,
  size: 40,
  label: "?",
  command: "help.toggle",
};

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

function buildSurface(cfg) {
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
          fill: "$surface.overlay",
          hoverBg: "$surface.selected",
          pressedBg: "$surface.raised",
          border: "$border",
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
            color: "$text",
            size: glyphSize,
          }),
        ]
      ),
    ]
  );
}

exports.enter = function (props) {
  const cfg = normalizeProps(props);
  // Registers a default fallback stub superseded by any extension/node owning this command.
  cmds.register(cfg.command, "onHelpToggle", { fallback: true });
  overlays.open(cfg.overlayId, {
    anchorX: 0,
    anchorY: 0,
    modal: false,
    blocksInput: false,
    zOrder: 40,
    surface: buildSurface(cfg),
  });
};

exports.onHelpToggle = function () {
  console.log("help.toggle triggered");
};
