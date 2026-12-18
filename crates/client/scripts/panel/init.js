// Starter Psychoscript panel embedded in the Rune client.
// This will grow into the card renderer / interactive review surface.
const ui = require("@rune/ui");

let flips = 0;
let revealed = false;

module.exports = {
  render(view) {
    return ui.col({ pad: 28, gap: 14 }, [
      ui.text("Hippocompass", { size: 30, weight: "bold" }),
      ui.text("capture · connect · remember", { opacity: 0.7 }),
      ui.box({ px: 18, py: 14, radius: 10, fill: "control-off" }, [
        ui.text(
          revealed
            ? "Back — the answer (placeholder card)"
            : "Front — the question (placeholder card)",
        ),
      ]),
      ui.row(
        {
          key: "flip",
          px: 12,
          py: 6,
          radius: 8,
          fill: "control-off",
          onPress() {
            flips += 1;
            revealed = !revealed;
          },
        },
        ["Flip placeholder card"],
      ),
      ui.text(`flips: ${flips}`, { opacity: 0.6 }),
    ]);
  },
};
