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
    if (parsed && Array.isArray(parsed.extensions)) {
      return parsed.extensions.filter((e) => e && typeof e === "object");
    }
  } catch (_e) {}
  return [];
}

function readExtensionStatuses() {
  if (!config || typeof config.extensionStatus !== "function") return {};
  try {
    const raw = config.extensionStatus();
    const parsed = typeof raw === "string" ? JSON.parse(raw) : raw;
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) return parsed;
  } catch (_e) {}
  return {};
}

function truncateText(s, maxLen) {
  if (typeof s !== "string") return "";
  return s.length > maxLen ? s.slice(0, maxLen - 1) + "…" : s;
}

function isValidExtId(id) {
  return /^[A-Za-z0-9._-]+$/.test(id);
}

function isSafeLocalPath(p) {
  if (!p || p.charAt(0) === "/" || p.charAt(0) === "\\") return false;
  if (p.length >= 2 && p.charAt(1) === ":") return false;
  const segs = p.split(/[\\/]/);
  for (let i = 0; i < segs.length; i += 1) {
    if (segs[i] === "." || segs[i] === "..") return false;
  }
  return true;
}

function isValidGithubRepo(repo) {
  let raw = repo;
  if (repo.indexOf("https://github.com/") === 0) {
    raw = repo.slice(19);
  } else if (repo.indexOf("://") >= 0 || repo.indexOf("git@") === 0 || repo.charAt(0) === "-" || repo.indexOf(":") >= 0) {
    return false;
  }
  if (!raw || raw.indexOf("?") >= 0 || raw.indexOf("#") >= 0 || raw.indexOf("\\") >= 0) return false;
  const parts = raw.split("/");
  if (parts.length !== 2) return false;
  const owner = parts[0];
  let name = parts[1];
  if (name.length > 4 && name.slice(name.length - 4) === ".git") name = name.slice(0, name.length - 4);
  const segOk = (s) => s && s !== "." && s !== ".." && s.charAt(0) !== "-" && /^[A-Za-z0-9._-]+$/.test(s);
  return segOk(owner) && segOk(name);
}

function isValidGithubRef(refName) {
  if (!refName) return true;
  if (refName.length > 128) return false;
  if (refName.charAt(0) === "-" || refName.charAt(0) === "/" || refName.charAt(0) === ".") return false;
  const last = refName.charAt(refName.length - 1);
  if (last === "/" || last === ".") return false;
  if (refName.indexOf("..") >= 0 || refName.indexOf("//") >= 0) return false;
  return /^[A-Za-z0-9._/-]+$/.test(refName);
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

function persistRetry(id) {
  const res = cmds.run("extensions.retry", { id });
  if (!cmdSucceeded(res)) {
    addStatus = "Failed to retry: " + id;
    renderPanel();
    return false;
  }
  addStatus = "Retrying " + id + "…";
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

function buildRow(ext, idx, statuses) {
  const id = ext && typeof ext.id === "string" ? ext.id : "";
  const rowKey = id ? id : "idx-" + idx;
  const enabled = !!(ext && ext.enabled);
  const srcLabel = ext && ext.source ? ext.source : "local";
  const detail =
    srcLabel === "github" && ext && ext.repo
      ? srcLabel + " · " + ext.repo + (ext.ref ? "@" + ext.ref : "")
      : srcLabel + (ext && ext.path ? " · " + ext.path : "");
  const st = id && statuses && statuses[id] && typeof statuses[id] === "object" ? statuses[id] : null;
  const state = st && typeof st.state === "string" ? st.state : enabled ? "ready" : "disabled";
  let statusLine = "";
  let statusColor = "$muted";
  if (state === "disabled") {
    statusLine = "disabled";
  } else if (state === "queued") {
    statusLine = "queued…";
  } else if (state === "fetching") {
    statusLine = "fetching (" + (st && typeof st.stage === "string" && st.stage ? st.stage : "cloning") + ")…";
    statusColor = "$accent";
  } else if (state === "failed") {
    statusLine = "failed: " + truncateText(st && typeof st.error === "string" ? st.error : "fetch error", 64);
    statusColor = "$danger";
  } else if (srcLabel === "github") {
    statusLine = "ready";
    statusColor = "$ok";
  }
  const infoChildren = [
    ui.text(id || "(invalid entry)", { color: "$text", size: 12, face: "semibold" }),
    ui.text(detail, { color: "$muted", size: 10 }),
  ];
  if (statusLine) {
    infoChildren.push(ui.text(statusLine, { color: statusColor, size: 10 }));
  }
  const actionChildren = [];
  if (enabled && srcLabel === "github" && state === "failed") {
    actionChildren.push(
      ui.kitButton({
        key: "ext.retry." + rowKey,
        label: "Retry",
        size: "sm",
        kind: "primary",
        onPress: () => {
          if (id) persistRetry(id);
        },
      })
    );
  }
  actionChildren.push(
    ui.kitButton({
      key: "ext.toggle." + rowKey,
      label: enabled ? "Disable" : "Enable",
      size: "sm",
      kind: enabled ? "secondary" : "primary",
      onPress: () => {
        if (id) persistToggle(id, !enabled);
      },
    }),
    ui.kitButton({
      key: "ext.remove." + rowKey,
      label: "Remove",
      size: "sm",
      kind: "danger",
      onPress: () => {
        if (id) persistRemove(id);
      },
    })
  );
  return ui.row(
    {
      key: "ext.row." + rowKey,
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
      ui.col({ key: "ext.info." + rowKey, w: "fill", gap: 2 }, infoChildren),
      ui.row({ key: "ext.actions." + rowKey, gap: 4, align: "center" }, actionChildren),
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
          if (!isValidExtId(id)) {
            addStatus = "Invalid id (use letters, digits, '.', '_', '-').";
            renderPanel();
            return;
          }
          const existing = readExtensions();
          if (existing.some((e) => e && e.id === id)) {
            addStatus = "Extension id already exists: " + id;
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
            if (!isSafeLocalPath(p)) {
              addStatus = "Local path must be relative with no '.' or '..' segments.";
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
            if (!isValidGithubRepo(r)) {
              addStatus = "Invalid GitHub repo (use owner/repo or https://github.com/owner/repo).";
              renderPanel();
              return;
            }
            const refVal = addRef.trim() || "main";
            if (!isValidGithubRef(refVal)) {
              addStatus = "Invalid git ref.";
              renderPanel();
              return;
            }
            spec.repo = r;
            spec.ref = refVal;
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
  const statuses = readExtensionStatuses();
  const rows =
    exts.length === 0
      ? [ui.text("No configured extensions. Use the form below to add one.", { color: "$muted", size: 11 })]
      : exts.map((ext, idx) => buildRow(ext, idx, statuses));
  const vp = camera.get() || {};
  const vw = typeof vp.viewportWidth === "number" && vp.viewportWidth > 0 ? vp.viewportWidth : 960;
  const vh = typeof vp.viewportHeight === "number" && vp.viewportHeight > 0 ? vp.viewportHeight : 640;
  const panelW = Math.min(PANEL_W, Math.max(260, vw - 24));
  const panelH = Math.min(480, Math.max(300, vh - 24));
  const formReserve = addSource === "github" ? 290 : 256;
  const listH = Math.max(80, Math.min(180, panelH - formReserve));
  const left = Math.max(12, vw - panelW - 12);
  const top = Math.max(12, Math.round((vh - panelH) * 0.5));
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
        w: panelW,
        h: panelH,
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
        ui.scroll({ key: "ext.list", w: "fill", h: listH, gap: 6 }, rows),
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
      addStatus = "";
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
