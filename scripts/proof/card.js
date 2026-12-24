// Card scene-root node script (one host-managed node VM per card Element).
// enter() attaches the plain child Elements under the card root; render/renderSpinner/
// renderPress/renderLabel are resolved on this node VM (nearest scripted ancestor). Presses
// update this card's label through node-scoped @app/nodes.setElement and mirror the count into
// the root props for content hot state and config sync; the other card's VM is untouched.
const ui = require("@rune/ui");
const nodes = require("@app/nodes");

let rootId = null;
let spinnerId = null;
let pressId = null;
let labelId = null;
let count = 0;
let meta = {
  slot: "original",
  prefix: "proof.",
  offsetY: 0,
  label: "Hippocompass",
  accent: "#4ade80",
  spinSeconds: 4,
};

function cardGroups() {
  return ["proof-cards", meta.slot === "original" ? "proof-original" : "proof-copy"];
}

function propsObject(snapshot) {
  if (!snapshot || !snapshot.state) return null;
  const props = snapshot.state.props;
  if (props && typeof props === "object") return props;
  return {};
}

function sanitizeCount(value) {
  if (typeof value === "number" && isFinite(value) && value >= 0) {
    return Math.floor(value);
  }
  return 0;
}

function enter() {
  const root = nodes.root();
  if (!root || root.kind !== "element") return;
  rootId = root.id;
  const props = propsObject(root) || {};
  meta = {
    slot: typeof props.slot === "string" ? props.slot : meta.slot,
    prefix: typeof props.prefix === "string" ? props.prefix : meta.prefix,
    offsetY: typeof props.offsetY === "number" && isFinite(props.offsetY) ? props.offsetY : meta.offsetY,
    label: typeof props.label === "string" ? props.label : meta.label,
    accent: typeof props.accent === "string" ? props.accent : meta.accent,
    spinSeconds: typeof props.spinSeconds === "number" && isFinite(props.spinSeconds)
      ? props.spinSeconds
      : meta.spinSeconds,
  };
  count = sanitizeCount(props.initialPresses);
  spinnerId = nodes.attachElement(
    rootId,
    "renderSpinner",
    {
      key: meta.prefix + "spinner",
      accent: meta.accent,
      spinSeconds: meta.spinSeconds,
      offsetY: meta.offsetY,
    },
    {
      bounds: { x: -132, y: meta.offsetY + 10, width: 56, height: 56 },
      groups: cardGroups(),
    },
  );
  pressId = nodes.attachElement(
    rootId,
    "renderPress",
    {
      key: meta.prefix + "press",
      accent: meta.accent,
      offsetY: meta.offsetY,
      slot: meta.slot,
    },
    {
      bounds: { x: -48, y: meta.offsetY + 10, width: 140, height: 56 },
      groups: cardGroups(),
    },
  );
  labelId = nodes.attachElement(
    rootId,
    "renderLabel",
    {
      key: meta.prefix + "label",
      label: meta.label,
      presses: count,
      offsetY: meta.offsetY,
    },
    {
      bounds: { x: -132, y: meta.offsetY - 30, width: 280, height: 24 },
      groups: cardGroups(),
    },
  );
}

function ready() {}

function exit() {}

function render(view, props) {
  return ui.box({ w: 1, h: 1 }, [
    ui.box({ key: props.prefix + "world", w: 1, h: 1 }, [
      ui.box({
        key: props.prefix + "card",
        pin: { left: -170, top: props.offsetY - 48 },
        w: 340,
        h: 132,
        radius: 16,
        fill: ui.hex("#0f172a"),
        border: ui.hex(props.accent),
        borderWidth: 1,
      }),
    ]),
  ]);
}

function renderSpinner(view, props) {
  return ui.box({ w: 1, h: 1 }, [
    ui.box({
      key: props.key,
      pin: { left: -132, top: props.offsetY + 10 },
      w: 56,
      h: 56,
      radius: 14,
      fill: ui.hex(props.accent),
      loop: "spin:" + props.spinSeconds,
    }),
  ]);
}

function notifyPress() {
  count += 1;
  if (labelId !== null) {
    const labelProps = propsObject(nodes.get(labelId));
    if (labelProps) {
      nodes.setElement(labelId, {
        props: {
          ...labelProps,
          presses: count,
        },
      });
    }
  }
  if (rootId !== null) {
    const rootProps = propsObject(nodes.get(rootId));
    if (rootProps) {
      nodes.setElement(rootId, {
        props: {
          ...rootProps,
          initialPresses: count,
        },
      });
    }
  }
}

function renderPress(view, props) {
  return ui.box({ w: 1, h: 1 }, [
    ui.box(
      {
        key: props.key,
        role: "button",
        label: "Press proof",
        pin: { left: -48, top: props.offsetY + 10 },
        w: 140,
        h: 56,
        radius: 12,
        fill: ui.hex(props.accent),
        align: "center",
        justify: "center",
        onPress() {
          notifyPress();
        },
      },
      [ui.text("Press", { size: 16, weight: "semibold", color: ui.hex("#0f172a") })],
    ),
  ]);
}

function renderLabel(view, props) {
  return ui.box({ w: 1, h: 1 }, [
    ui.text(props.label + " \u00b7 presses " + props.presses, {
      key: props.key,
      pin: { left: -132, top: props.offsetY - 30 },
      w: 280,
      h: 24,
      size: 17,
      weight: "semibold",
      color: ui.hex("#f8fafc"),
    }),
  ]);
}

module.exports = {
  enter,
  ready,
  exit,
  render,
  renderSpinner,
  renderPress,
  renderLabel,
};
