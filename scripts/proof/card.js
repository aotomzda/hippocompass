// Card scene-root node script (one host-managed node VM per card Element).
// enter() attaches the seven plain child Elements under the card root; render/renderSpinner/
// renderPress/renderLabel/renderStopwatch/renderBackgroundToggle/renderSync/renderStop and the
// onTimeSync/onTimeStop handlers are resolved on this node VM (nearest scripted ancestor). Presses
// update this card's label through node-scoped @app/nodes.setElement and mirror the count into the
// root props for content hot state and config sync; the other card's VM is untouched. The
// stopwatch accumulates 100 ms timer ticks (frozen by host full logic pause) and the background
// toggle flips this card root's pause mode between full and render. Sync emits/answers the root's
// "time-sync" signal; Stop/Start toggles this card's timer interval and emits the root's
// "time-stop" signal.
const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");

let rootId = null;
let spinnerId = null;
let pressId = null;
let labelId = null;
let stopwatchId = null;
let toggleId = null;
let syncId = null;
let stopId = null;
let timerId = null;
let count = 0;
let elapsedMs = 0;
let backgroundLogic = false;
let stopped = false;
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

function formatTime(ms) {
  const tenths = Math.floor(ms / 100);
  const minutes = Math.floor(tenths / 600);
  const seconds = Math.floor((tenths % 600) / 10);
  const tenth = tenths % 10;
  const secondsText = seconds < 10 ? "0" + seconds : String(seconds);
  return minutes + ":" + secondsText + "." + tenth;
}

function updateStopwatch() {
  if (stopwatchId === null) return;
  const stopwatchProps = propsObject(nodes.get(stopwatchId));
  if (!stopwatchProps) return;
  nodes.setElement(stopwatchId, {
    props: {
      ...stopwatchProps,
      elapsedMs,
      time: formatTime(elapsedMs),
    },
  });
}

function onTick() {
  elapsedMs += 100;
  updateStopwatch();
}

function stopTimer() {
  if (timerId !== null) {
    clearInterval(timerId);
    timerId = null;
  }
}

function startTimer() {
  if (timerId === null) {
    timerId = setInterval(onTick, 100);
  }
}

function updateStopChild() {
  if (stopId === null) return;
  const stopProps = propsObject(nodes.get(stopId));
  if (!stopProps) return;
  nodes.setElement(stopId, {
    props: {
      ...stopProps,
      stopped,
    },
  });
}

function applyStopped(next) {
  stopped = next;
  if (stopped) {
    stopTimer();
  } else {
    startTimer();
  }
  updateStopChild();
}

function toggleStop() {
  applyStopped(!stopped);
  if (rootId !== null) {
    signals.emit(rootId, "time-stop", { stopped });
  }
}

function onTimeStop(payload) {
  if (!payload || typeof payload !== "object" || Array.isArray(payload)) return;
  if (typeof payload.stopped !== "boolean") return;
  applyStopped(payload.stopped);
}

function toggleBackgroundLogic() {
  backgroundLogic = !backgroundLogic;
  if (rootId !== null) {
    nodes.setElement(rootId, {
      pause: { mode: backgroundLogic ? "render" : "full", timeoutMs: 0 },
    });
  }
  if (toggleId !== null) {
    const toggleProps = propsObject(nodes.get(toggleId));
    if (toggleProps) {
      nodes.setElement(toggleId, {
        props: {
          ...toggleProps,
          enabled: backgroundLogic,
        },
      });
    }
  }
}

function emitSyncRequest() {
  if (rootId !== null) {
    signals.emit(rootId, "time-sync", { kind: "request", elapsedMs });
  }
}

function onTimeSync(payload) {
  if (!payload || typeof payload !== "object" || Array.isArray(payload)) return;
  const kind = payload.kind;
  const incoming = payload.elapsedMs;
  if (kind !== "request" && kind !== "reply") return;
  if (typeof incoming !== "number" || !isFinite(incoming) || incoming < 0) return;
  const target = Math.max(elapsedMs, Math.floor(incoming));
  if (kind === "request") {
    elapsedMs = target;
    updateStopwatch();
    if (rootId !== null) {
      signals.emit(rootId, "time-sync", { kind: "reply", elapsedMs: target });
    }
  } else if (target !== elapsedMs) {
    elapsedMs = target;
    updateStopwatch();
  }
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
  elapsedMs = sanitizeCount(props.initialStopwatchMs);
  backgroundLogic = typeof props.initialBackgroundLogic === "boolean" ? props.initialBackgroundLogic : false;
  stopped = typeof props.initialStopped === "boolean" ? props.initialStopped : false;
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
  stopwatchId = nodes.attachElement(
    rootId,
    "renderStopwatch",
    {
      key: meta.prefix + "stopwatch",
      offsetY: meta.offsetY,
      elapsedMs,
      time: formatTime(elapsedMs),
    },
    {
      bounds: { x: -132, y: meta.offsetY + 74, width: 100, height: 30 },
      groups: cardGroups(),
    },
  );
  toggleId = nodes.attachElement(
    rootId,
    "renderBackgroundToggle",
    {
      key: meta.prefix + "toggle",
      accent: meta.accent,
      offsetY: meta.offsetY,
      enabled: backgroundLogic,
    },
    {
      bounds: { x: -22, y: meta.offsetY + 74, width: 96, height: 30 },
      groups: cardGroups(),
    },
  );
  syncId = nodes.attachElement(
    rootId,
    "renderSync",
    {
      key: meta.prefix + "sync",
      accent: meta.accent,
      offsetY: meta.offsetY,
    },
    {
      bounds: { x: 84, y: meta.offsetY + 74, width: 76, height: 30 },
      groups: cardGroups(),
    },
  );
  stopId = nodes.attachElement(
    rootId,
    "renderStop",
    {
      key: meta.prefix + "stop",
      accent: meta.accent,
      offsetY: meta.offsetY,
      stopped,
    },
    {
      bounds: { x: 170, y: meta.offsetY + 74, width: 64, height: 30 },
      groups: cardGroups(),
    },
  );
  if (!stopped) {
    startTimer();
  }
}

function ready() {}

function exit() {
  if (timerId !== null) {
    clearInterval(timerId);
    timerId = null;
  }
}

function render(view, props) {
  return ui.box({ w: 1, h: 1 }, [
    ui.box({ key: props.prefix + "world", w: 1, h: 1 }, [
      ui.box({
        key: props.prefix + "card",
        pin: { left: -170, top: props.offsetY - 48 },
        w: 420,
        h: 164,
        radius: 16,
        fill: ui.hex("#0f172a"),
        border: ui.hex(props.accent),
        borderWidth: 1,
      }),
    ]),
  ]);
}

function renderSpinner(view, props) {
  const secs = typeof props.spinSeconds === "number" && isFinite(props.spinSeconds) && props.spinSeconds > 0
    ? props.spinSeconds
    : 4;
  const radPerSec = (Math.PI * 2) / secs;
  return ui.box({ w: 1, h: 1 }, [
    ui.canvas(
      {
        key: props.key,
        pin: { left: -132, top: props.offsetY + 10 },
        w: 56,
        h: 56,
        radius: 14,
        fill: ui.hex("#1e293b"),
        border: ui.hex(props.accent),
        borderWidth: 1,
      },
      [
        ui.arc(28, 28, 18, 0, Math.PI * 1.4, {
          width: 4,
          color: props.accent,
          drift: { kind: "spin", radPerSec },
        }),
      ],
    ),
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

function renderStopwatch(view, props) {
  return ui.box({ w: 1, h: 1 }, [
    ui.text(props.time, {
      key: props.key,
      pin: { left: -132, top: props.offsetY + 76 },
      w: 100,
      h: 24,
      size: 15,
      weight: "semibold",
      color: ui.hex("#f8fafc"),
    }),
  ]);
}

function renderBackgroundToggle(view, props) {
  return ui.box({ w: 1, h: 1 }, [
    ui.box(
      {
        key: props.key,
        role: "button",
        label: "Background logic",
        pin: { left: -22, top: props.offsetY + 74 },
        w: 96,
        h: 30,
        radius: 8,
        fill: ui.hex(props.accent),
        align: "center",
        justify: "center",
        onPress() {
          toggleBackgroundLogic();
        },
      },
      [
        ui.text(props.enabled ? "BG logic ON" : "BG logic OFF", {
          size: 13,
          weight: "semibold",
          color: ui.hex("#0f172a"),
        }),
      ],
    ),
  ]);
}

function renderSync(view, props) {
  return ui.box({ w: 1, h: 1 }, [
    ui.box(
      {
        key: props.key,
        role: "button",
        label: "Sync time",
        pin: { left: 84, top: props.offsetY + 74 },
        w: 76,
        h: 30,
        radius: 8,
        fill: ui.hex(props.accent),
        align: "center",
        justify: "center",
        onPress() {
          emitSyncRequest();
        },
      },
      [
        ui.text("Sync", { size: 13, weight: "semibold", color: ui.hex("#0f172a") }),
      ],
    ),
  ]);
}

function renderStop(view, props) {
  const isStopped = props.stopped === true;
  return ui.box({ w: 1, h: 1 }, [
    ui.box(
      {
        key: props.key,
        role: "button",
        label: isStopped ? "Start timer" : "Stop timer",
        pin: { left: 170, top: props.offsetY + 74 },
        w: 64,
        h: 30,
        radius: 8,
        fill: ui.hex(props.accent),
        align: "center",
        justify: "center",
        onPress() {
          toggleStop();
        },
      },
      [
        ui.text(isStopped ? "Start" : "Stop", {
          size: 13,
          weight: "semibold",
          color: ui.hex("#0f172a"),
        }),
      ],
    ),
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
  renderStopwatch,
  renderBackgroundToggle,
  renderSync,
  renderStop,
  onTimeSync,
  onTimeStop,
};
