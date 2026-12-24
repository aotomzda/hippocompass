const ui = require("@rune/ui");
let ticks = 0;
let timeouts = 0;
setTimeout(() => { timeouts += 1; console.log("node-timer-timeout"); }, 100);
setInterval(() => { ticks += 1; console.log("node-timer-tick:" + ticks); }, 100);
module.exports = {
  render(view, props) {
    console.log("node-timer-render");
    return ui.box({ key: "timer.box", w: 10, h: 10 });
  },
  enter() { console.log("node-timer-enter"); },
  ready() { console.log("node-timer-ready"); },
  exit() { console.log("node-timer-exit"); },
  state() { return { ticks, timeouts }; },
};
