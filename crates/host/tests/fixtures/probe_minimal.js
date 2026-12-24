// Test-owned minimal content fixture: one world-pinned probe box.
const ui = require("@rune/ui");

module.exports = {
  render() {
    return ui.box({ key: "probe.world", w: 1, h: 1 }, [
      ui.box({
        key: "probe.box",
        pin: { left: 0, top: 0 },
        w: 40,
        h: 20,
        fill: ui.hex("#60a5fa"),
      }),
    ]);
  },
};
