// Hippocompass default workspace controller (loaded from disk; invisible, non-rendering).
//
// This VM is separate from World/content units: it never renders an element or layer, has no
// render/lifecycle/hot-state exports, and is source-polled/hot-reloaded live when its source
// directory changes. It owns the default workspace wheel input policy and talks to the native
// camera only through the narrow @app/camera capability.
const camera = require("@app/camera");
const input = require("@app/input");

const WHEEL_POINTS_PER_ZOOM_UNIT = 200;
const WHEEL_ZOOM_FACTOR_MIN = 0.05;
const WHEEL_ZOOM_FACTOR_MAX = 20;

function finiteNumber(value, fallback) {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
}

// Symmetric exponential mapping: factors for equal opposite deltas are reciprocals, so repeated
// scroll up/down cancels instead of drifting. Non-finite or zero deltas map to 1.
function wheelZoomFactor(dy) {
  if (typeof dy !== "number" || !Number.isFinite(dy)) return 1;
  const factor = Math.exp(dy / WHEEL_POINTS_PER_ZOOM_UNIT);
  return Math.min(
    WHEEL_ZOOM_FACTOR_MAX,
    Math.max(WHEEL_ZOOM_FACTOR_MIN, factor)
  );
}

function onInput(event) {
  if (!event || typeof event !== "object" || event.kind !== "wheel") return;
  if (event.cancelled) return;
  const dx = finiteNumber(event.dx, 0);
  const dy = finiteNumber(event.dy, 0);
  if (dx === 0 && dy === 0) return;

  const mods = event.mods && typeof event.mods === "object" ? event.mods : {};
  const pan =
    Boolean(event.touch) ||
    Boolean(event.precise) ||
    Boolean(mods.shift) ||
    Boolean(mods.alt) ||
    Math.abs(dx) > Math.abs(dy);
  if (pan) {
    camera.panBy(dx, dy);
    return;
  }

  const factor = wheelZoomFactor(dy);
  if (factor === 1) return;
  camera.zoomAt(event.x, event.y, factor);
}

input.events.Connect(onInput);
