const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const signals = require("@app/signals");

let rootId = null;
let slot = "card";
let intervalMs = 50;
let elapsedMs = 0;
let ticks = 0;
let running = false;
let timerId = null;

function rootProps() {
  if (rootId === null) return {};
  const snapshot = nodes.get(rootId);
  if (!snapshot || !snapshot.state || typeof snapshot.state.props !== "object" || snapshot.state.props === null) {
    return {};
  }
  return snapshot.state.props;
}

function updateProps() {
  if (rootId === null) return;
  const props = rootProps();
  nodes.setElement(rootId, {
    props: {
      ...props,
      elapsedMs,
      ticks,
      running,
    },
  });
}

function stopTimer() {
  if (timerId !== null) {
    clearInterval(timerId);
    timerId = null;
  }
  running = false;
}

function startTimer() {
  if (timerId !== null) return;
  running = true;
  timerId = setInterval(() => {
    elapsedMs += intervalMs;
    ticks += 1;
    updateProps();
  }, intervalMs);
}

function applyStopped(stopped) {
  if (stopped) {
    stopTimer();
  } else {
    startTimer();
  }
  updateProps();
}

module.exports = {
  render(view, props) {
    return ui.box({ key: "clock.card:" + slot, w: 120, h: 40 }, [
      ui.text(String(props && props.elapsedMs !== undefined ? props.elapsedMs : elapsedMs), { key: "clock.card.text:" + slot }),
    ]);
  },
  enter() {
    rootId = nodes.root().id;
    const props = rootProps();
    slot = typeof props.slot === "string" ? props.slot : slot;
    intervalMs = typeof props.intervalMs === "number" && props.intervalMs >= 0 ? props.intervalMs : intervalMs;
    elapsedMs = typeof props.elapsedMs === "number" && props.elapsedMs >= 0 ? props.elapsedMs : 0;
    ticks = typeof props.ticks === "number" && props.ticks >= 0 ? props.ticks : 0;
    running = props.running === true;
    if (running) startTimer();
  },
  ready() {},
  exit() {
    stopTimer();
  },
  onTimeStop(payload) {
    if (!payload || typeof payload !== "object" || Array.isArray(payload)) return;
    if (typeof payload.stopped !== "boolean") return;
    applyStopped(payload.stopped);
  },
  onTimeSync(payload) {
    if (!payload || typeof payload !== "object" || Array.isArray(payload)) return;
    const kind = payload.kind;
    const incoming = payload.elapsedMs;
    if (kind !== "request" && kind !== "reply") return;
    if (typeof incoming !== "number" || !isFinite(incoming) || incoming < 0) return;
    const target = Math.max(elapsedMs, Math.floor(incoming));
    if (kind === "request") {
      elapsedMs = target;
      updateProps();
      if (rootId !== null) {
        signals.emit(rootId, "time-sync", { kind: "reply", elapsedMs: target });
      }
    } else if (target !== elapsedMs) {
      elapsedMs = target;
      updateProps();
    }
  },
};
