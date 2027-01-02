// Hippocompass double-click Agent Composer (`scripts/nodes/agent-composer/init.js`).
// Opens a compact floating PsychoScript Agent Composer anchored where the user double-clicks
// (or via menu.main / menu.hold -> "Agent Composer"). Runs strictly against the local managed
// custom OpenCode server (`opencode-go/beam-contributor` / `opencode-go/iceman-contributor-free`).
const ui = require("@rune/ui");
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const camera = require("@app/camera");
const agent = require("@app/agent");
const shapes = require("@app/shapes");
const ink = require("@app/ink");

const OVERLAY_ID = "scene.agent-composer";
const PANEL_W = 440;
const PANEL_H = 390;
const PRIMARY = "#2563eb";
const PRIMARY_HOVER = "#3b82f6";
const PRIMARY_PRESS = "#1d4ed8";

const STARTERS = [
  {
    key: "notes",
    label: "Note Taker",
    text: "Create a clean PsychoScript note-taker mini-app where I can add, edit, pick/filter, and remove notes with hot-state persistence. Publish it at targetWorld.",
  },
  {
    key: "diagnose",
    label: "Diagnose",
    text: "Use tool_search to find diagnostic tools, then inspect workspace health, mounted units, and recent logs. Summarize any issues clearly.",
  },
  {
    key: "todo",
    label: "Todo List",
    text: "Create a compact PsychoScript todo checklist mini-app with add, toggle done, delete, and hot-state persistence. Publish it at targetWorld.",
  },
  {
    key: "timer",
    label: "Timer",
    text: "Create a compact dark-studio Pomodoro timer mini-app (25:00 countdown, Start/Pause, Reset, +5m). Publish it at targetWorld.",
  },
];

let isOpen = false;
let anchorX = 260;
let anchorY = 120;
let targetWorldX = 0;
let targetWorldY = 0;
let prompt = "";
let includeSketch = false;
let beamVariant = "medium";
let statusMsg = "";
let lastError = null;
let agentSub = null;
let vpSub = null;
let activeCfg = {
  command: "agentComposer.open",
  overlayId: OVERLAY_ID,
};

function safeCall(fn, fallback) {
  try {
    const out = fn();
    return out === undefined || out === null ? fallback : out;
  } catch (_err) {
    return fallback;
  }
}

function getViewport() {
  const cam = safeCall(() => camera.get(), null);
  if (cam && typeof cam.viewportWidth === "number" && cam.viewportWidth > 0) {
    return {
      cam,
      w: cam.viewportWidth,
      h: typeof cam.viewportHeight === "number" && cam.viewportHeight > 0 ? cam.viewportHeight : 640,
    };
  }
  return { cam: cam || {}, w: 960, h: 640 };
}

function clampPanelPos(x, y, vw, vh) {
  const margin = 12;
  const maxX = Math.max(margin, vw - PANEL_W - margin);
  const maxY = Math.max(margin, vh - PANEL_H - margin);
  return {
    x: Math.max(margin, Math.min(maxX, Math.round(x))),
    y: Math.max(margin, Math.min(maxY, Math.round(y))),
  };
}

function hasCanvasSketch() {
  const sc = safeCall(() => ink.count(), 0);
  const sh = safeCall(() => shapes.list(), []);
  return (typeof sc === "number" && sc > 0) || (Array.isArray(sh) && sh.length > 0);
}

function getAgentStatus() {
  return safeCall(() => agent.status(), {
    enabled: false,
    managed: true,
    managedReady: false,
    connected: false,
    mcpRegistered: false,
    busy: false,
    model: "beam-contributor",
    variant: "medium",
    error: null,
  });
}

function getAgentMessages() {
  const msgs = safeCall(() => agent.messages(), []);
  return Array.isArray(msgs) ? msgs : [];
}

function statusPillInfo(st) {
  if (!st || !st.enabled) return { label: "Offline", tone: "neutral" };
  if (st.busy) return { label: "Working…", tone: "info" };
  if (st.managed && !st.managedReady) return { label: "Starting…", tone: "warn" };
  if (st.connected && st.mcpRegistered) {
    return { label: st.managed ? "Local Server" : "Attach", tone: "ok" };
  }
  return { label: st.managed ? "Local Server" : "Attach", tone: "neutral" };
}

function buildContextPrompt(rawText, cam) {
  const z = cam && typeof cam.zoom === "number" ? cam.zoom : 1;
  const vw = cam && typeof cam.viewportWidth === "number" ? Math.round(cam.viewportWidth) : 960;
  const vh = cam && typeof cam.viewportHeight === "number" ? Math.round(cam.viewportHeight) : 640;
  const wx = Math.round(targetWorldX);
  const wy = Math.round(targetWorldY);
  let footer = "\n\n[Canvas Context] targetWorld=(" + wx + "," + wy + "), zoom=" + z.toFixed(2) + ", viewport=" + vw + "x" + vh + ".";
  footer += " Prefer writing a live PsychoScript mini-app via playground_create/write_file/validate/publish placed near targetWorld.";
  if (includeSketch && hasCanvasSketch()) {
    footer += " Call canvas_get_sketch first to inspect the nearby sketch/wireframe.";
  }
  return rawText.trim() + footer;
}

function sendPrompt(overrideText) {
  const raw = typeof overrideText === "string" ? overrideText : prompt;
  if (!raw || raw.trim().length === 0) return;
  const st = getAgentStatus();
  if (!st.enabled) {
    lastError = "Local OpenCode bridge is disabled (enable opencode.enabled in config.json or pass --opencode).";
    renderOverlay();
    return;
  }
  const { cam } = getViewport();
  const full = buildContextPrompt(raw, cam);
  const res = safeCall(() => agent.prompt(full), { ok: false, error: "agent.prompt failed" });
  if (res && res.ok === false) {
    lastError = res.error || "Could not send prompt";
    statusMsg = "";
  } else {
    lastError = null;
    statusMsg = "Sent to local OpenCode agent";
    prompt = "";
  }
  renderOverlay();
}

function renderMessageItem(msg, idx) {
  const kind = msg && typeof msg.kind === "string" ? msg.kind : "system";
  const text = msg && typeof msg.text === "string" ? msg.text : "";
  if (kind === "tool") {
    return ui.badge({
      key: "ac.msg." + idx,
      label: text.slice(0, 64),
      tone: "info",
    });
  }
  const bg =
    kind === "user"
      ? "#1e3a8a"
      : kind === "error"
      ? "#7f1d1d"
      : kind === "system"
      ? "$surface.raised"
      : "$surface.base";
  const color = kind === "user" ? "#eff6ff" : kind === "error" ? "#fecaca" : "$text";
  return ui.box(
    {
      key: "ac.msg." + idx,
      w: "fill",
      pad: 8,
      radius: 8,
      fill: bg,
      border: kind === "error" ? "#ef4444" : "$border",
      borderWidth: 1,
    },
    [ui.text(text.slice(0, 800), { color, size: 12 })]
  );
}

function buildComposerSurface() {
  const { w: vw, h: vh } = getViewport();
  const st = getAgentStatus();
  const pill = statusPillInfo(st);
  const msgs = getAgentMessages();
  const hasSketch = hasCanvasSketch();
  const isBeam = st.model !== "iceman-contributor-free";
  const wx = Math.round(targetWorldX);
  const wy = Math.round(targetWorldY);

  const feedKids = [];
  if (msgs.length === 0) {
    feedKids.push(
      ui.text("Ask the local OpenCode agent to build a PsychoScript mini-app (e.g. a note-taker), control nodes/camera, or diagnose errors.", {
        key: "ac.empty",
        color: "$muted",
        size: 11,
      })
    );
  } else {
    const start = Math.max(0, msgs.length - 18);
    for (let i = start; i < msgs.length; i += 1) {
      feedKids.push(renderMessageItem(msgs[i], i));
    }
  }

  const starterChips = [];
  for (let i = 0; i < STARTERS.length; i += 1) {
    const item = STARTERS[i];
    starterChips.push(
      ui.kitButton({
        key: "ac.starter." + item.key,
        label: item.label,
        kind: "ghost",
        size: "sm",
        onPress: () => {
          prompt = item.text;
          renderOverlay();
        },
      })
    );
  }

  const header = ui.row(
    { key: "ac.hdr", w: "fill", align: "center", justify: "between", gap: 6 },
    [
      ui.row({ key: "ac.hdr.left", gap: 6, align: "center" }, [
        ui.text("Agent Composer", { color: "$text", size: 13, face: "semibold" }),
        ui.badge({ key: "ac.status", label: pill.label, tone: pill.tone }),
      ]),
      ui.row({ key: "ac.hdr.right", gap: 4, align: "center" }, [
        ui.kitButton({
          key: "ac.new",
          label: "New",
          kind: "ghost",
          size: "sm",
          onPress: () => {
            safeCall(() => agent.newSession(), null);
            lastError = null;
            statusMsg = "Started new local session";
            renderOverlay();
          },
        }),
        ui.kitButton({
          key: "ac.close",
          label: "×",
          kind: "ghost",
          size: "sm",
          onPress: () => {
            closeComposer();
          },
        }),
      ]),
    ]
  );

  const modelRow = ui.row(
    { key: "ac.model.row", w: "fill", align: "center", justify: "between", gap: 6 },
    [
      ui.segments({
        key: "ac.model",
        options: ["Beam", "Iceman"],
        selected: isBeam ? 0 : 1,
        w: 152,
        onChange: (ix) => {
          const nextModel = ix === 1 ? "iceman-contributor-free" : "beam-contributor";
          const opts = ix === 1 ? {} : { variant: beamVariant };
          safeCall(() => agent.setModel(nextModel, opts), null);
          renderOverlay();
        },
      }),
      ui.badge({ key: "ac.target", label: "@ (" + wx + ", " + wy + ")", tone: "neutral" }),
    ]
  );

  const rowChildren = [
    header,
    modelRow,
    ui.row({ key: "ac.starters", w: "fill", gap: 4, align: "center" }, starterChips),
    ui.scroll(
      {
        key: "ac.feed",
        w: "fill",
        h: 132,
        pad: 6,
        radius: 8,
        fill: "$surface.base",
        border: "$border",
        borderWidth: 1,
        gap: 6,
      },
      feedKids
    ),
  ];

  if (lastError) {
    rowChildren.push(
      ui.text(String(lastError).slice(0, 180), {
        key: "ac.err",
        color: "$danger",
        size: 11,
      })
    );
  } else if (statusMsg.length > 0 && st.busy) {
    rowChildren.push(
      ui.text(statusMsg, { key: "ac.info", color: "$muted", size: 11 })
    );
  }

  rowChildren.push(
    ui.input({
      key: "ac.input",
      w: "fill",
      h: 64,
      radius: 8,
      fill: "$surface.base",
      border: "$border",
      borderWidth: 1,
      color: "$text",
      multiline: true,
      value: prompt,
      placeholder: "Describe a PsychoScript app, control, or diagnostic… (Ctrl+Enter)",
      onChange: (next) => {
        prompt = typeof next === "string" ? next : "";
        renderOverlay();
      },
      onSubmit: (next) => {
        sendPrompt(typeof next === "string" ? next : prompt);
      },
    })
  );

  const footerRight = [
    st.busy
      ? ui.kitButton({
          key: "ac.stop",
          label: "Stop",
          kind: "danger",
          size: "sm",
          onPress: () => {
            safeCall(() => agent.interrupt(), null);
            renderOverlay();
          },
        })
      : ui.box(
          {
            key: "ac.send",
            w: 76,
            h: 28,
            radius: 7,
            fill: PRIMARY,
            hoverBg: PRIMARY_HOVER,
            pressedBg: PRIMARY_PRESS,
            border: PRIMARY_HOVER,
            borderWidth: 1,
            role: "button",
            label: "Send",
            align: "center",
            justify: "center",
            onPress: () => {
              sendPrompt(prompt);
            },
          },
          [ui.text("Send", { color: "#f8fafc", size: 12, face: "semibold" })]
        ),
  ];

  const footerLeft = [];
  if (isBeam) {
    footerLeft.push(
      ui.segments({
        key: "ac.variant",
        options: ["low", "med", "high"],
        selected: beamVariant === "low" ? 0 : beamVariant === "high" ? 2 : 1,
        w: 132,
        onChange: (ix) => {
          beamVariant = ix === 0 ? "low" : ix === 2 ? "high" : "medium";
          safeCall(() => agent.setModel("beam-contributor", { variant: beamVariant }), null);
          renderOverlay();
        },
      })
    );
  }
  if (hasSketch) {
    footerLeft.push(
      ui.switch({
        key: "ac.sketch",
        label: "Sketch",
        compact: true,
        checked: includeSketch,
        onChange: () => {
          includeSketch = !includeSketch;
          renderOverlay();
        },
      })
    );
  }

  rowChildren.push(
    ui.row(
      { key: "ac.footer", w: "fill", align: "center", justify: "between", gap: 6 },
      [
        ui.row({ key: "ac.footer.left", gap: 8, align: "center" }, footerLeft),
        ui.row({ key: "ac.footer.right", gap: 6, align: "center" }, footerRight),
      ]
    )
  );

  const panelPos = clampPanelPos(anchorX, anchorY, vw, vh);
  return ui.box(
    {
      key: "ac.root",
      pin: { left: 0, top: 0 },
      w: vw,
      h: vh,
      mouseFilter: "ignore",
    },
    [
      ui.col(
        {
          key: "ac.panel",
          pin: { left: panelPos.x, top: panelPos.y },
          w: PANEL_W,
          pad: 12,
          gap: 8,
          radius: 12,
          fill: "$surface.overlay",
          border: "$border",
          borderWidth: 1,
          mouseFilter: "stop",
        },
        rowChildren
      ),
    ]
  );
}

function renderOverlay() {
  if (!isOpen) {
    overlays.close(activeCfg.overlayId);
    return;
  }
  const st = getAgentStatus();
  const opts = {
    anchorX: 0,
    anchorY: 0,
    modal: false,
    blocksInput: false,
    zOrder: 65,
    surface: buildComposerSurface(),
  };
  if (!st.busy && prompt.trim().length === 0) {
    opts.onOutsidePress = () => {
      if (isOpen && !getAgentStatus().busy && prompt.trim().length === 0) {
        closeComposer();
      }
    };
  }
  overlays.open(activeCfg.overlayId, opts);
}

function openComposer(args) {
  const { cam, w: vw, h: vh } = getViewport();
  if (args && typeof args.x === "number" && typeof args.y === "number") {
    anchorX = args.x;
    anchorY = args.y;
  } else {
    anchorX = (vw - PANEL_W) * 0.5;
    anchorY = (vh - PANEL_H) * 0.42;
  }
  if (args && typeof args.worldX === "number" && typeof args.worldY === "number") {
    targetWorldX = args.worldX;
    targetWorldY = args.worldY;
  } else {
    targetWorldX = cam && typeof cam.centerX === "number" ? cam.centerX : 0;
    targetWorldY = cam && typeof cam.centerY === "number" ? cam.centerY : 0;
  }
  includeSketch = hasCanvasSketch();
  isOpen = true;
  lastError = null;
  renderOverlay();
}

function closeComposer() {
  isOpen = false;
  overlays.close(activeCfg.overlayId);
}

exports.enter = function (props) {
  if (props && typeof props.overlayId === "string" && props.overlayId.length > 0) {
    activeCfg.overlayId = props.overlayId;
  }
  if (props && typeof props.command === "string" && props.command.length > 0) {
    activeCfg.command = props.command;
  }
  cmds.register("agentComposer.open", "onOpen");
  cmds.register("agentComposer.close", "onClose");
  cmds.register("agentComposer.toggle", "onToggle");

  slots.contribute({
    slot: "menu.main",
    id: "agent-composer.open",
    label: "Agent Composer",
    command: "agentComposer.open",
    order: 20,
  });
  slots.contribute({
    slot: "menu.hold",
    id: "agent-composer.open",
    label: "Agent Composer",
    command: "agentComposer.open",
    order: 15,
  });

  if (!agentSub && agent.onEvent) {
    agentSub = safeCall(() => agent.onEvent("onAgentEvent"), null);
  }
  if (!vpSub && camera.viewportChanged && typeof camera.viewportChanged.Connect === "function") {
    vpSub = safeCall(
      () => camera.viewportChanged.Connect(() => { if (isOpen) renderOverlay(); }),
      null
    );
  }
};

exports.exit = function () {
  if (agentSub && typeof agentSub.Disconnect === "function") {
    safeCall(() => agentSub.Disconnect(), null);
    agentSub = null;
  }
  if (vpSub && typeof vpSub.Disconnect === "function") {
    safeCall(() => vpSub.Disconnect(), null);
    vpSub = null;
  }
  overlays.close(activeCfg.overlayId);
};

exports.onOpen = function (args) {
  openComposer(args);
};

exports.onClose = function () {
  closeComposer();
};

exports.onToggle = function (args) {
  if (isOpen) closeComposer();
  else openComposer(args);
};

exports.onAgentEvent = function () {
  if (isOpen) renderOverlay();
};

exports.saveHotState = function () {
  return { isOpen, anchorX, anchorY, targetWorldX, targetWorldY, prompt, includeSketch, beamVariant };
};

exports.loadHotState = function (s) {
  if (!s || typeof s !== "object") return;
  if (typeof s.anchorX === "number") anchorX = s.anchorX;
  if (typeof s.anchorY === "number") anchorY = s.anchorY;
  if (typeof s.targetWorldX === "number") targetWorldX = s.targetWorldX;
  if (typeof s.targetWorldY === "number") targetWorldY = s.targetWorldY;
  if (typeof s.prompt === "string") prompt = s.prompt;
  if (typeof s.includeSketch === "boolean") includeSketch = s.includeSketch;
  if (typeof s.beamVariant === "string") beamVariant = s.beamVariant;
  isOpen = Boolean(s.isOpen);
  if (isOpen) renderOverlay();
};
