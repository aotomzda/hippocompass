// Hippocompass proof content (PsychoScript content with one content-owned Element node).
// The element is attached under the mounted Content node in enter() with the renderProof export;
// everything is positioned in world coordinates under the host camera transform. The host
// provides @app/camera, @app/config, and content-only @app/nodes, renders the surface above the
// grid, owns global input gestures (including the hold-left host menu), and handles hot reload +
// config changes without touching this file.
const ui = require("@rune/ui");
const camera = require("@app/camera");
const config = require("@app/config");
const nodes = require("@app/nodes");

const DEFAULT_LABEL = "Hippocompass";
const DEFAULT_ACCENT = "#4ade80";
const DEFAULT_SPIN_SECONDS = 4;

const PRESS_LEFT = -48;
const PRESS_TOP = 10;
const PRESS_WIDTH = 140;
const PRESS_HEIGHT = 56;

let presses = 0;
let copyPresses = 0;
let elementId = null;

function isHexColor(s) {
  if (typeof s !== "string") return false;
  if (s.length !== 7 && s.length !== 9) return false;
  if (s[0] !== "#") return false;
  for (let i = 1; i < s.length; i += 1) {
    const c = s[i];
    const digit = c >= "0" && c <= "9";
    const lower = c >= "a" && c <= "f";
    const upper = c >= "A" && c <= "F";
    if (!digit && !lower && !upper) return false;
  }
  return true;
}

function sanitize(raw) {
  let label = DEFAULT_LABEL;
  let accent = DEFAULT_ACCENT;
  let spinSeconds = DEFAULT_SPIN_SECONDS;
  if (raw && typeof raw === "object") {
    const proof = raw.proof;
    if (proof && typeof proof === "object") {
      if (typeof proof.label === "string" && proof.label.length > 0) {
        label = proof.label.slice(0, 80);
      }
      if (isHexColor(proof.accent)) {
        accent = proof.accent;
      }
      if (typeof proof.spinSeconds === "number" && isFinite(proof.spinSeconds) && proof.spinSeconds > 0) {
        spinSeconds = Math.min(60, Math.max(0.25, proof.spinSeconds));
      }
    }
  }
  return { label, accent, spinSeconds };
}

let settings = sanitize(config.get());

function currentProps() {
  return {
    label: settings.label,
    accent: settings.accent,
    spinSeconds: settings.spinSeconds,
    presses,
    copyPresses,
  };
}

function syncElement() {
  if (elementId !== null) {
    nodes.setElement(elementId, { props: currentProps() });
  }
}

config.changed.Connect((next) => {
  settings = sanitize(next);
  syncElement();
});

function renderProof(view, props) {
  const accent = ui.hex(props.accent);
  const panel = ui.hex("#0f172a");
  const ink = ui.hex("#f8fafc");
  return ui.box({ w: 1, h: 1 }, [
    ui.box({ key: "proof.world", w: 1, h: 1 }, [
      ui.box({
        key: "proof.card",
        pin: { left: -170, top: -48 },
        w: 340,
        h: 132,
        radius: 16,
        fill: panel,
        border: accent,
        borderWidth: 1,
      }),
      ui.box({
        key: "proof.spinner",
        pin: { left: -132, top: 10 },
        w: 56,
        h: 56,
        radius: 14,
        fill: accent,
        loop: "spin:" + props.spinSeconds,
      }),
      ui.box(
        {
          key: "proof.press",
          role: "button",
          label: "Press proof",
          pin: { left: PRESS_LEFT, top: PRESS_TOP },
          w: PRESS_WIDTH,
          h: PRESS_HEIGHT,
          radius: 12,
          fill: accent,
          align: "center",
          justify: "center",
          onPress() {
            presses += 1;
            syncElement();
          },
        },
        [ui.text("Press", { size: 16, weight: "semibold", color: panel })],
      ),
      ui.text(props.label + " \u00b7 presses " + props.presses, {
        key: "proof.label",
        pin: { left: -132, top: -30 },
        w: 280,
        h: 24,
        size: 17,
        weight: "semibold",
        color: ink,
      }),
      ui.box({ key: "proof.copy.world", w: 1, h: 1 }, [
        ui.box({
          key: "proof.copy.card",
          pin: { left: -170, top: 104 },
          w: 340,
          h: 132,
          radius: 16,
          fill: panel,
          border: accent,
          borderWidth: 1,
        }),
        ui.box({
          key: "proof.copy.spinner",
          pin: { left: -132, top: 162 },
          w: 56,
          h: 56,
          radius: 14,
          fill: accent,
          loop: "spin:" + props.spinSeconds,
        }),
        ui.box(
          {
            key: "proof.copy.press",
            role: "button",
            label: "Press proof",
            pin: { left: PRESS_LEFT, top: 162 },
            w: PRESS_WIDTH,
            h: PRESS_HEIGHT,
            radius: 12,
            fill: accent,
            align: "center",
            justify: "center",
            onPress() {
              copyPresses += 1;
              syncElement();
            },
          },
          [ui.text("Press", { size: 16, weight: "semibold", color: panel })],
        ),
        ui.text(props.label + " \u00b7 presses " + props.copyPresses, {
          key: "proof.copy.label",
          pin: { left: -132, top: 122 },
          w: 280,
          h: 24,
          size: 17,
          weight: "semibold",
          color: ink,
        }),
      ]),
    ]),
  ]);
}

function render(view) {
  return ui.box({ w: 1, h: 1 }, []);
}

function enter() {
  console.log("proof:enter");
  settings = sanitize(config.get());
  const content = nodes.list().nodes.find((node) => node.kind === "content");
  elementId = content ? nodes.attachElement(content.id, "renderProof", currentProps()) : null;
}

function ready() {
  console.log("proof:ready");
}

function exit() {
  console.log("proof:exit");
}

function saveHotState() {
  return { presses, copyPresses };
}

function loadHotState(saved) {
  if (saved && typeof saved === "object") {
    const count = saved.presses;
    if (typeof count === "number" && isFinite(count) && count >= 0) {
      presses = Math.floor(count);
    }
    const copyCount = saved.copyPresses;
    if (typeof copyCount === "number" && isFinite(copyCount) && copyCount >= 0) {
      copyPresses = Math.floor(copyCount);
    }
  }
}

module.exports = {
  render,
  renderProof,
  enter,
  ready,
  exit,
  saveHotState,
  loadHotState,
  cameraInfo() {
    return camera.get();
  },
  configInfo() {
    return config.get();
  },
};
