// Hippocompass Milestone 1 proof content (plain @rune/ui, mounted as a world content unit).
// Everything is positioned in world coordinates under the host camera transform; the host
// provides @app/camera and @app/config, renders the surface above the grid, and handles hot
// reload + config changes without touching this file.
const ui = require("@rune/ui");
const camera = require("@app/camera");
const config = require("@app/config");

const DEFAULT_LABEL = "Hippocompass";
const DEFAULT_ACCENT = "#4ade80";
const DEFAULT_SPIN_SECONDS = 4;

const HOLD_MS = 350;
const HOLD_CANCEL_POINTS = 6;
// Finite workspace hold surface half-extent in world units. Content scripts have no global
// pointer hook, so primary holds are captured only within this +/-1,000,000 world range.
const SURFACE_HALF = 1000000;
const PRESS_LEFT = -48;
const PRESS_TOP = 10;

// Placeholder menu metrics in screen points; at open time they are divided by the camera zoom
// so the menu has the same on-screen size at any zoom, then clamped to the visible workspace.
const MENU_WIDTH_PT = 190;
const MENU_HEIGHT_PT = 84;
const MENU_PAD_PT = 8;
const MENU_GAP_PT = 6;
const MENU_ITEM_HEIGHT_PT = (MENU_HEIGHT_PT - 2 * MENU_PAD_PT - MENU_GAP_PT) / 2;
const MENU_RADIUS_PT = 8;
const MENU_ITEM_RADIUS_PT = 6;
const MENU_BORDER_PT = 1;
const MENU_TEXT_PT = 13;
const MENU_MARGIN_PT = 8;
const MENU_OFFSET_PT = 12;

let presses = 0;
let hold = null;
let holdToken = 0;
let menu = null;
let suppressPress = false;

function isFiniteNumber(value) {
  return typeof value === "number" && isFinite(value);
}

function isHexColor(s) {
  if (typeof s !== "string") return false;
  if (s.length !== 7 && s.length !== 9) return false;
  if (s[0] !== "#") return false;
  for (let i = 1; i < s.length; i += 1) {
    const c = s[i];
    const digit = c >= "0" && c <= "9";
    const lower = c >= "a" && c <= "f";
    const upper = c >= "A" && c <= "F";
    if (!digit && !lower && !upper) return false;
  }
  return true;
}

function sanitize(raw) {
  let label = DEFAULT_LABEL;
  let accent = DEFAULT_ACCENT;
  let spinSeconds = DEFAULT_SPIN_SECONDS;
  if (raw && typeof raw === "object") {
    const proof = raw.proof;
    if (proof && typeof proof === "object") {
      if (typeof proof.label === "string" && proof.label.length > 0) {
        label = proof.label.slice(0, 80);
      }
      if (isHexColor(proof.accent)) {
        accent = proof.accent;
      }
      if (typeof proof.spinSeconds === "number" && isFinite(proof.spinSeconds) && proof.spinSeconds > 0) {
        spinSeconds = Math.min(60, Math.max(0.25, proof.spinSeconds));
      }
    }
  }
  return { label, accent, spinSeconds };
}

let settings = sanitize(config.get());

config.changed.Connect((next) => {
  settings = sanitize(next);
});

function clearHold() {
  if (hold) {
    if (hold.timer !== null) clearTimeout(hold.timer);
    hold = null;
  }
}

function openMenuAt(pointerX, pointerY) {
  const info = camera.get();
  const zoom = info && isFiniteNumber(info.zoom) && info.zoom > 0 ? info.zoom : 1;
  const w = MENU_WIDTH_PT / zoom;
  const h = MENU_HEIGHT_PT / zoom;
  const margin = MENU_MARGIN_PT / zoom;
  const offset = MENU_OFFSET_PT / zoom;
  let left = pointerX + offset;
  let top = pointerY + offset;
  const visible = info && info.visibleWorld;
  if (
    visible &&
    isFiniteNumber(visible.x) &&
    isFiniteNumber(visible.y) &&
    isFiniteNumber(visible.w) &&
    isFiniteNumber(visible.h)
  ) {
    // Keep the menu inside the visible world with a screen-constant margin; if it is larger
    // than the visible bounds, center it instead of clamping to an inverted range.
    const minLeft = visible.x + margin;
    const maxLeft = visible.x + visible.w - margin - w;
    if (minLeft > maxLeft) {
      left = visible.x + (visible.w - w) / 2;
    } else {
      left = Math.min(maxLeft, Math.max(minLeft, left));
    }
    const minTop = visible.y + margin;
    const maxTop = visible.y + visible.h - margin - h;
    if (minTop > maxTop) {
      top = visible.y + (visible.h - h) / 2;
    } else {
      top = Math.min(maxTop, Math.max(minTop, top));
    }
  }
  return { left, top, w, h, zoom };
}

function beginHold(worldX, worldY, fromPress) {
  clearHold();
  // A new primary press closes any open menu and starts a fresh hold cycle.
  menu = null;
  suppressPress = false;
  holdToken += 1;
  const token = holdToken;
  hold = { token, timer: null, x: worldX, y: worldY, fromPress };
  hold.timer = setTimeout(() => {
    if (!hold || hold.token !== token) return;
    hold.timer = null;
    menu = openMenuAt(hold.x, hold.y);
    if (fromPress) suppressPress = true;
  }, HOLD_MS);
}

// Shared primary-button hold handler for proof.surface and proof.press. Drag e.x/e.y are
// element-local layout/world coordinates, so pointer world = element origin + (e.x, e.y);
// e.dx/e.dy are cumulative window points used for the 6pt cancel threshold.
function handleHoldDrag(e, originX, originY, fromPress) {
  if (!e) return;
  if (e.phase === "down") {
    beginHold(originX + e.x, originY + e.y, fromPress);
    return;
  }
  if (!hold) return;
  if (e.phase === "move") {
    if (hold.timer !== null) {
      const dx = isFiniteNumber(e.dx) ? e.dx : 0;
      const dy = isFiniteNumber(e.dy) ? e.dy : 0;
      if (dx * dx + dy * dy > HOLD_CANCEL_POINTS * HOLD_CANCEL_POINTS) {
        clearHold();
        return;
      }
      hold.x = originX + e.x;
      hold.y = originY + e.y;
    }
    return;
  }
  if (e.phase === "up") {
    // Early release or cancellation drops the pending timer; an opened menu stays open.
    clearHold();
  }
}

function onSurfaceDrag(e) {
  handleHoldDrag(e, -SURFACE_HALF, -SURFACE_HALF, false);
}

function onPressDrag(e) {
  handleHoldDrag(e, PRESS_LEFT, PRESS_TOP, true);
}

function renderMenu(open, accent, panel, ink) {
  const zoom = open.zoom;
  const pad = MENU_PAD_PT / zoom;
  const gap = MENU_GAP_PT / zoom;
  const itemH = MENU_ITEM_HEIGHT_PT / zoom;
  const innerW = open.w - 2 * pad;
  const itemRadius = MENU_ITEM_RADIUS_PT / zoom;
  const borderWidth = MENU_BORDER_PT / zoom;
  const textSize = MENU_TEXT_PT / zoom;
  const itemFill = ui.hex("#1e293b");

  function item(key, label, top, logLine) {
    return ui.box(
      {
        key,
        role: "button",
        label,
        pin: { left: pad, top },
        w: innerW,
        h: itemH,
        radius: itemRadius,
        fill: itemFill,
        border: accent,
        borderWidth,
        align: "center",
        justify: "center",
        onPress() {
          console.log(logLine);
          clearHold();
          menu = null;
        },
      },
      [ui.text(label, { size: textSize, weight: "semibold", color: ink })],
    );
  }
  return ui.box(
    {
      key: "proof.menu",
      role: "group",
      pin: { left: open.left, top: open.top },
      w: open.w,
      h: open.h,
      radius: MENU_RADIUS_PT / zoom,
      fill: panel,
      border: accent,
      borderWidth,
      onPress() {},
    },
    [
      item("proof.menu.item1", "Placeholder item 1", pad, "proof:menu:item1"),
      item("proof.menu.item2", "Placeholder item 2", pad + itemH + gap, "proof:menu:item2"),
    ],
  );
}

function render(view) {
  settings = sanitize(config.get());
  const accent = ui.hex(settings.accent);
  const panel = ui.hex("#0f172a");
  const ink = ui.hex("#f8fafc");
  const world = [
    ui.box({
      key: "proof.surface",
      role: "none",
      pin: { left: -SURFACE_HALF, top: -SURFACE_HALF },
      w: 2 * SURFACE_HALF,
      h: 2 * SURFACE_HALF,
      onDrag: onSurfaceDrag,
    }),
    ui.box({
      key: "proof.card",
      pin: { left: -170, top: -48 },
      w: 340,
      h: 132,
      radius: 16,
      fill: panel,
      border: accent,
      borderWidth: 1,
    }),
    ui.box({
      key: "proof.spinner",
      pin: { left: -132, top: 10 },
      w: 56,
      h: 56,
      radius: 14,
      fill: accent,
      loop: "spin:" + settings.spinSeconds,
    }),
    ui.box(
      {
        key: "proof.press",
        role: "button",
        label: "Press proof",
        pin: { left: PRESS_LEFT, top: PRESS_TOP },
        w: 140,
        h: 56,
        radius: 12,
        fill: accent,
        align: "center",
        justify: "center",
        onDrag: onPressDrag,
        onPress() {
          if (suppressPress) {
            suppressPress = false;
            return;
          }
          presses += 1;
        },
      },
      [ui.text("Press", { size: 16, weight: "semibold", color: panel })],
    ),
    ui.text(settings.label + " \u00b7 presses " + presses, {
      key: "proof.label",
      pin: { left: -132, top: -30 },
      w: 280,
      h: 24,
      size: 17,
      weight: "semibold",
      color: ink,
    }),
  ];
  if (menu) world.push(renderMenu(menu, accent, panel, ink));
  return ui.box({ w: 1, h: 1 }, [
    ui.box({ key: "proof.world", w: 1, h: 1 }, world),
  ]);
}

function enter() {
  console.log("proof:enter");
}

function ready() {
  console.log("proof:ready");
}

function exit() {
  clearHold();
  menu = null;
  suppressPress = false;
  console.log("proof:exit");
}

function saveHotState() {
  return { presses };
}

function loadHotState(saved) {
  if (saved && typeof saved === "object") {
    const count = saved.presses;
    if (typeof count === "number" && isFinite(count) && count >= 0) {
      presses = Math.floor(count);
    }
  }
}

module.exports = {
  render,
  enter,
  ready,
  exit,
  saveHotState,
  loadHotState,
  cameraInfo() {
    return camera.get();
  },
  configInfo() {
    return config.get();
  },
};
