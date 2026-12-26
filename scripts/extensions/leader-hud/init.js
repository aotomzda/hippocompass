// Reference opt-in PsychoScript extension: live leader-key prefix & completions HUD.
// Mount via `--extensions scripts/extensions`.
const input = require("@app/input");
const overlays = require("@app/overlays");
const ui = require("@rune/ui");

const OVERLAY_ID = "ext.leader-hud";

function buildHud(ev) {
  const comps = Array.isArray(ev.completions) ? ev.completions : [];
  const w = 260;
  const h = 36 + comps.length * 22;
  const children = [
    ui.box({
      key: "panel",
      pin: { left: 0, top: 0 },
      w,
      h,
      radius: 8,
      fill: "#1e222a",
      border: "#4b5563",
      borderWidth: 1,
    }, []),
    ui.text("Leader: " + ev.prefix, {
      key: "prefix",
      pin: { left: 12, top: 10 },
      color: "#93c5fd",
    }),
  ];
  for (let i = 0; i < comps.length; i += 1) {
    const c = comps[i];
    const line = c.key + " -> " + (c.isPrefix ? "+" : c.command);
    children.push(
      ui.text(line, {
        key: "c." + i,
        pin: { left: 14, top: 34 + i * 22 },
        color: "#e5e7eb",
      })
    );
  }
  return ui.box({ key: "root" }, children);
}

exports.enter = function() {
  input.onLeaderChange("onLeader");
};

exports.onLeader = function(ev) {
  if (!ev || !ev.prefix) {
    overlays.close(OVERLAY_ID);
    return;
  }
  overlays.open(OVERLAY_ID, {
    anchorX: 16,
    anchorY: 16,
    modal: false,
    blocksInput: false,
    zOrder: 80,
    surface: buildHud(ev),
  });
};
