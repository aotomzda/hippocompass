const ui = require("@rune/ui");
const nodes = require("@app/nodes");
const config = require("@app/config");
const signals = require("@app/signals");
let renders = 0;
let received = [];
let exits = 0;
let loopCalls = 0;
function rootId() { return nodes.root().id; }
function log(name, value) { console.log(name + ":" + JSON.stringify(value)); }
module.exports = {
  render(view, props) {
    renders += 1;
    const id = rootId();
    log("node-signal-render", { id, renders, tag: props && props.tag });
    if (props && props.emitOnRender) {
      const ok = signals.emit(id, "rendered", { source: "render", renders });
      log("node-signal-render-emit", { id, ok });
    }
    return ui.box({ w: 4, h: 4 });
  },
  renderChild(view, props) { return ui.box({ w: 2, h: 2 }); },
  enter() {
    const id = rootId();
    log("node-signal-enter", { id });
    config.changed.Connect((value) => {
      log("node-signal-config", { id, value });
      if (value && value.nodeEmit) {
        log("node-signal-config-emit", { id, ok: signals.emit(id, "out", value.nodeEmit) });
      }
    });
    if (signals.declareSignal(id, "out")) {
      log("node-signal-declare-out", { id });
    }
  },
  ready() { log("node-signal-ready", { id: rootId() }); },
  exit() { exits += 1; log("node-signal-exit", { id: rootId(), exits }); },
  onPing(payload) {
    const id = rootId();
    received.push(payload);
    log("node-signal-ping", { id, payload, count: received.length });
    if (payload && payload.reply !== undefined) {
      log("node-signal-ping-before-emit", { id });
      const ok = signals.emit(id, "out", payload.reply);
      log("node-signal-ping-after-emit", { id, ok });
    }
  },
  onOut(payload) { log("node-signal-out", { id: rootId(), payload }); },
  onRendered(payload) { log("node-signal-rendered", { id: rootId(), payload }); },
  onMutate(payload) {
    const id = rootId();
    const before = JSON.parse(JSON.stringify(payload));
    if (payload && Array.isArray(payload.items)) payload.items.push(99);
    if (payload) payload.mutated = true;
    log("node-signal-mutate", { id, before });
  },
  onTimerPing(payload) {
    const id = rootId();
    log("node-signal-timer-ping", { id, payload });
    if (payload && payload.schedule) {
      setTimeout(() => log("node-signal-timer-done", { id }), payload.schedule);
    }
  },
  onLoop(payload) {
    loopCalls += 1;
    const current = (payload && payload.n) || 0;
    const limit = (payload && payload.limit) || 0;
    if (current < limit) {
      const next = { n: current + 1, limit };
      const ok = signals.emit(rootId(), "loop", next);
      if (!ok) log("node-signal-loop-emit-failed", { id: rootId(), current });
    }
  },
  onError(payload) {
    log("node-signal-error-handler", { id: rootId(), payload });
    throw new Error("signal handler boom " + "z".repeat(400));
  },
  probe(payload) {
    const id = rootId();
    const target = (payload && payload.target) || {};
    const before = signals.ports(id);
    const declared = signals.declareSignal(id, "probeOut");
    const duplicate = signals.declareSignal(id, "probeOut");
    const badName = signals.declareSignal(id, "bad\nname");
    const longName = signals.declareSignal(id, "x".repeat(65));
    const trimmed = signals.declareSignal(id, "  trimmedSig  ");
    const ports = signals.ports(id);
    const outsideDeclare = signals.declareSignal(target.outside, "x");
    const outsideConnect = signals.connect(id, "probeOut", target.outside, "onPing");
    const outsideEmit = signals.emit(target.outside, "x", null);
    const outsidePorts = signals.ports(target.outside);
    const selfHandler = (payload && payload.selfHandler) || "onOut";
    const selfConn = signals.connect(id, "probeOut", id, selfHandler);
    const conns = signals.connections();
    const foreignDisconnect = target.foreignConn !== undefined ? signals.disconnect(target.foreignConn) : false;
    let childInfo = null;
    if (target.child !== undefined && target.child !== null) {
      const childDeclare = signals.declareSignal(target.child, "childOut");
      const childPorts = signals.ports(target.child);
      childInfo = { childDeclare, childPorts };
    }
    log("node-signal-probe", {
      id, before, declared, duplicate, badName, longName, trimmed, ports,
      outsideDeclare, outsideConnect, outsideEmit, outsidePorts, selfConn, conns, childInfo, foreignDisconnect,
    });
    if (payload && payload.emitSelf) {
      const ok = signals.emit(id, "probeOut", { from: "probe" });
      log("node-signal-probe-emit", { id, ok });
    }
    if (selfConn !== null && payload && payload.disconnectSelf) {
      const ok = signals.disconnect(selfConn);
      log("node-signal-probe-disconnect", { id, ok });
    }
  },
  state() { return { received, exits, renders, loopCalls }; },
  info() { return { id: rootId(), received, loopCalls }; },
};
