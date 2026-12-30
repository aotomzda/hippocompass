// Hippocompass Canvas Studio & Drawing Board extension:
// - Responsive 2-row floating Sketch & Drawing Board toolbar (Select, Pen, Eraser, Shapes,
//   Ink Color Swatches, Width Presets, Px/Wu mode, Undo/Redo, and contextual Region/Shape actions)
// - Collapsible right-side OpenCode Agent Studio dock (free Go models only: Beam / Iceman)
//   with Build / Chat (starter prompts, tool pills, live context bar), Canvas Apps + Shared Resources,
//   and Archived Sketches one-click restore.
//
// Mount cleanly without extra demo overlays:
//   blood run --release -- --opencode --tool scripts/extensions/agent-studio
// Or alongside all extensions:
//   blood run --release -- --opencode --extensions scripts/extensions
const ui = require("@rune/ui");
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const camera = require("@app/camera");
const history = require("@app/history");
const ink = require("@app/ink");
const shapes = require("@app/shapes");
const agent = require("@app/agent");
const ws = require("@app/workspace");

const TOOLBAR_ID = "ext.agent-studio.toolbar";
const DOCK_ID = "ext.agent-studio.dock";

// Calm Linear/Figma-inspired studio palette (never harsh red for primary actions)
const PRIMARY = "#2563eb";
const PRIMARY_HOVER = "#3b82f6";
const PRIMARY_PRESS = "#1d4ed8";
const ACTIVE_BG = "#1e3a8a";
const ACTIVE_BORDER = "#60a5fa";
const DANGER_BG = "#991b1b";
const DANGER_HOVER = "#b91c1c";
const DANGER_BORDER = "#f87171";

const TOOL_DEFS = [
  { id: "select", label: "Sel" },
  { id: "pen", label: "Pen" },
  { id: "eraser", label: "Erase" },
  { sep: true },
  { id: "rect", label: "Rect" },
  { id: "panel", label: "Panel" },
  { id: "button", label: "Btn" },
  { id: "ellipse", label: "Oval" },
  { id: "arrow", label: "Arrow" },
  { id: "text", label: "Text" },
  { sep: true },
  { id: "region", label: "Region" },
];

const SWATCHES = [
  "#f1f5f9",
  "#60a5fa",
  "#34d399",
  "#fbbf24",
  "#f472b6",
  "#a78bfa",
];

const WIDTH_PRESETS = [
  { id: "s", label: "S", width: 2 },
  { id: "m", label: "M", width: 4 },
  { id: "l", label: "L", width: 7 },
];

const STARTER_PROMPTS = [
  {
    key: "sketch",
    label: "Build from Sketch",
    text: "Build a polished interactive mini-app matching the selected wireframe sketch and archive the wireframe.",
    sketch: true,
  },
  {
    key: "pomodoro",
    label: "Pomodoro Timer",
    text: "Create a compact Pomodoro timer mini-app (25:00 countdown, Start/Pause, Reset, +5m) in calm dark studio style and publish it on the canvas.",
    sketch: false,
  },
  {
    key: "sticky",
    label: "Sticky Note",
    text: "Create a compact editable sticky note mini-app with a title, multiline note body, and hot-state persistence, and publish it on the canvas.",
    sketch: false,
  },
  {
    key: "pair",
    label: "Linked Pair",
    text: "Create two small mini-apps side-by-side communicating through @app/workspace shared resource 'demo.counter' and event topic 'counter.changed': a Controller (+1/-1/Reset) and a Display.",
    sketch: false,
  },
];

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

function safeCall(fn, fallback) {
  try {
    const out = fn();
    return out === undefined || out === null ? fallback : out;
  } catch (_err) {
    return fallback;
  }
}

function viewportSize() {
  const cam = safeCall(() => camera.get(), null);
  if (cam && typeof cam.viewportWidth === "number" && cam.viewportWidth > 0) {
    return {
      w: cam.viewportWidth,
      h: typeof cam.viewportHeight === "number" && cam.viewportHeight > 0 ? cam.viewportHeight : 640,
    };
  }
  return { w: 960, h: 640 };
}

function studioBtn(key, label, opts) {
  const o = opts || {};
  const kind = o.kind || "subtle";
  const disabled = !!o.disabled;
  let fill = "$surface.raised";
  let hoverBg = "$surface.hover";
  let pressedBg = "$surface.pressed";
  let border = "$border";
  let color = "$text";
  let bw = 1;

  if (kind === "primary") {
    fill = PRIMARY;
    hoverBg = PRIMARY_HOVER;
    pressedBg = PRIMARY_PRESS;
    border = PRIMARY_HOVER;
    color = "#f8fafc";
  } else if (kind === "active") {
    fill = ACTIVE_BG;
    hoverBg = PRIMARY_PRESS;
    pressedBg = PRIMARY_PRESS;
    border = ACTIVE_BORDER;
    color = "#dbeafe";
  } else if (kind === "danger") {
    fill = DANGER_BG;
    hoverBg = DANGER_HOVER;
    pressedBg = DANGER_BG;
    border = DANGER_BORDER;
    color = "#fef2f2";
  } else if (kind === "ghost") {
    fill = "transparent";
    hoverBg = "$surface.hover";
    pressedBg = "$surface.selected";
    border = "transparent";
    bw = 0;
    color = "$text";
  }

  if (disabled) {
    color = "$muted";
    hoverBg = fill;
    pressedBg = fill;
  }

  const size = o.size || 11;
  const padX = o.padX !== undefined ? o.padX : 8;
  const h = o.h !== undefined ? o.h : 26;
  const charW = size <= 10 ? 7.2 : size <= 11 ? 7.7 : 8.2;
  const w = o.w !== undefined ? o.w : Math.max(26, Math.ceil(String(label).length * charW + padX * 2 + 4));

  return ui.box(
    {
      key,
      role: "button",
      label,
      w,
      h,
      radius: o.radius !== undefined ? o.radius : 6,
      fill,
      hoverBg: disabled ? undefined : hoverBg,
      pressedBg: disabled ? undefined : pressedBg,
      border: bw > 0 ? border : undefined,
      borderWidth: bw,
      align: "center",
      justify: "center",
      opacity: disabled ? 0.48 : 1,
      onPress: disabled ? () => {} : (o.onPress || (() => {})),
    },
    [
      ui.text(label, {
        color,
        size,
        face: o.face || (kind === "primary" || kind === "active" ? "semibold" : "medium"),
      }),
    ]
  );
}

function statusDotColor(st) {
  if (!st || !st.enabled) return "$muted";
  if (st.busy) return "#f59e0b";
  if (st.connected) return "#22c55e";
  return "#ef4444";
}

function statusLabel(st) {
  if (!st || !st.enabled) return "Offline";
  if (st.busy) return "Thinking…";
  if (st.connected) return "Connected";
  if (st.serverUrl) return "Connecting…";
  return "No daemon";
}

function linearToSrgbByte(c) {
  const clamped = c <= 0 ? 0 : c >= 1 ? 1 : c;
  const srgb = clamped <= 0.0031308 ? clamped * 12.92 : 1.055 * Math.pow(clamped, 1 / 2.4) - 0.055;
  return Math.max(0, Math.min(255, Math.round(srgb * 255)));
}

function normalizeHex(col) {
  if (typeof col === "string") return col.toLowerCase();
  if (col && typeof col.r === "number") {
    const toH = (v) => {
      const n = v > 1 ? Math.max(0, Math.min(255, Math.round(v))) : linearToSrgbByte(v);
      return (n < 16 ? "0" : "") + n.toString(16);
    };
    return "#" + toH(col.r) + toH(col.g) + toH(col.b);
  }
  return "";
}

function dockWidthFor(vw) {
  return Math.min(348, Math.max(292, Math.round(vw * 0.34)));
}

function buildToolbarSurface(vw) {
  const activeTool = safeCall(() => shapes.getTool(), "pen");
  const region = safeCall(() => shapes.getRegion(), null);
  const selShape = safeCall(() => shapes.getSelected(), null);
  const inkStyle = safeCall(() => ink.getStyle(), {});
  const curColor = normalizeHex(inkStyle.color);
  const curWidth = typeof inkStyle.width === "number" ? inkStyle.width : 4;
  const widthMode = inkStyle.widthMode === "screen" ? "screen" : "world";
  const strokeCount = safeCall(() => ink.count(), 0);
  const shapeList = safeCall(() => shapes.list(), []);
  const canUndo = safeCall(() => history.canUndo(), false);
  const canRedo = safeCall(() => history.canRedo(), false);

  const dockW = dockWidthFor(vw);
  const availLeft = 60;
  const availRight = state.dockOpen ? vw - dockW - 18 : vw - 176;
  const maxBarW = Math.max(240, availRight - availLeft);
  const compact = maxBarW < 620;

  // Row 1: tools only (plenty of breathing room even at 960x640 with dock open)
  const toolRow = [];
  for (let i = 0; i < TOOL_DEFS.length; i += 1) {
    const t = TOOL_DEFS[i];
    if (t.sep) {
      toolRow.push(ui.box({ key: "tsep." + i, w: 1, h: 14, fill: "$border" }, []));
      continue;
    }
    const isActive = activeTool === t.id;
    toolRow.push(
      studioBtn("tool." + t.id, t.label, {
        kind: isActive ? "active" : "ghost",
        padX: compact ? 4 : 7,
        h: 24,
        size: 10,
        onPress: () => {
          shapes.setTool(t.id);
          refreshAll();
        },
      })
    );
  }

  // Row 2: swatches + width + mode + contextual action
  const leftStyle = [];
  for (let i = 0; i < SWATCHES.length; i += 1) {
    const hex = SWATCHES[i];
    const isSel = curColor === hex.toLowerCase();
    leftStyle.push(
      ui.box(
        {
          key: "sw." + i,
          role: "button",
          label: "",
          w: isSel ? 18 : 16,
          h: isSel ? 18 : 16,
          radius: 9,
          fill: hex,
          border: isSel ? "#ffffff" : "#0f172a",
          borderWidth: isSel ? 2 : 1,
          onPress: () => {
            ink.setStyle({ color: hex });
            refreshAll();
          },
        },
        []
      )
    );
  }
  leftStyle.push(ui.box({ key: "ssep.w", w: 1, h: 14, fill: "$border" }, []));
  for (let i = 0; i < WIDTH_PRESETS.length; i += 1) {
    const wp = WIDTH_PRESETS[i];
    const isW = Math.abs(curWidth - wp.width) < 1.1;
    leftStyle.push(
      studioBtn("w." + wp.id, wp.label, {
        kind: isW ? "active" : "ghost",
        padX: 6,
        h: 20,
        size: 10,
        onPress: () => {
          ink.setStyle({ width: wp.width });
          refreshAll();
        },
      })
    );
  }
  leftStyle.push(
    studioBtn("w.mode", widthMode === "screen" ? "Px" : "Wu", {
      kind: "subtle",
      padX: 6,
      h: 20,
      w: 32,
      size: 10,
      onPress: () => {
        ink.setStyle({ widthMode: widthMode === "screen" ? "world" : "screen" });
        refreshAll();
      },
    })
  );
  leftStyle.push(ui.box({ key: "ssep.hist", w: 1, h: 14, fill: "$border" }, []));
  leftStyle.push(
    studioBtn("tool.undo", "Undo", {
      kind: "ghost",
      padX: 5,
      h: 20,
      w: 42,
      size: 10,
      disabled: !canUndo,
      onPress: () => {
        history.undo();
        refreshAll();
      },
    })
  );
  leftStyle.push(
    studioBtn("tool.redo", "Redo", {
      kind: "ghost",
      padX: 5,
      h: 20,
      w: 42,
      size: 10,
      disabled: !canRedo,
      onPress: () => {
        history.redo();
        refreshAll();
      },
    })
  );

  const rightCtx = [];
  if (region) {
    rightCtx.push(
      studioBtn("ctx.build", compact ? "Build" : "Build Selection", {
        kind: "primary",
        padX: compact ? 8 : 9,
        h: 22,
        size: 10,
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
    rightCtx.push(
      studioBtn("ctx.archive", "Archive", {
        kind: "subtle",
        padX: 7,
        h: 22,
        size: 10,
        onPress: () => {
          const aid = shapes.archiveRegion("Saved sketch");
          state.statusMsg = aid ? "Archived " + aid : "Nothing to archive";
          refreshAll();
        },
      })
    );
    rightCtx.push(
      studioBtn("ctx.clear-sel", "×", {
        kind: "ghost",
        padX: 5,
        h: 22,
        size: 11,
        onPress: () => {
          shapes.setRegion(null);
          refreshAll();
        },
      })
    );
  } else if (selShape !== null) {
    const found = shapeList.find((x) => x.id === selShape);
    rightCtx.push(
      studioBtn("ctx.fill", found && found.filled ? "Unfill" : "Fill", {
        kind: "subtle",
        padX: 7,
        h: 22,
        size: 10,
        onPress: () => {
          shapes.update(selShape, { filled: !(found && found.filled) });
          refreshAll();
        },
      })
    );
    rightCtx.push(
      studioBtn("ctx.del-sh", "Delete", {
        kind: "danger",
        padX: 7,
        h: 22,
        size: 10,
        onPress: () => {
          shapes.remove(selShape);
          refreshAll();
        },
      })
    );
  } else {
    rightCtx.push(
      ui.text(compact ? strokeCount + "s · " + shapeList.length + "sh" : strokeCount + " strokes · " + shapeList.length + " shapes", {
        key: "ctx.counts",
        color: "$muted",
        size: 10,
      })
    );
  }

  const approxW = compact ? Math.min(maxBarW, 548) : Math.min(maxBarW, 640);
  const center = availLeft + (availRight - availLeft) * 0.5;
  const left = Math.max(availLeft, Math.round(center - approxW * 0.5));

  return ui.col(
    {
      key: "studio.toolbar",
      pin: { left, top: 10 },
      w: approxW,
      gap: 5,
      padX: 8,
      padY: 6,
      radius: 12,
      fill: "$surface.overlay",
      border: "$border",
      borderWidth: 1,
      mouseFilter: "stop",
      shadow: { blur: 14, dy: 4, alpha: 0.32 },
    },
    [
    ui.row({ key: "tb.row1", w: "fill", gap: compact ? 2 : 3, align: "center", justify: "center" }, toolRow),
    ui.row({ key: "tb.row2", w: "fill", gap: 6, align: "center", justify: "between" }, [
      ui.row({ key: "tb.left", gap: 4, align: "center" }, leftStyle),
      ui.row({ key: "tb.right", gap: 4, align: "center" }, rightCtx),
    ]),
    ]
  );
}

function buildCollapsedPill(vw) {
  const st = safeCall(() => agent.status(), {});
  const apps = safeCall(() => ws.listApps(), []);
  const pillW = apps.length > 0 ? 156 : 134;
  const left = Math.max(12, vw - pillW - 12);
  const children = [
    ui.box({ key: "dot", w: 8, h: 8, radius: 4, fill: statusDotColor(st) }, []),
    ui.text("Agent Studio", { key: "lbl", color: "$text", size: 12, face: "semibold" }),
  ];
  if (apps.length > 0) {
    children.push(
      ui.row(
        {
          key: "app-count",
          padX: 6,
          padY: 1,
          radius: 9,
          fill: ACTIVE_BG,
          border: ACTIVE_BORDER,
          borderWidth: 1,
          align: "center",
          justify: "center",
        },
        [ui.text(String(apps.length), { color: "#dbeafe", size: 10, face: "semibold" })]
      )
    );
  }
  return ui.row(
    {
      key: "studio.pill",
      pin: { left, top: 12 },
      w: pillW,
      h: 34,
      gap: 7,
      padX: 11,
      radius: 999,
      fill: "$surface.overlay",
      border: "$border",
      borderWidth: 1,
      align: "center",
      justify: "center",
      role: "button",
      label: "Open Agent Studio",
      mouseFilter: "stop",
      hoverBg: "$surface.raised",
      shadow: { blur: 10, dy: 3, alpha: 0.28 },
      onPress: () => {
        state.dockOpen = true;
        refreshAll();
      },
    },
    children
  );
}

function buildChatTab(st, dockH) {
  const messages = safeCall(() => agent.messages(), []);
  const region = safeCall(() => shapes.getRegion(), null);
  const shapeList = safeCall(() => shapes.list(), []);
  const appList = safeCall(() => ws.listApps(), []);
  const transcriptH = Math.max(110, dockH - 294);
  const rows = [];

  if (messages.length === 0) {
    const chips = [];
    for (let i = 0; i < STARTER_PROMPTS.length; i += 1) {
      const sp = STARTER_PROMPTS[i];
      chips.push(
        studioBtn("sp." + sp.key, sp.label, {
          kind: sp.key === "sketch" && region ? "primary" : "subtle",
          padX: 8,
          h: 24,
          size: 10,
          onPress: () => {
            state.prompt = sp.text;
            state.includeSketch = sp.sketch;
            state.statusMsg = "Ready — press Build / Send";
            refreshAll();
          },
        })
      );
    }
    rows.push(
      ui.col(
        {
          key: "empty-card",
          w: "fill",
          pad: 10,
          gap: 8,
          radius: 10,
          fill: "$surface.raised",
          border: "$border",
          borderWidth: 1,
        },
        [
          ui.text("Build live mini-apps on the canvas", { color: "$text", size: 12, face: "semibold" }),
          ui.text(
            "Sketch wireframes with shapes & arrows, or pick a starter below. Agents stage drafts in the playground before publishing.",
            { color: "$muted", size: 11 }
          ),
          ui.row({ key: "sp.row1", gap: 5, align: "center" }, chips.slice(0, 2)),
          ui.row({ key: "sp.row2", gap: 5, align: "center" }, chips.slice(2, 4)),
        ]
      )
    );
  } else {
    for (let i = 0; i < messages.length; i += 1) {
      const m = messages[i];
      if (m.kind === "tool") {
        rows.push(
          ui.row(
            {
              key: "msg." + i,
              padX: 7,
              padY: 3,
              radius: 6,
              fill: "$surface.raised",
              border: "$border",
              borderWidth: 1,
            },
            [ui.text(m.text, { color: "#60a5fa", size: 10, face: "mono" })]
          )
        );
      } else if (m.kind === "error") {
        rows.push(
          ui.box(
            { key: "msg." + i, pad: 7, radius: 8, fill: "#3b1116", border: DANGER_BORDER, borderWidth: 1 },
            [ui.text(m.text, { color: "#fecaca", size: 11 })]
          )
        );
      } else if (m.kind === "user") {
        rows.push(
          ui.col(
            { key: "msg." + i, pad: 8, gap: 3, radius: 8, fill: ACTIVE_BG, border: "#3b82f6", borderWidth: 1 },
            [
              ui.text("You", { color: "#93c5fd", size: 10, face: "semibold" }),
              ui.text(m.text, { color: "#f1f5f9", size: 11 }),
            ]
          )
        );
      } else {
        rows.push(
          ui.col(
            { key: "msg." + i, pad: 8, gap: 3, radius: 8, fill: "$surface.raised", border: "$border", borderWidth: 1 },
            [
              ui.text(st.model === "iceman-contributor-free" ? "Iceman" : "Beam", {
                color: "#60a5fa",
                size: 10,
                face: "semibold",
              }),
              ui.text(m.text, { color: "$text", size: 11 }),
            ]
          )
        );
      }
    }
  }

  const controls = [];
  if (state.editingAppId) {
    controls.push(
      ui.row(
        {
          key: "edit-badge",
          w: "fill",
          gap: 6,
          align: "center",
          justify: "between",
          padX: 8,
          padY: 4,
          radius: 6,
          fill: ACTIVE_BG,
          border: ACTIVE_BORDER,
          borderWidth: 1,
        },
        [
          ui.text("Editing: " + state.editingAppId, { color: "#dbeafe", size: 10, face: "semibold" }),
          studioBtn("edit-clear", "Clear", {
            kind: "ghost",
            padX: 5,
            h: 18,
            size: 10,
            onPress: () => {
              state.editingAppId = null;
              refreshAll();
            },
          }),
        ]
      )
    );
  }

  const ctxSummary = region
    ? "Region " + Math.round(region.width) + "×" + Math.round(region.height)
    : shapeList.length + " shapes · " + appList.length + " apps";
  controls.push(
    ui.row({ key: "ctx-bar", w: "fill", gap: 6, align: "center", justify: "between" }, [
      studioBtn("inc-sketch", state.includeSketch ? "✓ Sketch Context" : "Sketch Context", {
        kind: state.includeSketch ? "active" : "subtle",
        padX: 7,
        h: 22,
        size: 10,
        onPress: () => {
          state.includeSketch = !state.includeSketch;
          refreshAll();
        },
      }),
      ui.text(ctxSummary, { color: "$muted", size: 10 }),
    ])
  );

  const errText = state.lastError || st.error;
  if (errText) {
    controls.push(ui.text(String(errText), { key: "err-inline", color: "#fca5a5", size: 10 }));
  } else if (state.statusMsg) {
    controls.push(ui.text(state.statusMsg, { key: "status-inline", color: "$muted", size: 10 }));
  }

  controls.push(
    ui.input({
      key: "prompt-input",
      value: state.prompt,
      placeholder: "Describe a mini-app or change…",
      multiline: true,
      w: "fill",
      h: 62,
      onChange: (val) => {
        state.prompt = typeof val === "string" ? val : "";
      },
      onSubmit: () => {
        sendPrompt();
      },
    })
  );

  const actionRow = [
    studioBtn("send-btn", st.busy ? "Running…" : "Build / Send", {
      kind: "primary",
      padX: 12,
      h: 28,
      size: 11,
      disabled: !st.enabled || !!st.busy,
      onPress: () => {
        sendPrompt();
      },
    }),
  ];
  if (st.busy) {
    actionRow.push(
      studioBtn("stop-btn", "Stop", {
        kind: "danger",
        padX: 10,
        h: 28,
        size: 11,
        onPress: () => {
          agent.interrupt();
          refreshAll();
        },
      })
    );
  }
  controls.push(ui.row({ key: "actions", w: "fill", gap: 6, align: "center", justify: "between" }, actionRow));

  return ui.col({ key: "tab.chat", w: "fill", gap: 6 }, [
    ui.scroll({ key: "transcript", w: "fill", h: transcriptH, pad: 1, gap: 6 }, rows),
    ui.box({ key: "div.composer", w: "fill", h: 1, fill: "$border" }, []),
    ui.col({ key: "composer", w: "fill", gap: 5 }, controls),
  ]);
}

function buildAppsTab(dockH) {
  const apps = safeCall(() => ws.listApps(), []);
  const resMap = safeCall(() => ws.listResources(), {});
  const resKeys = resMap && typeof resMap === "object" ? Object.keys(resMap) : [];
  const rows = [];

  if (apps.length === 0) {
    rows.push(
      ui.box(
        { key: "apps-empty", w: "fill", pad: 10, radius: 8, fill: "$surface.raised", border: "$border", borderWidth: 1 },
        [ui.text("No published mini-apps yet. Build one from the Build tab.", { color: "$muted", size: 11 })]
      )
    );
  } else {
    for (let i = 0; i < apps.length; i += 1) {
      const a = apps[i];
      const b = a.bounds || { x: 0, y: 0, width: 0, height: 0 };
      rows.push(
        ui.col(
          { key: "app." + a.id, w: "fill", pad: 9, gap: 5, radius: 9, fill: "$surface.raised", border: "$border", borderWidth: 1 },
          [
            ui.row({ w: "fill", gap: 8, justify: "between", align: "center" }, [
              ui.text(a.title || a.id, { color: "$text", size: 12, face: "semibold" }),
              ui.row({ padX: 6, padY: 2, radius: 8, fill: "#0f172a", border: "$border", borderWidth: 1, align: "center" }, [
                ui.text(a.id, { color: "$muted", size: 9, face: "mono" }),
              ]),
            ]),
            ui.text(
              Math.round(b.x) + ", " + Math.round(b.y) + " · " + Math.round(b.width) + "×" + Math.round(b.height),
              { color: "$muted", size: 10, face: "mono" }
            ),
            ui.row({ gap: 5 }, [
              studioBtn("focus." + a.id, "Focus", {
                kind: "subtle",
                h: 22,
                size: 10,
                onPress: () => {
                  ws.focusApp(a.id);
                },
              }),
              studioBtn("edit." + a.id, "Edit", {
                kind: "primary",
                h: 22,
                size: 10,
                onPress: () => {
                  state.editingAppId = a.id;
                  state.tab = 0;
                  refreshAll();
                },
              }),
              studioBtn("del." + a.id, "Delete", {
                kind: "danger",
                h: 22,
                size: 10,
                onPress: () => {
                  ws.removeApp(a.id);
                  if (state.editingAppId === a.id) state.editingAppId = null;
                  state.statusMsg = "Queued removal of " + a.id;
                  refreshAll();
                  if (typeof setTimeout === "function") setTimeout(refreshAll, 260);
                },
              }),
            ]),
          ]
        )
      );
    }
  }

  // Shared Resources section (Godot-style decoupled cross-app data)
  if (resKeys.length > 0) {
    rows.push(ui.text("SHARED RESOURCES", { key: "res.hdr", color: "$muted", size: 9, face: "semibold" }));
    const resRows = [];
    for (let i = 0; i < resKeys.length; i += 1) {
      const k = resKeys[i];
      let val = "";
      try {
        val = JSON.stringify(resMap[k]);
      } catch (_e) {
        val = String(resMap[k]);
      }
      if (val.length > 48) val = val.slice(0, 45) + "…";
      resRows.push(
        ui.row({ key: "res." + i, w: "fill", gap: 8, justify: "between", align: "center" }, [
          ui.text(k, { color: "#93c5fd", size: 10, face: "mono" }),
          ui.text(val, { color: "$text", size: 10, face: "mono" }),
        ])
      );
    }
    rows.push(
      ui.col({ key: "res.box", w: "fill", pad: 8, gap: 4, radius: 8, fill: "$surface.raised", border: "$border", borderWidth: 1 }, resRows)
    );
  }

  return ui.scroll({ key: "tab.apps", w: "fill", h: Math.max(150, dockH - 134), gap: 7 }, rows);
}

function buildSketchesTab(dockH) {
  const archives = safeCall(() => shapes.listArchives(), []);
  const rows = [];
  if (archives.length === 0) {
    rows.push(
      ui.box(
        { key: "arch-empty", w: "fill", pad: 10, radius: 8, fill: "$surface.raised", border: "$border", borderWidth: 1 },
        [
          ui.text(
            "No archived sketches yet. Archiving a wireframe removes canvas clutter while keeping it restorable here.",
            { color: "$muted", size: 11 }
          ),
        ]
      )
    );
  } else {
    for (let i = 0; i < archives.length; i += 1) {
      const ar = archives[i];
      rows.push(
        ui.col(
          { key: "arch." + ar.id, w: "fill", pad: 9, gap: 5, radius: 9, fill: "$surface.raised", border: "$border", borderWidth: 1 },
          [
            ui.row({ w: "fill", gap: 8, justify: "between", align: "center" }, [
              ui.text(ar.label || ar.id, { color: "$text", size: 12, face: "semibold" }),
              ui.row({ padX: 6, padY: 2, radius: 8, fill: "#0f172a", border: "$border", borderWidth: 1, align: "center" }, [
                ui.text(ar.appId || "sketch", { color: "$muted", size: 9, face: "mono" }),
              ]),
            ]),
            ui.text(
              (ar.shapeCount || 0) + " shapes · " + (ar.strokeCount || 0) + " strokes",
              { color: "$muted", size: 10 }
            ),
            studioBtn("restore." + ar.id, "Restore to Canvas", {
              kind: "primary",
              h: 24,
              size: 10,
              onPress: () => {
                const ok = shapes.restoreArchive(ar.id);
                state.statusMsg = ok ? "Restored " + ar.id : "Could not restore " + ar.id;
                refreshAll();
              },
            }),
          ]
        )
      );
    }
  }
  return ui.scroll({ key: "tab.sketches", w: "fill", h: Math.max(150, dockH - 134), gap: 7 }, rows);
}

function buildDockSurface(vw, vh) {
  const st = safeCall(() => agent.status(), {});
  const apps = safeCall(() => ws.listApps(), []);
  const archives = safeCall(() => shapes.listArchives(), []);
  const dockW = dockWidthFor(vw);
  const dockH = Math.max(220, vh - 76); // Leave room for bottom-right help button
  const left = Math.max(12, vw - dockW - 12);
  const isIceman = st.model === "iceman-contributor-free";
  if (!isIceman && (st.variant === "low" || st.variant === "medium" || st.variant === "high")) {
    state.beamVariant = st.variant;
  }

  const modelControls = [
    ui.row({ key: "model-pair", gap: 3, align: "center" }, [
      studioBtn("mdl.beam", "Beam", {
        kind: !isIceman ? "active" : "subtle",
        padX: 8,
        h: 22,
        size: 10,
        onPress: () => {
          const res = agent.setModel("beam-contributor", state.beamVariant);
          state.lastError = res && !res.ok ? res.error : null;
          refreshAll();
        },
      }),
      studioBtn("mdl.iceman", "Iceman", {
        kind: isIceman ? "active" : "subtle",
        padX: 8,
        h: 22,
        size: 10,
        onPress: () => {
          const res = agent.setModel("iceman-contributor-free");
          state.lastError = res && !res.ok ? res.error : null;
          refreshAll();
        },
      }),
      ui.row({ key: "free-chip", padX: 5, padY: 2, radius: 4, fill: "#052e16", border: "#22c55e", borderWidth: 1, align: "center" }, [
        ui.text("FREE", { color: "#86efac", size: 9, face: "semibold" }),
      ]),
    ]),
  ];

  if (!isIceman) {
    modelControls.push(
      ui.row({ key: "var-pair", gap: 2, align: "center" }, [
        studioBtn("var.low", "L", {
          kind: state.beamVariant === "low" ? "active" : "ghost",
          padX: 6,
          h: 20,
          size: 10,
          onPress: () => {
            const res = agent.setModel("beam-contributor", "low");
            if (res && res.ok) { state.beamVariant = "low"; state.lastError = null; }
            else { state.lastError = (res && res.error) || "Failed to set variant"; }
            refreshAll();
          },
        }),
        studioBtn("var.med", "M", {
          kind: state.beamVariant === "medium" ? "active" : "ghost",
          padX: 6,
          h: 20,
          size: 10,
          onPress: () => {
            const res = agent.setModel("beam-contributor", "medium");
            if (res && res.ok) { state.beamVariant = "medium"; state.lastError = null; }
            else { state.lastError = (res && res.error) || "Failed to set variant"; }
            refreshAll();
          },
        }),
        studioBtn("var.high", "H", {
          kind: state.beamVariant === "high" ? "active" : "ghost",
          padX: 6,
          h: 20,
          size: 10,
          onPress: () => {
            const res = agent.setModel("beam-contributor", "high");
            if (res && res.ok) { state.beamVariant = "high"; state.lastError = null; }
            else { state.lastError = (res && res.error) || "Failed to set variant"; }
            refreshAll();
          },
        }),
      ])
    );
  }

  let body;
  if (state.tab === 1) body = buildAppsTab(dockH);
  else if (state.tab === 2) body = buildSketchesTab(dockH);
  else body = buildChatTab(st, dockH);

  return ui.col(
    {
      key: "studio.dock",
      pin: { left, top: 12 },
      w: dockW,
      h: dockH,
      pad: 10,
      gap: 7,
      radius: 14,
      fill: "$surface.overlay",
      border: "$border",
      borderWidth: 1,
      mouseFilter: "stop",
      shadow: { blur: 18, dy: 6, alpha: 0.36 },
    },
    [
      ui.row({ key: "hdr", w: "fill", justify: "between", align: "center" }, [
        ui.row({ gap: 6, align: "center" }, [
          ui.box({ key: "dot", w: 8, h: 8, radius: 4, fill: statusDotColor(st) }, []),
          ui.text("Agent Studio", { color: "$text", size: 13, face: "semibold" }),
          ui.text(statusLabel(st), { color: "$muted", size: 10 }),
        ]),
        ui.row({ gap: 4 }, [
          studioBtn("new-sess", "New", {
            kind: "ghost",
            padX: 6,
            h: 22,
            size: 10,
            onPress: () => {
              agent.newSession();
              state.lastError = null;
              state.statusMsg = "New session ready";
              refreshAll();
            },
          }),
          studioBtn("collapse", "–", {
            kind: "ghost",
            padX: 7,
            h: 22,
            size: 12,
            onPress: () => {
              state.dockOpen = false;
              refreshAll();
            },
          }),
        ]),
      ]),
      ui.row({ key: "model-row", w: "fill", gap: 6, align: "center", justify: "between" }, modelControls),
      ui.row({ key: "tab-bar", w: "fill", gap: 4, align: "center" }, [
        studioBtn("tab.0", "Build", {
          kind: state.tab === 0 ? "active" : "subtle",
          padX: 9,
          h: 24,
          size: 10,
          onPress: () => {
            state.tab = 0;
            refreshAll();
          },
        }),
        studioBtn("tab.1", "Apps (" + apps.length + ")", {
          kind: state.tab === 1 ? "active" : "subtle",
          padX: 9,
          h: 24,
          size: 10,
          onPress: () => {
            state.tab = 1;
            refreshAll();
          },
        }),
        studioBtn("tab.2", "Sketches (" + archives.length + ")", {
          kind: state.tab === 2 ? "active" : "subtle",
          padX: 9,
          h: 24,
          size: 10,
          onPress: () => {
            state.tab = 2;
            refreshAll();
          },
        }),
      ]),
      body,
    ]
  );
}

function sendPrompt() {
  const st = safeCall(() => agent.status(), {});
  if (!st.enabled || st.busy) return;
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

exports.saveHotState = function() {
  return {
    dockOpen: state.dockOpen,
    tab: state.tab,
    prompt: state.prompt,
    includeSketch: state.includeSketch,
    editingAppId: state.editingAppId,
    beamVariant: state.beamVariant,
  };
};

exports.loadHotState = function(saved) {
  if (!saved || typeof saved !== "object") return;
  if (typeof saved.dockOpen === "boolean") state.dockOpen = saved.dockOpen;
  if (typeof saved.tab === "number" && saved.tab >= 0 && saved.tab <= 2) state.tab = saved.tab;
  if (typeof saved.prompt === "string") state.prompt = saved.prompt;
  if (typeof saved.includeSketch === "boolean") state.includeSketch = saved.includeSketch;
  if (saved.editingAppId === null || typeof saved.editingAppId === "string") state.editingAppId = saved.editingAppId;
  if (saved.beamVariant === "low" || saved.beamVariant === "medium" || saved.beamVariant === "high") {
    state.beamVariant = saved.beamVariant;
  }
};

exports.getState = function() {
  return {
    dockOpen: state.dockOpen,
    tab: state.tab,
    tool: safeCall(() => shapes.getTool(), "pen"),
    includeSketch: state.includeSketch,
  };
};
