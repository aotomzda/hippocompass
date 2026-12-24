const ui = require("@rune/ui");
let aTicks = 0;
let bTicks = 0;
let bScheduled = 0;
function onA() {
  aTicks += 1;
  console.log("node-pending-a-tick:" + aTicks);
}
function onB() {
  bTicks += 1;
  console.log("node-pending-b-tick:" + bTicks);
}
module.exports = {
  render(view, props) {
    return ui.box({ key: "pending-timer.box", w: 10, h: 10 });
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
    bScheduled += 1;
    console.log("node-pending-b-scheduled:" + delay);
    setInterval(onB, delay);
  },
  state() { return { aTicks, bTicks, bScheduled }; },
};
