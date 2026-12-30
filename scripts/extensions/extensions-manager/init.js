// Reference opt-in PsychoScript extension: in-app manager for config-driven extensions.
// Mount via `--extensions scripts/extensions` (or a local `extensions` entry in `config.json`).
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const config = require("@app/config");
const camera = require("@app/camera");
const ui = require("@rune/ui");

const OVERLAY_ID = "ext.extensions-manager";
const PANEL_W = 420;
const PANEL_H = 420;

let isOpen = false;
let addId = "";
let addSource = "local";
let addPath = "";
let addRepo = "";
let addRef = "main";
let addStatus = "";
let cfgConn = null;
let vpConn = null;

function readExtensions() {
  try {
    const raw = config.get();
    const parsed = typeof raw === "string" ? JSON.parse(raw) : raw;
    if (parsed && Array.isArray(parsed.extensions)) return parsed.extensions;
  } catch (_e) {}
  return [];
}

function cmdSucceeded(res) {
  return res === true || !!(res && res.ok);
}

function persistToggle(id, enabled) {
  const res = cmds.run("extensions.toggle", { id, enabled });
  if (!cmdSucceeded(res)) {
    addStatus = "Failed to toggle: " + id;
    renderPanel();
    return false;
  }
  addStatus = (enabled ? "Enabling " : "Disabling ") + id;
  renderPanel();
  return true;
}

function persistRemove(id) {
  const res = cmds.run("extensions.remove", { id });
  if (!cmdSucceeded(res)) {
    addStatus = "Failed to remove: " + id;
    renderPanel();
    return false;
  }
  addStatus = "Removing " + id;
  renderPanel();
  return true;
}

function persistAdd(spec) {
  const res = cmds.run("extensions.add", spec);
  if (!cmdSucceeded(res)) {
    addStatus = "Failed to add: " + (res && res.error ? res.error : spec.id);
    renderPanel();
    return false;
  }
  return true;
}

function closePanel() {
  isOpen = false;
  overlays.close(OVERLAY_ID);
}

function buildRow(ext) {
  const id = ext && typeof ext.id === "string" ? ext.id : "";
  const enabled = !!(ext && ext.enabled);
  const srcLabel = ext && ext.source ? ext.source : "local";
  const detail =
    srcLabel === "github" && ext && ext.repo
      ? srcLabel + " · " + ext.repo + (ext.ref ? "@" + ext.ref : "")
      : srcLabel + (ext && ext.path ? " · " + ext.path : "");
  return ui.row(
    {
      key: "ext.row." + id,
      w: "fill",
      gap: 6,
      align: "center",
      justify: "between",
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
        ui.text(detail, { color: "$muted", size: 10 }),
      ]),
      ui.row({ key: "ext.actions." + id, gap: 4, align: "center" }, [
        ui.kitButton({
          key: "ext.toggle." + id,
          label: enabled ? "Disable" : "Enable",
          size: "sm",
          kind: enabled ? "secondary" : "primary",
          onPress: () => {
            persistToggle(id, !enabled);
          },
        }),
        ui.kitButton({
          key: "ext.remove." + id,
          label: "Remove",
          size: "sm",
          kind: "danger",
          onPress: () => {
            persistRemove(id);
          },
        }),
      ]),
    ]
  );
}

function buildAddForm() {
  return ui.col(
    {
      key: "ext.add",
      w: "fill",
      gap: 6,
      pad: 8,
      radius: 8,
      fill: "$surface.raised",
      border: "$border",
      borderWidth: 1,
    },
    [
      ui.text("Add extension", { color: "$text", size: 12, face: "semibold" }),
      ui.input({
        key: "ext.add.id",
        value: addId,
        placeholder: "id",
        w: "fill",
        h: 26,
        onChange: (v) => {
          addId = typeof v === "string" ? v : "";
        },
      }),
      ui.row({ key: "ext.add.src", w: "fill", gap: 6 }, [
        ui.kitButton({
          key: "ext.add.src.local",
          label: "Local",
          size: "sm",
          kind: addSource === "local" ? "primary" : "secondary",
          onPress: () => {
            addSource = "local";
            renderPanel();
          },
        }),
        ui.kitButton({
          key: "ext.add.src.gh",
          label: "GitHub",
          size: "sm",
          kind: addSource === "github" ? "primary" : "secondary",
          onPress: () => {
            addSource = "github";
            renderPanel();
          },
        }),
      ]),
      addSource === "local"
        ? ui.input({
            key: "ext.add.path",
            value: addPath,
            placeholder: "path (e.g. scripts/extensions/composer)",
            w: "fill",
            h: 26,
            onChange: (v) => {
              addPath = typeof v === "string" ? v : "";
            },
          })
        : ui.col({ key: "ext.add.gh", w: "fill", gap: 4 }, [
            ui.input({
              key: "ext.add.repo",
              value: addRepo,
              placeholder: "owner/repo",
              w: "fill",
              h: 26,
              onChange: (v) => {
                addRepo = typeof v === "string" ? v : "";
              },
            }),
            ui.input({
              key: "ext.add.ref",
              value: addRef,
              placeholder: "ref (default main)",
              w: "fill",
              h: 26,
              onChange: (v) => {
                addRef = typeof v === "string" ? v : "main";
              },
            }),
          ]),
      ui.kitButton({
        key: "ext.add.submit",
        label: "Add",
        kind: "primary",
        size: "sm",
        onPress: () => {
          const id = addId.trim();
          if (!id) {
            addStatus = "Enter an extension id.";
            renderPanel();
            return;
          }
          const spec = { id, source: addSource, enabled: true };
          if (addSource === "local") {
            const p = addPath.trim();
            if (!p) {
              addStatus = "Enter a local script directory path.";
              renderPanel();
              return;
            }
            spec.path = p;
          } else {
            const r = addRepo.trim();
            if (!r) {
              addStatus = "Enter a GitHub repository (owner/repo).";
              renderPanel();
              return;
            }
            spec.repo = r;
            spec.ref = addRef.trim() || "main";
          }
          if (!persistAdd(spec)) return;
          addStatus = "Queued: " + spec.id;
          addId = "";
          addPath = "";
          addRepo = "";
          addRef = "main";
          renderPanel();
        },
      }),
      addStatus ? ui.text(addStatus, { color: "$muted", size: 10 }) : ui.box({ w: 1, h: 1 }, []),
    ]
  );
}

function renderPanel() {
  if (!isOpen) return;
  const exts = readExtensions();
  const rows =
    exts.length === 0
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
        ui.row({ key: "ext.hdr", w: "fill", align: "center", justify: "between" }, [
          ui.text("Extensions Manager", { color: "$text", size: 14, face: "semibold" }),
          ui.kitButton({ key: "ext.close", label: "×", size: "sm", kind: "ghost", onPress: () => closePanel() }),
        ]),
        ui.scroll({ key: "ext.list", w: "fill", h: 180, gap: 6 }, rows),
        ui.divider({ key: "ext.div", orientation: "horizontal" }),
        buildAddForm(),
      ]
    ),
  });
}

function onToggle() {
  isOpen = !isOpen;
  if (isOpen) renderPanel();
  else closePanel();
}

exports.enter = function () {
  cmds.register("extensions.manager.toggle", "onToggle");
  cmds.register("extensions.manager.close", "onClose");
  slots.contribute({
    slot: "menu.main",
    id: "extensions-manager.toggle",
    label: "Extensions Manager",
    command: "extensions.manager.toggle",
    order: 25,
  });
  if (config.changed && typeof config.changed.Connect === "function") {
    cfgConn = config.changed.Connect(() => {
      if (isOpen) renderPanel();
    });
  }
  if (camera.viewportChanged && typeof camera.viewportChanged.Connect === "function") {
    vpConn = camera.viewportChanged.Connect(() => {
      if (isOpen) renderPanel();
    });
  }
  if (isOpen) renderPanel();
};

exports.exit = function () {
  if (cfgConn && typeof cfgConn.Disconnect === "function") cfgConn.Disconnect();
  cfgConn = null;
  if (vpConn && typeof vpConn.Disconnect === "function") vpConn.Disconnect();
  vpConn = null;
  closePanel();
};

exports.saveHotState = function () {
  return {
    isOpen,
    addId,
    addSource,
    addPath,
    addRepo,
    addRef,
    addStatus,
  };
};

exports.loadHotState = function (saved) {
  if (!saved || typeof saved !== "object") return;
  if (typeof saved.isOpen === "boolean") isOpen = saved.isOpen;
  if (typeof saved.addId === "string") addId = saved.addId;
  if (saved.addSource === "local" || saved.addSource === "github") addSource = saved.addSource;
  if (typeof saved.addPath === "string") addPath = saved.addPath;
  if (typeof saved.addRepo === "string") addRepo = saved.addRepo;
  if (typeof saved.addRef === "string") addRef = saved.addRef;
  if (typeof saved.addStatus === "string") addStatus = saved.addStatus;
};

exports.onToggle = onToggle;
exports.onClose = closePanel;
