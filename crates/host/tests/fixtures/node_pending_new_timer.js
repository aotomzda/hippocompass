const ui = require("@rune/ui");
let aTicks = 0;
let bTicks = 0;
let bScheduled = 0;
let presses = 0;
function onA() {
  aTicks += 1;
  console.log("node-pending-a-tick:" + aTicks);
}
function onB() {
  bTicks += 1;
  console.log("node-pending-b-tick:" + bTicks);
}
function scheduleB(delay) {
  bScheduled += 1;
  console.log("node-pending-b-scheduled:" + delay);
  setInterval(onB, delay);
}
module.exports = {
  render(view, props) {
    return ui.box({ w: 1, h: 1 }, [
      ui.box({
        key: "node-pending-press",
        role: "button",
        label: "Schedule timer",
        pin: { left: -20, top: -20 },
        w: 40,
        h: 40,
        fill: ui.hex("#60a5fa"),
        onPress() {
          presses += 1;
          console.log("node-pending-press:" + presses);
          if (bScheduled === 0) scheduleB(60);
        },
      }),
    ]);
  },
  enter() {
    console.log("node-pending-enter");
    setInterval(onA, 300);
  },
  ready() {},
  exit() {},
  onScheduleNewTimer(payload) {
    if (bScheduled > 0) return;
    const delay = payload && typeof payload.delayMs === "number" && isFinite(payload.delayMs) && payload.delayMs > 0
      ? payload.delayMs
      : 60;
    scheduleB(delay);
  },
  state() { return { aTicks, bTicks, bScheduled, presses }; },
};
