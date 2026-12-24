const ui = require("@rune/ui");
let ticks = 0;
let timeouts = 0;
module.exports = {
  render(view, props) {
    return ui.box({ key: "enter-timer.box", w: 10, h: 10 });
  },
  enter() {
    console.log("node-enter-timer-enter");
    setTimeout(() => { timeouts += 1; console.log("node-enter-timer-timeout"); }, 100);
    setInterval(() => { ticks += 1; console.log("node-enter-timer-tick:" + ticks); }, 100);
  },
  ready() { console.log("node-enter-timer-ready"); },
  exit() { console.log("node-enter-timer-exit"); },
  state() { return { ticks, timeouts }; },
};
