// Hippocompass proof content (main scene with content hot state and config sync).
// The proof card is a reusable scene blueprint (cardScene/attachCard): enter() instances it twice
// under the mounted Content node as scripted Element roots (card.js node VMs). Each card root
// attaches its plain child Elements (spinner, press, label, stopwatch, background toggle, sync,
// stop) in its own enter(); the host provides @app/camera, @app/config, @app/signals, and
// content-only @app/nodes, owns input gestures, and handles hot reload + config changes without
// reloading this script. The content VM declares the per-root "time-sync"/"time-stop" signals and
// the cross-card connections.
const ui = require("@rune/ui");
const camera = require("@app/camera");
const config = require("@app/config");
const nodes = require("@app/nodes");
const signals = require("@app/signals");

const DEFAULT_LABEL = "Hippocompass";
const DEFAULT_ACCENT = "#4ade80";
const DEFAULT_SPIN_SECONDS = 4;
const COPY_OFFSET_Y = 184;

const cardScene = {
  export: "render",
  script: "card.js",
  pause(instance) {
    return { mode: instance.initialBackgroundLogic ? "render" : "full", timeoutMs: 0 };
  },
  bounds(offsetY) {
    return { x: -170, y: offsetY - 48, width: 420, height: 164 };
  },
  groups(slot) {
    return ["proof-cards", slot === "original" ? "proof-original" : "proof-copy"];
  },
};

let presses = 0;
let copyPresses = 0;
let stopwatchMs = 0;
let copyStopwatchMs = 0;
let backgroundLogic = false;
let copyBackgroundLogic = false;
let stopped = false;
let copyStopped = false;
let originalRootId = null;
let copyRootId = null;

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

function sanitizeCount(value, fallback) {
  if (typeof value === "number" && isFinite(value) && value >= 0) {
    return Math.floor(value);
  }
  return fallback;
}

function sanitizeFlag(value, fallback) {
  if (typeof value === "boolean") return value;
  return fallback;
}

let settings = sanitize(config.get());

function propsObject(snapshot) {
  if (!snapshot || !snapshot.state) return null;
  const props = snapshot.state.props;
  if (props && typeof props === "object") return props;
  return {};
}

function findChildProps(root, exportName) {
  if (!root || !Array.isArray(root.children)) return null;
  const stack = [];
  for (const child of root.children) stack.push(child);
  while (stack.length > 0) {
    const id = stack.pop();
    const snapshot = nodes.get(id);
    if (!snapshot || !snapshot.state) continue;
    const props = propsObject(snapshot);
    if (props && snapshot.state.export === exportName) return props;
    if (Array.isArray(snapshot.children)) {
      for (const child of snapshot.children) stack.push(child);
    }
  }
  return null;
}

function syncCard(rootId) {
  if (rootId === null) return;
  const root = nodes.get(rootId);
  const rootProps = propsObject(root);
  if (!rootProps) return;
  nodes.setElement(rootId, {
    props: {
      ...rootProps,
      label: settings.label,
      accent: settings.accent,
      spinSeconds: settings.spinSeconds,
    },
  });
  const stack = [];
  if (Array.isArray(root.children)) {
    for (const child of root.children) stack.push(child);
  }
  while (stack.length > 0) {
    const id = stack.pop();
    const snapshot = nodes.get(id);
    if (!snapshot || !snapshot.state) continue;
    const props = propsObject(snapshot);
    if (props && snapshot.state.export === "renderSpinner") {
      nodes.setElement(id, {
        props: {
          ...props,
          accent: settings.accent,
          spinSeconds: settings.spinSeconds,
        },
      });
    } else if (props && snapshot.state.export === "renderPress") {
      nodes.setElement(id, {
        props: {
          ...props,
          accent: settings.accent,
        },
      });
    } else if (props && snapshot.state.export === "renderLabel") {
      nodes.setElement(id, {
        props: {
          ...props,
          label: settings.label,
        },
      });
    } else if (props && snapshot.state.export === "renderBackgroundToggle") {
      nodes.setElement(id, {
        props: {
          ...props,
          accent: settings.accent,
        },
      });
    } else if (props && snapshot.state.export === "renderSync") {
      nodes.setElement(id, {
        props: {
          ...props,
          accent: settings.accent,
        },
      });
    } else if (props && snapshot.state.export === "renderStop") {
      nodes.setElement(id, {
        props: {
          ...props,
          accent: settings.accent,
        },
      });
    }
    if (Array.isArray(snapshot.children)) {
      for (const child of snapshot.children) stack.push(child);
    }
  }
}

function syncScene() {
  syncCard(originalRootId);
  syncCard(copyRootId);
}

config.changed.Connect((next) => {
  settings = sanitize(next);
  syncScene();
});

function attachCard(contentId, instance) {
  const rootProps = {
    slot: instance.slot,
    prefix: instance.prefix,
    offsetY: instance.offsetY,
    initialPresses: instance.initialPresses,
    initialStopwatchMs: instance.initialStopwatchMs,
    initialBackgroundLogic: instance.initialBackgroundLogic,
    initialStopped: instance.initialStopped,
    label: settings.label,
    accent: settings.accent,
    spinSeconds: settings.spinSeconds,
  };
  return nodes.attachElement(contentId, cardScene.export, rootProps, {
    script: cardScene.script,
    bounds: cardScene.bounds(instance.offsetY),
    pause: cardScene.pause(instance),
    groups: cardScene.groups(instance.slot),
  });
}

function render(view) {
  return ui.box({ w: 1, h: 1 }, []);
}

function enter() {
  console.log("proof:enter");
  settings = sanitize(config.get());
  originalRootId = null;
  copyRootId = null;
  const scene = nodes.list();
  const content = scene && Array.isArray(scene.nodes)
    ? (scene.nodes.find((node) => node.key === "editor.content") || scene.nodes.find((node) => node.kind === "content"))
    : null;
  if (!content) return;
  originalRootId = attachCard(content.id, {
    slot: "original",
    prefix: "proof.",
    offsetY: 0,
    initialPresses: presses,
    initialStopwatchMs: stopwatchMs,
    initialBackgroundLogic: backgroundLogic,
    initialStopped: stopped,
  });
  copyRootId = attachCard(content.id, {
    slot: "copy",
    prefix: "proof.copy.",
    offsetY: COPY_OFFSET_Y,
    initialPresses: copyPresses,
    initialStopwatchMs: copyStopwatchMs,
    initialBackgroundLogic: copyBackgroundLogic,
    initialStopped: copyStopped,
  });
  if (originalRootId !== null && copyRootId !== null) {
    signals.declareSignal(originalRootId, "time-sync");
    signals.declareSignal(copyRootId, "time-sync");
    signals.connect(originalRootId, "time-sync", copyRootId, "onTimeSync");
    signals.connect(copyRootId, "time-sync", originalRootId, "onTimeSync");
    signals.declareSignal(originalRootId, "time-stop");
    signals.declareSignal(copyRootId, "time-stop");
    signals.connect(originalRootId, "time-stop", copyRootId, "onTimeStop");
    signals.connect(copyRootId, "time-stop", originalRootId, "onTimeStop");
  }
}

function ready() {
  console.log("proof:ready");
}

function exit() {
  console.log("proof:exit");
}

function saveHotState() {
  if (originalRootId !== null) {
    const root = nodes.get(originalRootId);
    const props = propsObject(root);
    if (props) presses = sanitizeCount(props.initialPresses, presses);
    const stopwatchProps = findChildProps(root, "renderStopwatch");
    if (stopwatchProps) {
      stopwatchMs = sanitizeCount(stopwatchProps.elapsedMs, stopwatchMs);
    }
    const toggleProps = findChildProps(root, "renderBackgroundToggle");
    if (toggleProps) {
      backgroundLogic = sanitizeFlag(toggleProps.enabled, backgroundLogic);
    }
    const stopProps = findChildProps(root, "renderStop");
    if (stopProps) {
      stopped = sanitizeFlag(stopProps.stopped, stopped);
    }
  }
  if (copyRootId !== null) {
    const root = nodes.get(copyRootId);
    const props = propsObject(root);
    if (props) copyPresses = sanitizeCount(props.initialPresses, copyPresses);
    const stopwatchProps = findChildProps(root, "renderStopwatch");
    if (stopwatchProps) {
      copyStopwatchMs = sanitizeCount(stopwatchProps.elapsedMs, copyStopwatchMs);
    }
    const toggleProps = findChildProps(root, "renderBackgroundToggle");
    if (toggleProps) {
      copyBackgroundLogic = sanitizeFlag(toggleProps.enabled, copyBackgroundLogic);
    }
    const stopProps = findChildProps(root, "renderStop");
    if (stopProps) {
      copyStopped = sanitizeFlag(stopProps.stopped, copyStopped);
    }
  }
  return {
    presses,
    copyPresses,
    stopwatchMs,
    copyStopwatchMs,
    backgroundLogic,
    copyBackgroundLogic,
    stopped,
    copyStopped,
  };
}

function loadHotState(saved) {
  presses = 0;
  copyPresses = 0;
  stopwatchMs = 0;
  copyStopwatchMs = 0;
  backgroundLogic = false;
  copyBackgroundLogic = false;
  stopped = false;
  copyStopped = false;
  if (saved && typeof saved === "object") {
    presses = sanitizeCount(saved.presses, 0);
    copyPresses = sanitizeCount(saved.copyPresses, 0);
    stopwatchMs = sanitizeCount(saved.stopwatchMs, 0);
    copyStopwatchMs = sanitizeCount(saved.copyStopwatchMs, 0);
    backgroundLogic = sanitizeFlag(saved.backgroundLogic, false);
    copyBackgroundLogic = sanitizeFlag(saved.copyBackgroundLogic, false);
    stopped = sanitizeFlag(saved.stopped, false);
    copyStopped = sanitizeFlag(saved.copyStopped, false);
  }
}

module.exports = {
  render,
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
