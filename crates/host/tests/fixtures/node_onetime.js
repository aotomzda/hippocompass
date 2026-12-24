const ui = require("@rune/ui");
let fired = false;
setTimeout(() => { fired = true; console.log("node-onetime-fire"); }, 100);
module.exports = {
  render(view, props) {
    console.log("node-onetime-render");
    return ui.box({ w: 4, h: 4 });
  },
  enter() { console.log("node-onetime-enter"); },
  ready() { console.log("node-onetime-ready"); },
  exit() { console.log("node-onetime-exit"); },
  state() { return fired; },
};
