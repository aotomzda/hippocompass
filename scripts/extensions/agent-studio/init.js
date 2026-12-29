// Hippocompass Canvas Studio extension:
// - Floating top-center Sketch & Shape toolbar (Pen, Rect, Panel, Button, Ellipse, Arrow, Label, Region, Undo, Build Selection)
// - Collapsible right-side OpenCode Agent Studio dock (free Go models only: Beam / Iceman)
//   with Build / Chat transcript, Canvas Apps browser, and Archived Sketches one-click restore.
//
// Mount via:
//   blood run --release -- --opencode --extensions scripts/extensions
const ui = require("@rune/ui");
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const camera = require("@app/camera");
const history = require("@app/history");
const shapes = require("@app/shapes");
const agent = require("@app/agent");
const ws = require("@app/workspace");

const TOOLBAR_ID = "ext.agent-studio.toolbar";
const DOCK_ID = "ext.agent-studio.dock";
const DOCK_WIDTH = 348;

const state = {
  dockOpen: false,
  tab: 0, // 0 = Build, 1 = Apps, 2 = Sketches
  prompt: "",
  includeSketch: true,
  editingAppId: null,
  beamVariant: "medium",
  lastError: null,
  statusMsg: "",
};

const TOOL_DEFS = [
  { id: "pen", label: "Pen" },
  { id: "rect", label: "Rect" },
  { id: "panel", label: "Panel" },
  { id: "button", label: "Button" },
  { id: "ellipse", label: "Ellipse" },
  { id: "arrow", label: "Arrow" },
  { id: "text", label: "Label" },
  { id: "region", label: "Region" },
];

function viewportSize() {
  const cam = camera.get();
  if (cam && cam.viewport) {
    return { w: cam.viewport.width || 1280, h: cam.viewport.height || 800 };
  }
  return { w: 1280, h: 800 };
}

function safeCall(fn, fallback) {
  try {
    const out = fn();
    return out === undefined || out === null ? fallback : out;
  } catch (_err) {
    return fallback;
  }
}

function statusDotColor(st) {
  if (!st || !st.enabled) return "$muted";
  if (st.busy) return "$warn";
  if (st.connected) return "$ok";
  return "$danger";
}

function statusLabel(st) {
  if (!st || !st.enabled) return "Offline (--opencode)";
  if (st.busy) return "Thinking…";
  if (st.connected) return "Connected";
  if (st.serverUrl) return "Connecting…";
  return "No daemon";
}

function buildToolbarSurface(vw) {
  const activeTool = safeCall(() => shapes.getTool(), "pen");
  const region = safeCall(() => shapes.getRegion(), null);
  const items = [];

  for (let i = 0; i < TOOL_DEFS.length; i += 1) {
    const t = TOOL_DEFS[i];
    const active = activeTool === t.id;
    items.push(
      ui.kitButton({
        key: "tool." + t.id,
        label: t.label,
        kind: active ? "primary" : "ghost",
        size: "sm",
        onPress: () => {
          shapes.setTool(t.id);
          refreshAll();
        },
      })
    );
  }

  items.push(ui.divider({ key: "div.undo", orientation: "vertical", h: 18 }));
  items.push(
    ui.kitButton({
      key: "tool.undo",
      label: "Undo",
      kind: "ghost",
      size: "sm",
      disabled: !safeCall(() => history.canUndo(), false),
      onPress: () => {
        history.undo();
        refreshAll();
      },
    })
  );

  if (region) {
    items.push(ui.divider({ key: "div.build", orientation: "vertical", h: 18 }));
    items.push(
      ui.kitButton({
        key: "tool.build-sel",
        label: "Build Selection",
        kind: "primary",
        size: "sm",
        onPress: () => {
          state.dockOpen = true;
          state.tab = 0;
          state.includeSketch = true;
          if (!state.prompt) {
            state.prompt = "Build a polished interactive mini-app matching this wireframe sketch and archive the wireframe.";
          }
          refreshAll();
        },
      })
    );
    items.push(
      ui.kitButton({
        key: "tool.clear-sel",
        label: "×",
        kind: "ghost",
        size: "sm",
        onPress: () => {
          shapes.setRegion(null);
          refreshAll();
        },
      })
    );
  }

  const approxW = region ? 740 : 590;
  const left = Math.max(12, Math.round((vw - approxW) * 0.5));
  return ui.row(
    {
      key: "studio.toolbar",
      pin: { left, top: 12 },
      gap: 4,
      padX: 8,
      padY: 6,
      radius: 12,
      fill: "$surface.overlay",
      border: "$border",
      borderWidth: 1,
      align: "center",
      mouseFilter: "stop",
    },
    items
  );
}

function buildCollapsedPill(vw) {
  const st = safeCall(() => agent.status(), {});
  const left = Math.max(12, vw - 166);
  return ui.row(
    {
      key: "studio.pill",
      pin: { left, top: 12 },
      gap: 8,
      padX: 12,
      padY: 7,
      radius: 999,
      fill: "$surface.overlay",
      border: "$border",
      borderWidth: 1,
      align: "center",
      role: "button",
      label: "Open Agent Studio",
      mouseFilter: "stop",
      onPress: () => {
        state.dockOpen = true;
        refreshAll();
      },
    },
    [
      ui.box({ key: "dot", w: 8, h: 8, radius: 4, fill: statusDotColor(st) }, []),
      ui.text("Agent Studio", { key: "lbl", color: "$text", size: 12, face: "semibold" }),
    ]
  );
}

function buildChatTab(st, panelH) {
  const messages = safeCall(() => agent.messages(), []);
  const transcriptH = Math.max(140, panelH - 335);
  const rows = [];

  if (messages.length === 0) {
    rows.push(
      ui.callout({
        key: "empty-hint",
        kind: "info",
        title: "Build mini-apps on the canvas",
        message: "Draw a wireframe with the toolbar above, select a region, and ask Beam or Iceman to build it in the isolated playground.",
      })
    );
  } else {
    for (let i = 0; i < messages.length; i += 1) {
      const m = messages[i];
      if (m.kind === "tool") {
        rows.push(
          ui.row({ key: "msg." + i, padX: 8, padY: 4, radius: 6, fill: "$surface.raised", border: "$border", borderWidth: 1 }, [
            ui.text(m.text, { color: "$accent", size: 11, face: "mono" }),
          ])
        );
      } else if (m.kind === "error") {
        rows.push(
          ui.box({ key: "msg." + i, pad: 8, radius: 8, fill: "$surface.raised", border: "$danger", borderWidth: 1 }, [
            ui.text(m.text, { color: "$danger", size: 12 }),
          ])
        );
      } else if (m.kind === "user") {
        rows.push(
          ui.box({ key: "msg." + i, pad: 8, radius: 8, fill: "$surface.selected", border: "$border", borderWidth: 1 }, [
            ui.col({ gap: 3 }, [
              ui.text("You", { color: "$muted", size: 10, face: "semibold" }),
              ui.text(m.text, { color: "$text", size: 12 }),
            ]),
          ])
        );
      } else {
        rows.push(
          ui.box({ key: "msg." + i, pad: 8, radius: 8, fill: "$surface.raised" }, [
            ui.col({ gap: 3 }, [
              ui.text(st.model === "iceman-contributor-free" ? "Iceman" : "Beam", { color: "$accent", size: 10, face: "semibold" }),
              ui.text(m.text, { color: "$text", size: 12 }),
            ]),
          ])
        );
      }
    }
  }

  const controls = [];
  if (state.editingAppId) {
    controls.push(
      ui.row({ key: "edit-badge", gap: 6, align: "center", justify: "space-between", padX: 8, padY: 4, radius: 6, fill: "$surface.selected" }, [
        ui.text("Editing: " + state.editingAppId, { color: "$accent", size: 11, face: "semibold" }),
        ui.kitButton({
          key: "edit-clear",
          label: "Clear",
          kind: "ghost",
          size: "sm",
          onPress: () => {
            state.editingAppId = null;
            refreshAll();
          },
        }),
      ])
    );
  }

  const errText = state.lastError || st.error;
  if (errText) {
    controls.push(ui.text(String(errText), { key: "err-inline", color: "$danger", size: 11 }));
  } else if (state.statusMsg) {
    controls.push(ui.text(state.statusMsg, { key: "status-inline", color: "$muted", size: 11 }));
  }

  controls.push(
    ui.checkbox({
      key: "inc-sketch",
      label: "Include sketch & shapes",
      checked: state.includeSketch,
      onChange: (checked) => {
        state.includeSketch = typeof checked === "boolean" ? checked : !state.includeSketch;
        refreshAll();
      },
    })
  );

  controls.push(
    ui.input({
      key: "prompt-input",
      value: state.prompt,
      placeholder: "Describe a mini-app or change…",
      multiline: true,
      w: "fill",
      h: 74,
      onChange: (val) => {
        state.prompt = typeof val === "string" ? val : "";
      },
      onSubmit: () => {
        sendPrompt();
      },
    })
  );

  const actionRow = [
    ui.kitButton({
      key: "send-btn",
      label: st.busy ? "Running…" : "Build / Send",
      kind: "primary",
      size: "sm",
      disabled: !st.enabled || !!st.busy,
      onPress: () => {
        sendPrompt();
      },
    }),
  ];
  if (st.busy) {
    actionRow.push(
      ui.kitButton({
        key: "stop-btn",
        label: "Stop",
        kind: "danger",
        size: "sm",
        onPress: () => {
          agent.interrupt();
          refreshAll();
        },
      })
    );
  }
  controls.push(ui.row({ key: "actions", gap: 6, align: "center" }, actionRow));

  return ui.col({ key: "tab.chat", w: "fill", gap: 8 }, [
    ui.scroll({ key: "transcript", w: "fill", h: transcriptH, pad: 2, gap: 6 }, rows),
    ui.divider({ key: "div.composer" }),
    ui.col({ key: "composer", w: "fill", gap: 6 }, controls),
  ]);
}

function buildAppsTab(panelH) {
  const apps = safeCall(() => ws.listApps(), []);
  const rows = [];
  if (apps.length === 0) {
    rows.push(
      ui.text("No published mini-apps yet. Ask the agent to build one in the Build tab.", {
        key: "apps-empty",
        color: "$muted",
        size: 12,
      })
    );
  } else {
    for (let i = 0; i < apps.length; i += 1) {
      const a = apps[i];
      const b = a.bounds || { x: 0, y: 0, width: 0, height: 0 };
      rows.push(
        ui.card({ key: "app." + a.id, pad: 10, gap: 6 }, [
          ui.row({ justify: "space-between", align: "center" }, [
            ui.text(a.title || a.id, { color: "$text", size: 13, face: "semibold" }),
            ui.badge({ label: a.id, kind: "neutral" }),
          ]),
          ui.text(
            Math.round(b.x) + ", " + Math.round(b.y) + " · " + Math.round(b.width) + "×" + Math.round(b.height),
            { color: "$muted", size: 11, face: "mono" }
          ),
          ui.row({ gap: 6 }, [
            ui.kitButton({
              key: "focus." + a.id,
              label: "Focus",
              kind: "ghost",
              size: "sm",
              onPress: () => {
                ws.focusApp(a.id);
              },
            }),
            ui.kitButton({
              key: "edit." + a.id,
              label: "Edit",
              kind: "primary",
              size: "sm",
              onPress: () => {
                state.editingAppId = a.id;
                state.tab = 0;
                refreshAll();
              },
            }),
            ui.kitButton({
              key: "del." + a.id,
              label: "Delete",
              kind: "danger",
              size: "sm",
              onPress: () => {
                ws.removeApp(a.id);
                state.statusMsg = "Queued removal of " + a.id;
                refreshAll();
              },
            }),
          ]),
        ])
      );
    }
  }
  return ui.scroll({ key: "tab.apps", w: "fill", h: Math.max(180, panelH - 175), gap: 8 }, rows);
}

function buildSketchesTab(panelH) {
  const archives = safeCall(() => shapes.listArchives(), []);
  const rows = [];
  if (archives.length === 0) {
    rows.push(
      ui.text("No archived sketches yet. When the agent turns a wireframe into a mini-app, the wireframe is archived here.", {
        key: "arch-empty",
        color: "$muted",
        size: 12,
      })
    );
  } else {
    for (let i = 0; i < archives.length; i += 1) {
      const ar = archives[i];
      rows.push(
        ui.card({ key: "arch." + ar.id, pad: 10, gap: 6 }, [
          ui.row({ justify: "space-between", align: "center" }, [
            ui.text(ar.label || ar.id, { color: "$text", size: 12, face: "semibold" }),
            ui.badge({ label: ar.appId || "sketch", kind: "neutral" }),
          ]),
          ui.text(
            (ar.shapeCount || 0) + " shapes · " + (ar.strokeCount || 0) + " strokes",
            { color: "$muted", size: 11 }
          ),
          ui.kitButton({
            key: "restore." + ar.id,
            label: "Restore to Canvas",
            kind: "primary",
            size: "sm",
            onPress: () => {
              const ok = shapes.restoreArchive(ar.id);
              state.statusMsg = ok ? "Restored " + ar.id : "Could not restore " + ar.id;
              refreshAll();
            },
          }),
        ])
      );
    }
  }
  return ui.scroll({ key: "tab.sketches", w: "fill", h: Math.max(180, panelH - 175), gap: 8 }, rows);
}

function buildDockSurface(vw, vh) {
  const st = safeCall(() => agent.status(), {});
  const panelH = Math.max(420, vh - 24);
  const left = Math.max(12, vw - DOCK_WIDTH - 12);
  const isIceman = st.model === "iceman-contributor-free";
  const variantIdx = state.beamVariant === "low" ? 0 : state.beamVariant === "high" ? 2 : 1;

  const modelControls = [
    ui.segments({
      key: "model-seg",
      options: ["Beam (Free)", "Iceman (Free)"],
      selected: isIceman ? 1 : 0,
      onChange: (idx) => {
        const res = idx === 1
          ? agent.setModel("iceman-contributor-free")
          : agent.setModel("beam-contributor", state.beamVariant);
        state.lastError = res && !res.ok ? res.error : null;
        refreshAll();
      },
    }),
  ];
  if (!isIceman) {
    modelControls.push(
      ui.segments({
        key: "variant-seg",
        options: ["Low", "Med", "High"],
        selected: variantIdx,
        onChange: (idx) => {
          state.beamVariant = idx === 0 ? "low" : idx === 2 ? "high" : "medium";
          const res = agent.setModel("beam-contributor", state.beamVariant);
          state.lastError = res && !res.ok ? res.error : null;
          refreshAll();
        },
      })
    );
  }

  let body;
  if (state.tab === 1) body = buildAppsTab(panelH);
  else if (state.tab === 2) body = buildSketchesTab(panelH);
  else body = buildChatTab(st, panelH);

  return ui.col(
    {
      key: "studio.dock",
      pin: { left, top: 12 },
      w: DOCK_WIDTH,
      h: panelH,
      pad: 12,
      gap: 8,
      radius: 14,
      fill: "$surface.overlay",
      border: "$border",
      borderWidth: 1,
      mouseFilter: "stop",
    },
    [
      ui.row({ key: "hdr", w: "fill", justify: "space-between", align: "center" }, [
        ui.row({ gap: 6, align: "center" }, [
          ui.box({ key: "dot", w: 8, h: 8, radius: 4, fill: statusDotColor(st) }, []),
          ui.text("Agent Studio", { color: "$text", size: 14, face: "semibold" }),
          ui.text(statusLabel(st), { color: "$muted", size: 11 }),
        ]),
        ui.row({ gap: 4 }, [
          ui.kitButton({
            key: "new-sess",
            label: "New",
            kind: "ghost",
            size: "sm",
            onPress: () => {
              agent.newSession();
              state.lastError = null;
              state.statusMsg = "Started new session";
              refreshAll();
            },
          }),
          ui.kitButton({
            key: "collapse",
            label: "–",
            kind: "ghost",
            size: "sm",
            onPress: () => {
              state.dockOpen = false;
              refreshAll();
            },
          }),
        ]),
      ]),
      ui.row({ key: "model-row", w: "fill", gap: 6, align: "center", justify: "space-between" }, modelControls),
      ui.tabs({
        key: "studio-tabs",
        options: ["Build", "Canvas Apps", "Sketches"],
        selected: state.tab,
        onChange: (idx) => {
          state.tab = idx;
          refreshAll();
        },
      }),
      body,
    ]
  );
}

function sendPrompt() {
  const txt = String(state.prompt || "").trim();
  if (!txt) return;
  state.lastError = null;
  state.statusMsg = "";
  const opts = {
    includeSketch: state.includeSketch,
    targetAppId: state.editingAppId || undefined,
  };
  const res = safeCall(() => agent.prompt(txt, opts), { ok: false, error: "agent call failed" });
  if (res && res.ok) {
    state.prompt = "";
    state.statusMsg = "Sent to OpenCode";
  } else {
    state.lastError = (res && res.error) || "Failed to send prompt";
  }
  refreshAll();
}

function refreshAll() {
  const vp = viewportSize();
  overlays.open(TOOLBAR_ID, {
    anchorX: 0,
    anchorY: 0,
    zOrder: 30,
    blocksInput: false,
    surface: buildToolbarSurface(vp.w),
  });
  overlays.open(DOCK_ID, {
    anchorX: 0,
    anchorY: 0,
    zOrder: 32,
    blocksInput: false,
    surface: state.dockOpen ? buildDockSurface(vp.w, vp.h) : buildCollapsedPill(vp.w),
  });
}

exports.enter = function() {
  cmds.register("agentStudio.toggle", "onToggleDock");
  cmds.register("agentStudio.openApps", "onOpenApps");
  cmds.register("agentStudio.openSketches", "onOpenSketches");

  slots.contribute({ slot: "menu.main", id: "agent-studio.toggle", label: "Toggle Agent Studio", command: "agentStudio.toggle", order: 5 });
  slots.contribute({ slot: "menu.hold", id: "agent-studio.hold", label: "Agent Studio", command: "agentStudio.toggle", order: 5 });

  agent.onEvent("onAgentEvent");
  camera.viewportChanged.Connect(() => {
    refreshAll();
  });
  history.onChange("onHistoryChange");

  refreshAll();
};

exports.onToggleDock = function() {
  state.dockOpen = !state.dockOpen;
  refreshAll();
};

exports.onOpenApps = function() {
  state.dockOpen = true;
  state.tab = 1;
  refreshAll();
};

exports.onOpenSketches = function() {
  state.dockOpen = true;
  state.tab = 2;
  refreshAll();
};

exports.onAgentEvent = function() {
  refreshAll();
};

exports.onHistoryChange = function() {
  refreshAll();
};

exports.getState = function() {
  return {
    dockOpen: state.dockOpen,
    tab: state.tab,
    tool: safeCall(() => shapes.getTool(), "pen"),
    includeSketch: state.includeSketch,
  };
};
