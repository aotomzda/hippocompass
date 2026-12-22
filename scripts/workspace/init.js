// Hippocompass default workspace controller (embedded at build time; invisible, non-rendering).
//
// This VM is separate from World/content units: it never renders an element or layer, has no
// render/lifecycle exports, and is not hot-reloaded. It owns the default workspace wheel input
// policy and talks to the native camera only through the narrow @app/camera capability.
const camera = require("@app/camera");
const input = require("@app/input");

const WHEEL_POINTS_PER_ZOOM_UNIT = 200;
const WHEEL_ZOOM_FACTOR_MIN = 0.05;
const WHEEL_ZOOM_FACTOR_MAX = 20;

function finiteNumber(value, fallback) {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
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

  const factor = Math.min(
    WHEEL_ZOOM_FACTOR_MAX,
    Math.max(WHEEL_ZOOM_FACTOR_MIN, 1 + dy / WHEEL_POINTS_PER_ZOOM_UNIT)
  );
  if (factor === 1) return;
  camera.zoomAt(event.x, event.y, factor);
}

input.events.Connect(onInput);
