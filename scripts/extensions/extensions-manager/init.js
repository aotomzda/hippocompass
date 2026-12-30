// Reference opt-in PsychoScript extension: in-app manager for config-driven extensions.
// Mount via `--extensions scripts/extensions`.
const cmds = require("@app/commands");
const overlays = require("@app/overlays");
const config = require("@app/config");
const camera = require("@app/camera");
const ui = require("@rune/ui");

const OVERLAY_ID = "ext.extensions-manager";
const PANEL_W = 420;
const PANEL_H = 420;

let isOpen = false;
let anchorX = 120;
let anchorY = 80;

function readExtensions() {
  try {
    const raw = config.get();
    const parsed = typeof raw === "string" ? JSON.parse(raw) : raw;
    if (parsed && Array.isArray(parsed.extensions)) return parsed.extensions;
  } catch (_e) {}
  return [];
}

function persistToggle(id, enabled) {
  cmds.run("extensions.toggle", { id, enabled });
}

function persistRemove(id) {
  cmds.run("extensions.remove", { id });
}

function persistAdd(spec) {
  cmds.run("extensions.add", spec);
}

function closePanel() {
  isOpen = false;
  overlays.close(OVERLAY_ID);
}

function buildRow(ext) {
  const id = ext && typeof ext.id === "string" ? ext.id : "";
  const enabled = !!(ext && ext.enabled);
  return ui.row(
    {
      key: "ext.row." + id,
      w: "fill",
      gap: 6,
      align: "center",
      justify: "space-between",
      padX: 6,
      padY: 4,
      radius: 6,
      fill: enabled ? "$surface.raised" : "$surface.base",
      border: "$border",
      borderWidth: 1,
    },
    [
      ui.col({ key: "ext.info." + id, w: "fill", gap: 2 }, [
        ui.text(id, { color: "$text", size: 12, face: "semibold" }),
        ui.text(
          (ext && ext.source ? ext.source : "local") +
            (ext && ext.source === "github" && ext.repo ? " · " + ext.repo : ""),
          { color: "$muted", size: 10 }
        ),
      ]),
      ui.row({ key: "ext.actions." + id, gap: 4, align: "center" }, [
        ui.kitButton({
          key: "ext.toggle." + id,
          label: enabled ? "Disable" : "Enable",
          size: "sm",
          kind: enabled ? "secondary" : "primary",
          onPress: () => {
            persistToggle(id, !enabled);
            setTimeout(() => renderPanel(), 250);
          },
        }),
        ui.kitButton({
          key: "ext.remove." + id,
          label: "Remove",
          size: "sm",
          kind: "danger",
          onPress: () => {
            persistRemove(id);
            setTimeout(() => renderPanel(), 250);
          },
        }),
      ]),
    ]
  );
}

let addId = "";
let addSource = "local";
let addPath = "";
let addRepo = "";
let addRef = "main";
let addStatus = "";

function buildAddForm() {
  return ui.col({ key: "ext.add", w: "fill", gap: 6, pad: 8, radius: 8, fill: "$surface.raised", border: "$border", borderWidth: 1 }, [
    ui.text("Add extension", { color: "$text", size: 12, face: "semibold" }),
    ui.input({ key: "ext.add.id", value: addId, placeholder: "id", w: "fill", h: 26, onChange: (v) => { addId = typeof v === "string" ? v : ""; } }),
    ui.row({ key: "ext.add.src", w: "fill", gap: 6 }, [
      ui.kitButton({ key: "ext.add.src.local", label: "Local", size: "sm", kind: addSource === "local" ? "primary" : "secondary", onPress: () => { addSource = "local"; renderPanel(); } }),
      ui.kitButton({ key: "ext.add.src.gh", label: "GitHub", size: "sm", kind: addSource === "github" ? "primary" : "secondary", onPress: () => { addSource = "github"; renderPanel(); } }),
    ]),
    addSource === "local"
      ? ui.input({ key: "ext.add.path", value: addPath, placeholder: "path (e.g. scripts/extensions/composer)", w: "fill", h: 26, onChange: (v) => { addPath = typeof v === "string" ? v : ""; } })
      : ui.col({ key: "ext.add.gh", w: "fill", gap: 4 }, [
          ui.input({ key: "ext.add.repo", value: addRepo, placeholder: "owner/repo", w: "fill", h: 26, onChange: (v) => { addRepo = typeof v === "string" ? v : ""; } }),
          ui.input({ key: "ext.add.ref", value: addRef, placeholder: "ref (default main)", w: "fill", h: 26, onChange: (v) => { addRef = typeof v === "string" ? v : "main"; } }),
        ]),
    ui.kitButton({
      key: "ext.add.submit",
      label: "Add",
      kind: "primary",
      size: "sm",
      onPress: () => {
        const spec = { id: addId.trim(), source: addSource, enabled: true };
        if (addSource === "local") spec.path = addPath.trim();
        else { spec.repo = addRepo.trim(); spec.ref = addRef.trim() || "main"; }
        persistAdd(spec);
        addStatus = "Queued: " + spec.id;
        addId = "";
        addPath = "";
        addRepo = "";
        addRef = "main";
        setTimeout(() => renderPanel(), 250);
      },
    }),
    addStatus ? ui.text(addStatus, { color: "$muted", size: 10 }) : ui.box({ w: 1, h: 1 }, []),
  ]);
}

function renderPanel() {
  if (!isOpen) return;
  const exts = readExtensions();
  const rows = exts.length === 0
    ? [ui.text("No configured extensions. Use the form below to add one.", { color: "$muted", size: 11 })]
    : exts.map(buildRow);
  const vp = camera.get() || {};
  const left = Math.max(12, (vp.viewportWidth || 960) - PANEL_W - 12);
  const top = Math.max(12, Math.round(((vp.viewportHeight || 640) - PANEL_H) * 0.5));
  overlays.open(OVERLAY_ID, {
    anchorX: left,
    anchorY: top,
    modal: false,
    blocksInput: false,
    zOrder: 56,
    surface: ui.col(
      {
        key: "ext.panel",
        pin: { left: 0, top: 0 },
        w: PANEL_W,
        h: PANEL_H,
        pad: 10,
        gap: 8,
        radius: 12,
        fill: "$surface.overlay",
        border: "$border",
        borderWidth: 1,
        mouseFilter: "stop",
        shadow: { blur: 16, dy: 5, alpha: 0.36 },
      },
      [
        ui.row({ key: "ext.hdr", w: "fill", align: "center", justify: "space-between" }, [
          ui.text("Extensions Manager", { color: "$text", size: 14, face: "semibold" }),
          ui.kitButton({ key: "ext.close", label: "×", size: "sm", kind: "ghost", onPress: () => closePanel() }),        ]),
        ui.scroll({ key: "ext.list", w: "fill", h: 180, gap: 6 }, rows),
        ui.divider({ key: "ext.div", orientation: "horizontal" }),
        buildAddForm(),
      ]
    ),
  });
}

exports.enter = function () {
  cmds.register("extensions.manager.toggle", "onToggle");
  cmds.register("extensions.manager.close", "onClose");
};
exports.onToggle = function () {
  isOpen = !isOpen;
  if (isOpen) renderPanel();
  else closePanel();
};

exports.onClose = closePanel;