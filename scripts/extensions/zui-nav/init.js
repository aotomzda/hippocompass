// Opt-in ZUI navigation safeguard extension: frame breadcrumbs, scale indicator,
// quick recovery controls (Parent / Fit / Home), and clickable off-screen landmarks.
const camera = require("@app/camera");
const overlays = require("@app/overlays");
const ui = require("@rune/ui");

const OVERLAY_ID = "zui-nav.bar";
const LANDMARKS_OVERLAY_ID = "zui-nav.landmarks";

let lastKey = "";
let vpSub = null;
let lastState = null;

function formatZoom(z) {
  const pct = (typeof z === "number" && isFinite(z) ? z : 1) * 100;
  if (pct >= 100) return Math.round(pct) + "%";
  if (pct >= 1) return pct.toFixed(1).replace(/\.0$/, "") + "%";
  if (pct >= 0.01) return pct.toFixed(2).replace(/0+$/, "").replace(/\.$/, "") + "%";
  return pct.toFixed(4).replace(/0+$/, "").replace(/\.$/, "") + "%";
}

function formatNavScale(st) {
  if (st && typeof st.depthExp === "number" && st.depthExp !== 0 && typeof st.scaleLabel === "string" && st.scaleLabel.length > 0) {
    return st.scaleLabel;
  }
  return formatZoom(st && st.localZoom !== undefined ? st.localZoom : st && st.zoom);
}

function buildStateKey(st) {
  const crumbs = Array.isArray(st.breadcrumbs) ? st.breadcrumbs : [];
  const lms = Array.isArray(st.landmarks) ? st.landmarks : [];
  let ck = "";
  for (let i = 0; i < crumbs.length; i += 1) {
    ck += (i > 0 ? ">" : "") + (crumbs[i].id || 0) + ":" + (crumbs[i].label || "");
  }
  let lk = "";
  for (let i = 0; i < lms.length; i += 1) {
    lk += (i > 0 ? "," : "") + (lms[i].id || "") + "@" + Math.round(lms[i].distancePx || 0);
  }
  return ck + "|" + formatNavScale(st) + "|" + lk;
}

function renderBar(st) {
  const crumbs = Array.isArray(st.breadcrumbs) && st.breadcrumbs.length > 0
    ? st.breadcrumbs
    : [{ id: 1, key: "root", label: "Root", scale: 1 }];
  const zoomLabel = formatNavScale(st);
  const children = [];

  for (let i = 0; i < crumbs.length; i += 1) {
    const c = crumbs[i];
    if (i > 0) {
      children.push(ui.text("zui-nav.sep." + i, "›", {
        size: 11,
        color: "$textMuted",
        mouseFilter: "ignore",
      }));
    }
    const isCurrent = i === crumbs.length - 1;
    children.push(ui.button("zui-nav.crumb." + c.id, String(c.label || "Frame"), {
      variant: isCurrent ? "primary" : "ghost",
      onClick() {
        if (c.id === 1) {
          camera.jumpToRoot();
        } else {
          camera.enterFrame(c.id, { fit: false });
        }
        renderAll(camera.get());
      },
    }));
  }

  children.push(ui.text("zui-nav.zoom", "· " + zoomLabel, {
    size: 11,
    color: "$textMuted",
    mouseFilter: "ignore",
  }));

  if (crumbs.length > 1) {
    children.push(ui.button("zui-nav.parent", "Parent", {
      variant: "ghost",
      onClick() {
        camera.jumpToParent();
        renderAll(camera.get());
      },
    }));
  }

  children.push(ui.button("zui-nav.fit", "Fit", {
    variant: "ghost",
    onClick() {
      camera.zoomToFit();
    },
  }));

  children.push(ui.button("zui-nav.home", "Home", {
    variant: "ghost",
    onClick() {
      camera.jumpToRoot();
      renderAll(camera.get());
    },
  }));

  const root = ui.row("zui-nav.root", children, {
    gap: 6,
    padding: 6,
    radius: 999,
    align: "center",
    fill: "$surfaceRaised",
    border: "$border",
    mouseFilter: "stop",
  });

  overlays.open({
    id: OVERLAY_ID,
    anchor: "top",
    modal: false,
    blocksInput: false,
    priority: 15,
    render() {
      return ui.column("zui-nav.wrap", [root], {
        padding: 10,
        align: "center",
        mouseFilter: "ignore",
      });
    },
  });
}

function renderLandmarks(st) {
  const lms = Array.isArray(st.landmarks) ? st.landmarks.slice(0, 4) : [];
  if (lms.length === 0) {
    overlays.close(LANDMARKS_OVERLAY_ID);
    return;
  }
  const chips = [];
  for (let i = 0; i < lms.length; i += 1) {
    const lm = lms[i];
    const arrow = Math.abs(lm.dirX || 0) >= Math.abs(lm.dirY || 0)
      ? ((lm.dirX || 0) >= 0 ? "→" : "←")
      : ((lm.dirY || 0) >= 0 ? "↓" : "↑");
    const dist = Math.round(lm.distancePx || 0);
    chips.push(ui.button("zui-nav.lm." + i, arrow + " " + String(lm.label || lm.kind) + " (" + dist + "px)", {
      variant: "ghost",
      onClick() {
        if ((lm.w || 0) > 0 || (lm.h || 0) > 0) {
          camera.focusBounds(lm.x || 0, lm.y || 0, lm.w || 0, lm.h || 0, 64);
        } else {
          camera.focusPoint(lm.x || 0, lm.y || 0);
        }
        renderAll(camera.get());
      },
    }));
  }
  overlays.open({
    id: LANDMARKS_OVERLAY_ID,
    anchor: "bottom",
    modal: false,
    blocksInput: false,
    priority: 14,
    render() {
      return ui.row("zui-nav.lm.wrap", chips, {
        gap: 6,
        padding: 8,
        align: "center",
        mouseFilter: "ignore",
      });
    },
  });
}

function renderAll(st) {
  if (!st || typeof st !== "object") return;
  lastState = st;
  const key = buildStateKey(st);
  if (key === lastKey) return;
  lastKey = key;
  renderBar(st);
  renderLandmarks(st);
}

exports.enter = function enter() {
  lastKey = "";
  renderAll(camera.get());
  if (!vpSub && camera.viewportChanged && typeof camera.viewportChanged.Connect === "function") {
    vpSub = camera.viewportChanged.Connect(function onVp(st) {
      renderAll(st);
    });
  }
};

exports.exit = function exit() {
  if (vpSub && typeof vpSub.Disconnect === "function") {
    vpSub.Disconnect();
    vpSub = null;
  }
  overlays.close(OVERLAY_ID);
  overlays.close(LANDMARKS_OVERLAY_ID);
  lastKey = "";
  lastState = null;
};

exports.saveHotState = function saveHotState() {
  return { hasState: !!lastState };
};

exports.loadHotState = function loadHotState() {};
