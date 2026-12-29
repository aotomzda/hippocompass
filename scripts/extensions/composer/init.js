// Reference opt-in PsychoScript extension: floating composer overlay + world-space canvas text notes.
// Mount via `--extensions scripts/extensions`.
const cmds = require("@app/commands");
const slots = require("@app/slots");
const overlays = require("@app/overlays");
const nodes = require("@app/nodes");
const camera = require("@app/camera");
const ui = require("@rune/ui");

const OVERLAY_ID = "ext.composer";
const COMPOSER_W = 420;
const COMPOSER_H = 152;
const NOTE_W = 280;
const NOTE_H = 180;

let draft = "";
let anchorX = 240;
let anchorY = 440;
let noteSeq = 0;

function findExtensionContentId() {
  const scene = nodes.list();
  if (!scene || !Array.isArray(scene.nodes)) return null;
  const own = scene.nodes.find((n) => n.key === "editor.ext.composer");
  if (own) return own.id;
  const anyContent = scene.nodes.find((n) => n.kind === "content");
  return anyContent ? anyContent.id : null;
}

function spawnCanvasNote(title, body, worldX, worldY) {
  const parentId = findExtensionContentId();
  if (parentId === null) return null;
  noteSeq += 1;
  const cam = camera.get();
  const baseX = cam && typeof cam.centerX === "number" ? cam.centerX : 0;
  const baseY = cam && typeof cam.centerY === "number" ? cam.centerY : 0;
  const cx = typeof worldX === "number" ? worldX : baseX + (noteSeq - 1) * 28;
  const cy = typeof worldY === "number" ? worldY : baseY + (noteSeq - 1) * 28;
  const noteX = cx - NOTE_W * 0.5;
  const noteY = cy - NOTE_H * 0.5;
  return nodes.attachElement(
    parentId,
    "renderNote",
    {
      title: typeof title === "string" && title.length > 0 ? title : "Note " + noteSeq,
      body: typeof body === "string" ? body : "",
      x: noteX,
      y: noteY,
    },
    {
      key: "composer.note." + noteSeq,
      label: "Canvas Note",
      bounds: {
        x: noteX,
        y: noteY,
        width: NOTE_W,
        height: NOTE_H,
      },
    }
  );
}

function submitDraft(text) {
  const content = typeof text === "string" ? text : draft;
  if (content.trim().length === 0) return;
  const lines = content.split("\n");
  const title = lines[0].slice(0, 48);
  const body = lines.length > 1 ? lines.slice(1).join("\n") : "";
  spawnCanvasNote(title, body);
  draft = "";
  openComposerOverlay();
}

function buildComposerSurface() {
  return ui.box({ key: "composer.root" }, [
    ui.box(
      {
        key: "composer.panel",
        pin: { left: 0, top: 0 },
        w: COMPOSER_W,
        h: COMPOSER_H,
        radius: 10,
        fill: "#181c24",
        border: "#3b4252",
        borderWidth: 1,
        mouseFilter: "stop",
      },
      [
        ui.text("Composer (Enter: newline, Ctrl+Enter: post)", {
          key: "composer.hint",
          pin: { left: 12, top: 10 },
          color: "#94a3b8",
          mouseFilter: "ignore",
        }),
        ui.input({
          key: "composer.input",
          pin: { left: 12, top: 32 },
          w: COMPOSER_W - 24,
          h: 76,
          radius: 6,
          fill: "#11151c",
          border: "#475569",
          borderWidth: 1,
          color: "#f1f5f9",
          multiline: true,
          value: draft,
          placeholder: "Write a canvas note...",
          onChange: (next) => {
            draft = typeof next === "string" ? next : "";
            openComposerOverlay();
          },
          onSubmit: (next) => {
            submitDraft(next);
          },
        }),
        ui.box(
          {
            key: "composer.post",
            pin: { left: COMPOSER_W - 168, top: 116 },
            w: 74,
            h: 26,
            radius: 6,
            fill: "#2563eb",
            role: "button",
            label: "Post",
            onPress: () => {
              submitDraft(draft);
            },
          },
          [ui.text("Post", { color: "#f8fafc" })]
        ),
        ui.box(
          {
            key: "composer.close",
            pin: { left: COMPOSER_W - 86, top: 116 },
            w: 74,
            h: 26,
            radius: 6,
            fill: "#334155",
            role: "button",
            label: "Close",
            onPress: () => {
              overlays.close(OVERLAY_ID);
            },
          },
          [ui.text("Close", { color: "#e2e8f0" })]
        ),
      ]
    ),
  ]);
}

function openComposerOverlay() {
  overlays.open(OVERLAY_ID, {
    anchorX,
    anchorY,
    modal: false,
    blocksInput: false,
    zOrder: 60,
    surface: buildComposerSurface(),
  });
}

exports.enter = function () {
  cmds.register("composer.open", "onOpen");
  cmds.register("composer.close", "onClose");
  cmds.register("composer.newNote", "onNewNote");

  slots.contribute({
    slot: "menu.hold",
    id: "composer.open",
    label: "Open Composer",
    command: "composer.open",
    order: 40,
  });
  slots.contribute({
    slot: "menu.hold",
    id: "composer.newNote",
    label: "New Canvas Note",
    command: "composer.newNote",
    order: 41,
  });

  openComposerOverlay();
};

exports.onOpen = function (args) {
  if (args && typeof args.x === "number") anchorX = args.x;
  if (args && typeof args.y === "number") anchorY = args.y;
  openComposerOverlay();
};

exports.onClose = function () {
  overlays.close(OVERLAY_ID);
};

exports.onNewNote = function (args) {
  const wx = args && typeof args.worldX === "number" ? args.worldX : undefined;
  const wy = args && typeof args.worldY === "number" ? args.worldY : undefined;
  spawnCanvasNote("", "", wx, wy);
};

exports.renderNote = function (view, props) {
  const nodeId = view && typeof view.nodeId === "number" ? view.nodeId : null;
  const title = props && typeof props.title === "string" ? props.title : "";
  const body = props && typeof props.body === "string" ? props.body : "";
  const x = props && typeof props.x === "number" ? props.x : 0;
  const y = props && typeof props.y === "number" ? props.y : 0;
  const update = (nextTitle, nextBody) => {
    if (nodeId === null) return;
    nodes.setElement(nodeId, {
      props: { title: nextTitle, body: nextBody, x, y },
    });
  };
  return ui.box(
    {
      key: "note.card",
      pin: { left: x, top: y },
      w: NOTE_W,
      h: NOTE_H,
      radius: 10,
      fill: "#1e2430",
      border: "#475569",
      borderWidth: 1,
      mouseFilter: "stop",
    },
    [
      ui.input({
        key: "note.title",
        pin: { left: 10, top: 10 },
        w: NOTE_W - 20,
        h: 32,
        radius: 6,
        fill: "#141923",
        border: "#334155",
        borderWidth: 1,
        color: "#f8fafc",
        multiline: false,
        value: title,
        placeholder: "Title",
        onChange: (next) => update(typeof next === "string" ? next : "", body),
        onSubmit: (next) => update(typeof next === "string" ? next : "", body),
      }),
      ui.input({
        key: "note.body",
        pin: { left: 10, top: 50 },
        w: NOTE_W - 20,
        h: NOTE_H - 60,
        radius: 6,
        fill: "#141923",
        border: "#334155",
        borderWidth: 1,
        color: "#e2e8f0",
        multiline: true,
        value: body,
        placeholder: "Write note...",
        onChange: (next) => update(title, typeof next === "string" ? next : ""),
        onSubmit: (next) => update(title, typeof next === "string" ? next : ""),
      }),
    ]
  );
};
