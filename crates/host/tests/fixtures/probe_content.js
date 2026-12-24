// Test-owned synthetic content fixture: one content-owned Element with a world-pinned
// probe button, spinner, card, and label. It supplies only the host behavior under test.
const ui = require("@rune/ui");
const camera = require("@app/camera");
const config = require("@app/config");
const nodes = require("@app/nodes");

const DEFAULT_LABEL = "Probe";
const DEFAULT_ACCENT = "#60a5fa";
const DEFAULT_SPIN_SECONDS = 4;

const BUTTON_LEFT = -60;
const BUTTON_TOP = 20;
const BUTTON_WIDTH = 140;
const BUTTON_HEIGHT = 56;

const SPINNER_LEFT = -120;
const SPINNER_TOP = 20;
const SPINNER_WIDTH = 40;
const SPINNER_HEIGHT = 40;

const CARD_LEFT = -180;
const CARD_TOP = -60;
const CARD_WIDTH = 320;
const CARD_HEIGHT = 150;

let presses = 0;
let elementId = null;

function sanitize(raw) {
  let label = DEFAULT_LABEL;
  let accent = DEFAULT_ACCENT;
  let spinSeconds = DEFAULT_SPIN_SECONDS;
  const probe = raw && typeof raw === "object" ? raw.probe : null;
  if (probe && typeof probe === "object") {
    if (typeof probe.label === "string" && probe.label.length > 0) {
      label = probe.label.slice(0, 80);
    }
    if (typeof probe.accent === "string") {
      accent = probe.accent;
    }
    if (
      typeof probe.spinSeconds === "number" &&
      isFinite(probe.spinSeconds) &&
      probe.spinSeconds > 0
    ) {
      spinSeconds = Math.min(60, Math.max(0.25, probe.spinSeconds));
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

function renderProbe(view, props) {
  const accent = ui.hex(props.accent);
  const panel = ui.hex("#111827");
  const ink = ui.hex("#f9fafb");
  return ui.box({ w: 1, h: 1 }, [
    ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({
        key: "probe.card",
        pin: { left: CARD_LEFT, top: CARD_TOP },
        w: CARD_WIDTH,
        h: CARD_HEIGHT,
        radius: 10,
        fill: panel,
        border: accent,
        borderWidth: 1,
      }),
      ui.box({
        key: "probe.spinner",
        pin: { left: SPINNER_LEFT, top: SPINNER_TOP },
        w: SPINNER_WIDTH,
        h: SPINNER_HEIGHT,
        radius: 8,
        fill: accent,
        loop: "spin:" + props.spinSeconds,
      }),
      ui.box(
        {
          key: "probe.button",
          role: "button",
          label: "Press probe",
          pin: { left: BUTTON_LEFT, top: BUTTON_TOP },
          w: BUTTON_WIDTH,
          h: BUTTON_HEIGHT,
          radius: 10,
          fill: accent,
          align: "center",
          justify: "center",
          onPress() {
            presses += 1;
            syncElement();
          },
        },
        [ui.text("Probe v1", { key: "probe.button.text", size: 14, color: panel })],
      ),
      ui.text(props.label + " [" + props.presses + "]", {
        key: "probe.label",
        pin: { left: -120, top: -30 },
        w: 260,
        h: 24,
        size: 16,
        color: ink,
      }),
    ]),
  ]);
}

function render(view) {
  return ui.box({ w: 1, h: 1 }, []);
}

function enter() {
  console.log("probe:enter");
  settings = sanitize(config.get());
  const content = nodes.list().nodes.find((node) => node.kind === "content");
  elementId = content ? nodes.attachElement(content.id, "renderProbe", currentProps()) : null;
}

function ready() {
  console.log("probe:ready");
}

function exit() {
  console.log("probe:exit");
}

function saveHotState() {
  return { presses };
}

function loadHotState(saved) {
  if (saved && typeof saved === "object") {
    const count = saved.presses;
    if (typeof count === "number" && isFinite(count) && count >= 0) {
      presses = Math.floor(count);
    }
  }
}

module.exports = {
  render,
  renderProbe,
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
