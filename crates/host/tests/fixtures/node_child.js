const ui = require("@rune/ui");
module.exports = {
  render(view, props) { return ui.box({ w: 2, h: 2 }); },
  enter() { console.log("nested-child-enter"); },
  ready() { console.log("nested-child-ready"); },
  exit() { console.log("nested-child-exit"); },
};
