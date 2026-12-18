//! Hippocompass Rune desktop client — first conversational UI slice.
//!
//! Left: TheBrain-style focus-centered Plex on a pure-black OLED canvas (monochrome
//! with a restrained amber accent). Right: OpenCode-style conversation transcript
//! backed by the local Hippocompass server, which proxies the OpenCode server and
//! Voxtype. Composer supports click-to-record / click-to-stop voice clips that are
//! transcribed separately from sending.

#![forbid(unsafe_code)]

mod backend;

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use hippocompass_core::{APP_NAME, ChatEvent, GraphResponse, LinkKind, Thought, ThoughtId};
use rune::tok::type_;
use rune::{
    AppSpec, Color, Cx, El, LineCap, ScrollSpec, Shape, TextEdit, TextStyle, Tx, Waker, canvas,
    col, el, row, text, text_input,
};
use tokio::sync::mpsc::UnboundedSender;

use backend::{MicState, ServerMsg, UiCommand};

// ---------------------------------------------------------------------------
// Pure-black OLED palette — no pure white text, monochrome with subtle amber.
// ---------------------------------------------------------------------------

// Rune colors are linear; these values target OLED-friendly sRGB tones:
// pure black canvas, very dark lifted surfaces, light-grey (never white) text,
// and a restrained warm-amber accent.
const BG: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
}; // pure black #000
const SURFACE: Color = Color {
    r: 0.0035,
    g: 0.0035,
    b: 0.0048,
    a: 1.0,
}; // ~#0C0C10
const SURFACE2: Color = Color {
    r: 0.0065,
    g: 0.0062,
    b: 0.0088,
    a: 1.0,
}; // ~#14141A
const BORDER: Color = Color {
    r: 0.016,
    g: 0.015,
    b: 0.021,
    a: 1.0,
}; // ~#24232B
const TEXT: Color = Color {
    r: 0.58,
    g: 0.57,
    b: 0.64,
    a: 1.0,
}; // light grey, not white
const TEXT_DIM: Color = Color {
    r: 0.31,
    g: 0.30,
    b: 0.36,
    a: 1.0,
};
const TEXT_FAINT: Color = Color {
    r: 0.15,
    g: 0.14,
    b: 0.185,
    a: 1.0,
};
const ACCENT: Color = Color {
    r: 0.456,
    g: 0.283,
    b: 0.078,
    a: 1.0,
}; // muted amber/gold
const ACCENT_DIM: Color = Color {
    r: 0.14,
    g: 0.09,
    b: 0.035,
    a: 1.0,
};
const LINK_CHILD: Color = Color {
    r: 0.024,
    g: 0.023,
    b: 0.034,
    a: 1.0,
};
const ERROR: Color = Color {
    r: 0.48,
    g: 0.15,
    b: 0.15,
    a: 1.0,
};
const OK: Color = Color {
    r: 0.21,
    g: 0.34,
    b: 0.25,
    a: 1.0,
};

const WINDOW: (f32, f32) = (1280.0, 820.0);
const TOP_H: f32 = 50.0;
const MODEL_LABEL: &str = "beam-contributor · free";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relation {
    Parent,
    Child,
    Jump,
}

struct Neighbor<'a> {
    thought: &'a Thought,
    relation: Relation,
}

// ---------------------------------------------------------------------------
// UI state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone)]
struct Message {
    id: String,
    role: Role,
    text: String,
    streaming: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivityStatus {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone)]
struct Activity {
    call_id: String,
    label: String,
    detail: String,
    status: ActivityStatus,
    summary: Option<String>,
}

#[derive(Debug, Clone)]
struct ActionCard {
    kind: String,
    id: i64,
    title: String,
    detail: Option<String>,
    undone: bool,
    busy: bool,
}

#[derive(Debug, Clone)]
enum Item {
    Message(Message),
    Activity(Activity),
    Action(ActionCard),
    Notice { text: String, error: bool },
}

struct State {
    cmd_tx: UnboundedSender<UiCommand>,
    msg_rx: Receiver<ServerMsg>,
    cmd_rx: Option<tokio::sync::mpsc::UnboundedReceiver<UiCommand>>,
    msg_tx: Option<std::sync::mpsc::Sender<ServerMsg>>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
    runtime_started: bool,
    graph: GraphResponse,
    active: Option<ThoughtId>,
    items: Vec<Item>,
    draft: TextEdit,
    mic: MicState,
    busy: bool,
    local_seq: u64,
}

fn init() -> State {
    let (cmd_tx, cmd_rx, msg_tx, msg_rx) = backend::channels();
    State {
        cmd_tx,
        msg_rx,
        cmd_rx: Some(cmd_rx),
        msg_tx: Some(msg_tx),
        waker_slot: Arc::new(Mutex::new(None)),
        runtime_started: false,
        graph: GraphResponse {
            thoughts: Vec::new(),
            links: Vec::new(),
        },
        active: None,
        items: Vec::new(),
        draft: TextEdit::default(),
        mic: MicState::Idle,
        busy: false,
        local_seq: 0,
    }
}

fn setup(state: &mut State, waker: Waker) {
    if state.runtime_started {
        return;
    }
    state.runtime_started = true;
    if let Ok(mut slot) = state.waker_slot.lock() {
        *slot = Some(waker.clone());
    }
    if let (Some(cmd_rx), Some(msg_tx)) = (state.cmd_rx.take(), state.msg_tx.take()) {
        backend::spawn_runtime(cmd_rx, state.cmd_tx.clone(), msg_tx, waker);
    }
}

fn poll(state: &mut State, _now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    loop {
        match state.msg_rx.try_recv() {
            Ok(message) => {
                apply_server_msg(state, message);
                changed = true;
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
    if changed {
        tx.instant();
    }
    changed
}

fn apply_server_msg(state: &mut State, message: ServerMsg) {
    match message {
        ServerMsg::Graph(graph) => {
            state.graph = graph;
            if let Some(active) = state.active
                && state
                    .graph
                    .thoughts
                    .iter()
                    .any(|thought| thought.id == active)
            {
                return;
            }
            state.active = choose_initial_focus(&state.graph);
        }
        ServerMsg::History(history) => {
            if state.items.is_empty() {
                for message in history {
                    if message.text.trim().is_empty() {
                        continue;
                    }
                    let role = if message.role == "user" {
                        Role::User
                    } else {
                        Role::Assistant
                    };
                    state.items.push(Item::Message(Message {
                        id: message.id,
                        role,
                        text: message.text,
                        streaming: false,
                    }));
                }
            }
        }
        ServerMsg::ChatEvent(event) => apply_chat_event(state, event),
        ServerMsg::ChatError(message) => {
            state.busy = false;
            state.items.push(Item::Notice {
                text: message,
                error: true,
            });
        }
        ServerMsg::UndoDone { kind, id } => {
            if let Some(card) = find_action_mut(&mut state.items, &kind, id) {
                card.busy = false;
                card.undone = true;
            }
        }
        ServerMsg::UndoError { kind, id, message } => {
            if let Some(card) = find_action_mut(&mut state.items, &kind, id) {
                card.busy = false;
            }
            state.items.push(Item::Notice {
                text: message,
                error: true,
            });
        }
        ServerMsg::MicState(mic) => state.mic = mic,
        ServerMsg::Transcript(text) => {
            let text = text.trim();
            if !text.is_empty() {
                let mut next = state.draft.text.clone();
                if !next.is_empty() && !next.ends_with(char::is_whitespace) {
                    next.push(' ');
                }
                next.push_str(text);
                state.draft = TextEdit::new(next);
            }
        }
        ServerMsg::MicError(message) => {
            state.mic = MicState::Idle;
            state.items.push(Item::Notice {
                text: message,
                error: true,
            });
        }
    }
}

fn choose_initial_focus(graph: &GraphResponse) -> Option<ThoughtId> {
    graph
        .thoughts
        .iter()
        .max_by_key(|thought| {
            let degree = graph
                .links
                .iter()
                .filter(|link| link.source == thought.id || link.target == thought.id)
                .count();
            (degree, std::cmp::Reverse(thought.id.0))
        })
        .map(|thought| thought.id)
}

fn apply_chat_event(state: &mut State, event: ChatEvent) {
    match event {
        ChatEvent::User { .. } => {
            // The UI already echoes the user's message locally on send.
        }
        ChatEvent::TurnStarted { message_id } => {
            state.busy = true;
            ensure_assistant(&mut state.items, &message_id);
        }
        ChatEvent::TextDelta { message_id, delta } => {
            state.busy = true;
            let message = ensure_assistant(&mut state.items, &message_id);
            message.text.push_str(&delta);
            message.streaming = true;
        }
        ChatEvent::ReasoningDelta { .. } => {}
        ChatEvent::ToolStarted {
            call_id,
            name,
            input,
        } => {
            state.busy = true;
            let (label, detail) = describe_tool(&name, &input);
            state.items.push(Item::Activity(Activity {
                call_id,
                label,
                detail,
                status: ActivityStatus::Running,
                summary: None,
            }));
        }
        ChatEvent::ToolFinished {
            call_id,
            name: _,
            ok,
            summary,
        } => {
            if let Some(activity) = state.items.iter_mut().rev().find_map(|item| match item {
                Item::Activity(activity) if activity.call_id == call_id => Some(activity),
                _ => None,
            }) {
                activity.status = if ok {
                    ActivityStatus::Done
                } else {
                    ActivityStatus::Failed
                };
                activity.summary = summary.map(|text| first_line(&text, 160));
            }
        }
        ChatEvent::ActionCard {
            kind,
            id,
            title,
            detail,
        } => {
            state.items.push(Item::Action(ActionCard {
                kind,
                id,
                title,
                detail,
                undone: false,
                busy: false,
            }));
            let _ = state.cmd_tx.send(UiCommand::FetchGraph);
        }
        ChatEvent::TurnFinished { outcome } => {
            state.busy = false;
            for item in &mut state.items {
                if let Item::Message(message) = item
                    && message.streaming
                {
                    message.streaming = false;
                }
            }
            if outcome == "failed" {
                state.items.push(Item::Notice {
                    text: "The agent turn failed. Check the OpenCode server log if this repeats."
                        .to_owned(),
                    error: true,
                });
            }
        }
        ChatEvent::Error { message } => {
            state.busy = false;
            state.items.push(Item::Notice {
                text: message,
                error: true,
            });
        }
    }
}

fn ensure_assistant<'a>(items: &'a mut Vec<Item>, message_id: &str) -> &'a mut Message {
    let index = match items
        .iter()
        .position(|item| matches!(item, Item::Message(message) if message.id == message_id))
    {
        Some(index) => index,
        None => {
            items.push(Item::Message(Message {
                id: message_id.to_owned(),
                role: Role::Assistant,
                text: String::new(),
                streaming: true,
            }));
            items.len() - 1
        }
    };
    match &mut items[index] {
        Item::Message(message) => message,
        _ => unreachable!("assistant slot is a message"),
    }
}

fn describe_tool(name: &str, input: &serde_json::Value) -> (String, String) {
    if let Some(agent) = input.get("agent").and_then(serde_json::Value::as_str) {
        let detail = input
            .get("description")
            .and_then(serde_json::Value::as_str)
            .or_else(|| input.get("prompt").and_then(serde_json::Value::as_str))
            .unwrap_or("");
        return (format!("Subagent · {agent}"), first_line(detail, 120));
    }
    if name.starts_with("hippocompass_") {
        let detail = input
            .get("title")
            .or_else(|| input.get("query"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        return (pretty_tool(name), first_line(detail, 120));
    }
    let detail = serde_json::to_string(input).unwrap_or_default();
    let label = if name == "tool" { "Tool" } else { name };
    (label.to_owned(), first_line(&detail, 120))
}

fn pretty_tool(name: &str) -> String {
    name.trim_start_matches("hippocompass_").replace('_', " ")
}

fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    if line.chars().count() <= max {
        line.to_owned()
    } else {
        let mut out: String = line.chars().take(max).collect();
        out.push('…');
        out
    }
}

fn find_action_mut<'a>(items: &'a mut [Item], kind: &str, id: i64) -> Option<&'a mut ActionCard> {
    items.iter_mut().rev().find_map(|item| match item {
        Item::Action(card) if card.kind == kind && card.id == id => Some(card),
        _ => None,
    })
}

fn send_current(state: &mut State) {
    let text = state.draft.text.trim().to_owned();
    if text.is_empty() {
        return;
    }
    state.local_seq += 1;
    state.items.push(Item::Message(Message {
        id: format!("local-{}", state.local_seq),
        role: Role::User,
        text: text.clone(),
        streaming: false,
    }));
    state.draft = TextEdit::new("");
    state.busy = true;
    let _ = state.cmd_tx.send(UiCommand::SendChat(text));
}

fn toggle_mic(state: &mut State) {
    if state.mic != MicState::Transcribing {
        let _ = state.cmd_tx.send(UiCommand::ToggleMic);
    }
}

fn undo_action(state: &mut State, kind: String, id: i64) {
    if let Some(card) = find_action_mut(&mut state.items, &kind, id) {
        if card.undone || card.busy {
            return;
        }
        card.busy = true;
    }
    let _ = state.cmd_tx.send(UiCommand::Undo { kind, id });
}

// ---------------------------------------------------------------------------
// View
// ---------------------------------------------------------------------------

fn view(state: &State, cx: &mut Cx<State>) -> El {
    let (win_w, win_h) = cx.window_size();
    let main_h = (win_h - TOP_H).max(0.0);
    // Slender/tall windows (e.g. two apps tiled side by side): Plex on top,
    // conversation below. Landscape/square: Plex left, conversation right.
    let portrait = win_h > win_w;
    let main = if portrait {
        col()
            .key("main")
            .w_full()
            .h(0.0)
            .grow(1.0)
            .min_h(0.0)
            .gap(0.0)
            .child(plex_panel(state, win_w, main_h / 2.0, true))
            .child(chat_panel(state, true))
    } else {
        row()
            .key("main")
            .w_full()
            .h(0.0)
            .grow(1.0)
            .min_h(0.0)
            .gap(0.0)
            .child(plex_panel(state, win_w / 2.0, main_h, false))
            .child(chat_panel(state, false))
    };
    col()
        .key("root")
        .w_full()
        .h_full()
        .gap(0.0)
        .fill(BG)
        .child(top_bar(state, win_w))
        .child(main)
}

fn top_bar(state: &State, width: f32) -> El {
    let compact = width < 560.0;
    let status = if state.busy {
        if compact {
            "thinking"
        } else {
            "Hippocompass · thinking"
        }
    } else if compact {
        "ready"
    } else {
        "Hippocompass · ready"
    };
    let status_color = if state.busy { ACCENT } else { TEXT_DIM };
    let mut bar = row()
        .key("topbar")
        .w_full()
        .h(TOP_H)
        .px(18.0)
        .gap(12.0)
        .fill(BG)
        .border(1.0, BORDER)
        .child(
            text("HIPPOCOMPASS")
                .font(TextStyle::new(14.0, 700.0))
                .color(TEXT),
        );
    if width >= 720.0 {
        bar = bar.child(
            text("capture · connect · remember")
                .font(TextStyle::new(12.0, 450.0))
                .color(TEXT_FAINT),
        );
    }
    bar = bar.child(el().grow(1.0)).child(
        text(status)
            .font(TextStyle::new(12.0, 550.0))
            .color(status_color),
    );
    if width >= 880.0 {
        bar = bar.child(
            text(format!("OpenCode · {MODEL_LABEL}"))
                .font(TextStyle::new(11.0, 450.0))
                .color(TEXT_FAINT),
        );
    }
    bar
}

fn plex_panel(state: &State, panel_w: f32, panel_h: f32, portrait: bool) -> El {
    let active = state
        .active
        .and_then(|id| state.graph.thoughts.iter().find(|thought| thought.id == id))
        .or_else(|| state.graph.thoughts.first());

    let panel = if portrait {
        el().key("plex").w_full().h(0.0).grow(1.0).min_h(0.0)
    } else {
        el().key("plex").w(0.0).grow(1.0).min_w(0.0).h_full()
    };
    let mut panel = panel.fill(BG).border(1.0, BORDER);

    panel = panel.child(
        row()
            .key("plex-header")
            .absolute(18.0, 14.0)
            .gap(8.0)
            .child(
                text("PLEX")
                    .font(TextStyle::new(11.0, 700.0))
                    .color(TEXT_FAINT),
            )
            .child(
                text(if panel_w >= 520.0 {
                    "focus-centered graph"
                } else {
                    "focus graph"
                })
                .font(TextStyle::new(11.0, 450.0))
                .color(TEXT_FAINT),
            ),
    );

    let Some(active) = active else {
        return panel.child(
            col()
                .key("plex-empty")
                .absolute(
                    (panel_w / 2.0 - 130.0).max(16.0),
                    (panel_h / 2.0 - 30.0).max(60.0),
                )
                .w(260.0)
                .gap(6.0)
                .center()
                .child(
                    text("No thoughts yet")
                        .font(TextStyle::new(15.0, 600.0))
                        .color(TEXT_DIM),
                )
                .child(
                    text("Ask Hippocompass to capture a thought.")
                        .font(type_::BODY)
                        .color(TEXT_FAINT),
                ),
        );
    };

    // Classify direct neighbors: parents go above, children below, jumps stay
    // horizontal (parallel) beside the focused thought.
    let mut neighbors: Vec<Neighbor<'_>> = Vec::new();
    for link in &state.graph.links {
        let other_id = if link.source == active.id {
            Some(link.target)
        } else if link.target == active.id {
            Some(link.source)
        } else {
            None
        };
        let Some(other_id) = other_id else { continue };
        let Some(thought) = state
            .graph
            .thoughts
            .iter()
            .find(|thought| thought.id == other_id)
        else {
            continue;
        };
        let relation = match link.kind {
            LinkKind::Jump => Relation::Jump,
            LinkKind::Child if link.target == active.id => Relation::Parent,
            LinkKind::Child => Relation::Child,
        };
        if let Some(existing) = neighbors
            .iter_mut()
            .find(|neighbor| neighbor.thought.id == thought.id)
        {
            // Hierarchy wins over a parallel jump when both exist.
            if existing.relation == Relation::Jump && relation != Relation::Jump {
                existing.relation = relation;
            }
        } else {
            neighbors.push(Neighbor { thought, relation });
        }
    }
    neighbors.sort_by_key(|neighbor| neighbor.thought.id.0);

    let center_x = panel_w / 2.0;
    let usable_h = (panel_h - 96.0).max(150.0);
    let vertical_gap = (usable_h * 0.28).clamp(80.0, 360.0);
    let center_y = panel_h * 0.5;
    let parent_y = (center_y - vertical_gap).max(68.0);
    let child_y = (center_y + vertical_gap).min((panel_h - 58.0).max(parent_y + 40.0));
    let center = [center_x, center_y];

    let parents: Vec<&Neighbor<'_>> = neighbors
        .iter()
        .filter(|neighbor| neighbor.relation == Relation::Parent)
        .collect();
    let children: Vec<&Neighbor<'_>> = neighbors
        .iter()
        .filter(|neighbor| neighbor.relation == Relation::Child)
        .collect();
    let jumps: Vec<&Neighbor<'_>> = neighbors
        .iter()
        .filter(|neighbor| neighbor.relation == Relation::Jump)
        .collect();

    let mut placed: Vec<(&Neighbor<'_>, [f32; 2])> = Vec::new();
    for (neighbor, position) in parents
        .iter()
        .zip(row_positions(&parents, panel_w, parent_y))
    {
        placed.push((neighbor, position));
    }
    for (neighbor, position) in children
        .iter()
        .zip(row_positions(&children, panel_w, child_y))
    {
        placed.push((neighbor, position));
    }

    // Parallel jumps: horizontal neighbors at the same y as the active thought.
    let horizontal_gap = (panel_w * 0.20).clamp(76.0, 240.0);
    let mut right_edge = center_x + horizontal_gap;
    let mut left_edge = center_x - horizontal_gap;
    for (index, neighbor) in jumps.iter().enumerate() {
        let (width, _, _, _) = node_size(&neighbor.thought.title, false);
        let position = if index % 2 == 0 {
            let left = right_edge;
            right_edge = left + width + 14.0;
            [left + width / 2.0, center_y]
        } else {
            let right = left_edge;
            left_edge = right - width - 14.0;
            [right - width / 2.0, center_y]
        };
        placed.push((neighbor, position));
    }

    // Subtle focus halo behind the active node.
    let (active_width, _, _, _) = node_size(&active.title, true);
    let halo = (active_width / 2.0 + 42.0).max(92.0);
    panel = panel.child(
        el().key("plex-halo")
            .absolute(center_x - halo, center_y - halo)
            .size(halo * 2.0, halo * 2.0)
            .radius(halo)
            .border(
                1.0,
                Color {
                    r: 0.02,
                    g: 0.018,
                    b: 0.028,
                    a: 1.0,
                },
            ),
    );

    // Links: parent→focus→child in subtle grey; parallel jumps in amber.
    let mut shape = Shape::new();
    for (neighbor, position) in &placed {
        let color = match neighbor.relation {
            Relation::Jump => ACCENT_DIM,
            Relation::Parent | Relation::Child => LINK_CHILD,
        };
        let width = if neighbor.relation == Relation::Jump {
            1.8
        } else {
            1.3
        };
        shape = shape.line(center, *position, width, LineCap::Round, color);
    }
    if !placed.is_empty() {
        shape = shape.view_box(panel_w, panel_h);
        panel = panel.child(
            canvas(shape)
                .key("plex-links")
                .absolute(0.0, 0.0)
                .size(panel_w, panel_h),
        );
    }

    for (neighbor, position) in &placed {
        let jump_related = neighbor.relation == Relation::Jump;
        panel = panel.child(thought_node(
            neighbor.thought,
            position[0],
            position[1],
            false,
            jump_related,
        ));
    }

    // Active thought at the center.
    panel = panel.child(thought_node(active, center_x, center_y, true, false));

    // Footer legend.
    let legend = if panel_w >= 540.0 {
        "parents top · children bottom · amber = parallel jump · click a thought to focus"
    } else {
        "parents top · children bottom · amber = jump"
    };
    panel = panel.child(
        text(legend)
            .key("plex-legend")
            .absolute(18.0, (panel_h - 28.0).max(0.0))
            .font(TextStyle::new(10.5, 450.0))
            .color(TEXT_FAINT),
    );

    panel
}

fn row_positions(nodes: &[&Neighbor<'_>], panel_w: f32, y: f32) -> Vec<[f32; 2]> {
    if nodes.is_empty() {
        return Vec::new();
    }
    let widths: Vec<f32> = nodes
        .iter()
        .map(|neighbor| node_size(&neighbor.thought.title, false).0)
        .collect();
    let available = (panel_w - 36.0).max(80.0);
    let gap = if nodes.len() > 1 {
        let sum: f32 = widths.iter().sum();
        ((available - sum) / (nodes.len() - 1) as f32).clamp(6.0, 40.0)
    } else {
        0.0
    };
    let total = widths.iter().sum::<f32>() + gap * (nodes.len() - 1) as f32;
    let mut x = panel_w / 2.0 - total / 2.0;
    let mut positions = Vec::with_capacity(nodes.len());
    for width in widths {
        positions.push([x + width / 2.0, y]);
        x += width + gap;
    }
    positions
}

fn node_size(title: &str, active: bool) -> (f32, f32, f32, f32) {
    let chars = title.chars().count() as f32;
    if active {
        ((chars * 10.0 + 46.0).clamp(104.0, 260.0), 50.0, 15.0, 650.0)
    } else {
        ((chars * 8.0 + 30.0).clamp(68.0, 190.0), 36.0, 12.5, 540.0)
    }
}

fn thought_node(thought: &Thought, cx: f32, cy: f32, active: bool, jump_related: bool) -> El {
    let (width, height, size, weight) = node_size(&thought.title, active);
    let fill = if active { SURFACE2 } else { SURFACE };
    let border_color = if active {
        ACCENT
    } else if jump_related {
        ACCENT_DIM
    } else {
        BORDER
    };
    let text_color = if active {
        TEXT
    } else if jump_related {
        Color {
            r: 0.42,
            g: 0.33,
            b: 0.2,
            a: 1.0,
        }
    } else {
        TEXT_DIM
    };
    let id = thought.id;
    let mut node = el()
        .key(format!("node-{}", thought.id.0))
        .absolute(cx - width / 2.0, cy - height / 2.0)
        .size(width, height)
        .radius(height / 2.0)
        .fill(fill)
        .border(if active { 1.5 } else { 1.0 }, border_color)
        .child(
            col().w_full().h_full().center().px(12.0).child(
                text(thought.title.clone())
                    .font(TextStyle::new(size, weight))
                    .color(text_color)
                    .max_lines(1)
                    .truncate(),
            ),
        );
    if !active {
        node = node.on_press(move |state: &mut State| {
            state.active = Some(id);
        });
    }
    node
}

fn chat_panel(state: &State, portrait: bool) -> El {
    let header = row()
        .key("chat-header")
        .w_full()
        .h(44.0)
        .px(18.0)
        .gap(8.0)
        .fill(BG)
        .child(
            text("CONVERSATION")
                .font(TextStyle::new(11.0, 700.0))
                .color(TEXT_FAINT),
        )
        .child(el().grow(1.0))
        .child(
            text(if state.busy {
                "thinking…"
            } else {
                "OpenCode proxy · live"
            })
            .font(TextStyle::new(11.0, 500.0))
            .color(if state.busy { ACCENT } else { TEXT_FAINT }),
        );

    let mut transcript = col()
        .key("transcript")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(14.0)
        .px(18.0)
        .py(14.0)
        .scroll(ScrollSpec::stick_bottom());

    if state.items.is_empty() {
        transcript = transcript.child(
            col()
                .key("transcript-intro")
                .gap(6.0)
                .child(
                    text("Talk to Hippocompass.")
                        .font(TextStyle::new(16.0, 600.0))
                        .color(TEXT_DIM),
                )
                .child(
                    text("Ask it to capture an idea, add English or Japanese vocabulary, connect thoughts, or quiz you on request. It delegates graph writes to the Curator and keeps the conversation moving.")
                        .font(type_::BODY)
                        .color(TEXT_FAINT)
                        .wrap(),
                ),
        );
    }

    for (index, item) in state.items.iter().enumerate() {
        transcript = transcript.child(render_item(index, item));
    }

    let composer = composer(state);

    let panel = if portrait {
        col().key("chat").w_full().h(0.0).grow(1.0).min_h(0.0)
    } else {
        col().key("chat").w(0.0).grow(1.0).min_w(0.0).h_full()
    };
    panel
        .gap(0.0)
        .fill(BG)
        .border(1.0, BORDER)
        .child(header)
        .child(transcript)
        .child(composer)
}

fn render_item(index: usize, item: &Item) -> El {
    match item {
        Item::Message(message) => render_message(index, message),
        Item::Activity(activity) => render_activity(index, activity),
        Item::Action(card) => render_action(index, card),
        Item::Notice {
            text: message,
            error,
        } => text(message.clone())
            .key(format!("notice-{index}"))
            .font(TextStyle::new(12.0, 480.0))
            .color(if *error { ERROR } else { TEXT_DIM })
            .wrap(),
    }
}

fn render_message(index: usize, message: &Message) -> El {
    match message.role {
        Role::User => col()
            .key(format!("msg-{index}"))
            .w_full()
            .gap(4.0)
            .px(12.0)
            .py(10.0)
            .radius(10.0)
            .fill(SURFACE)
            .border(1.0, BORDER)
            .child(
                text("YOU")
                    .font(TextStyle::new(10.0, 700.0))
                    .color(TEXT_FAINT),
            )
            .child(
                text(message.text.clone())
                    .font(type_::BODY)
                    .color(TEXT)
                    .wrap(),
            ),
        Role::Assistant => {
            if message.text.is_empty() && !message.streaming {
                return el().key(format!("msg-{index}")).size(0.0, 0.0);
            }
            let mut block = col().key(format!("msg-{index}")).w_full().gap(4.0).child(
                row().gap(6.0).child(
                    text("HIPPOCOMPASS")
                        .font(TextStyle::new(10.0, 700.0))
                        .color(ACCENT_DIM),
                ),
            );
            let body = if message.text.is_empty() {
                "…".to_owned()
            } else {
                message.text.clone()
            };
            block = block.child(text(body).font(type_::BODY).color(TEXT).wrap());
            if message.streaming {
                block = block.child(
                    text("streaming…")
                        .font(TextStyle::new(10.0, 450.0))
                        .color(TEXT_FAINT),
                );
            }
            block
        }
    }
}

fn render_activity(index: usize, activity: &Activity) -> El {
    let (status_word, dot_color) = match activity.status {
        ActivityStatus::Running => ("running", ACCENT),
        ActivityStatus::Done => ("done", OK),
        ActivityStatus::Failed => ("failed", ERROR),
    };
    let mut block = col()
        .key(format!("activity-{index}"))
        .w_full()
        .gap(4.0)
        .px(12.0)
        .py(9.0)
        .radius(9.0)
        .fill(SURFACE)
        .border(1.0, BORDER)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    el().key(format!("activity-dot-{index}"))
                        .size(7.0, 7.0)
                        .radius(4.0)
                        .fill(dot_color),
                )
                .child(
                    text(activity.label.clone())
                        .font(TextStyle::new(12.0, 620.0))
                        .color(TEXT_DIM),
                )
                .child(el().grow(1.0))
                .child(
                    text(status_word)
                        .font(TextStyle::new(10.5, 500.0))
                        .color(TEXT_FAINT),
                ),
        );
    if !activity.detail.is_empty() {
        block = block.child(
            text(activity.detail.clone())
                .font(TextStyle::new(12.0, 450.0))
                .color(TEXT_FAINT)
                .wrap()
                .max_lines(2),
        );
    }
    if let Some(summary) = &activity.summary {
        block = block.child(
            text(summary.clone())
                .font(TextStyle::new(11.5, 450.0))
                .color(TEXT_DIM)
                .wrap()
                .max_lines(2),
        );
    }
    block
}

fn render_action(index: usize, card: &ActionCard) -> El {
    let button = if card.undone {
        el().px(10.0).py(4.0).radius(6.0).border(1.0, BORDER).child(
            text("Undone")
                .font(TextStyle::new(11.0, 600.0))
                .color(TEXT_FAINT),
        )
    } else {
        let kind = card.kind.clone();
        let id = card.id;
        let label = if card.busy { "Undoing…" } else { "Undo" };
        let mut button = el()
            .key(format!("undo-{index}"))
            .px(10.0)
            .py(4.0)
            .radius(6.0)
            .border(1.0, ACCENT_DIM)
            .child(
                text(label)
                    .font(TextStyle::new(11.0, 600.0))
                    .color(if card.busy { TEXT_FAINT } else { ACCENT }),
            );
        if !card.busy {
            button = button.on_press(move |state: &mut State| {
                undo_action(state, kind.clone(), id);
            });
        }
        button
    };

    let mut block = col()
        .key(format!("action-{index}"))
        .w_full()
        .gap(5.0)
        .px(12.0)
        .py(10.0)
        .radius(10.0)
        .fill(SURFACE2)
        .border(1.0, ACCENT_DIM)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    text("ACTION")
                        .font(TextStyle::new(10.0, 700.0))
                        .color(ACCENT),
                )
                .child(el().grow(1.0))
                .child(button),
        )
        .child(
            text(card.title.clone())
                .font(TextStyle::new(13.0, 620.0))
                .color(TEXT)
                .wrap(),
        );
    if let Some(detail) = &card.detail {
        block = block.child(
            text(detail.clone())
                .font(TextStyle::new(11.5, 450.0))
                .color(TEXT_FAINT)
                .wrap(),
        );
    }
    block
}

fn composer(state: &State) -> El {
    let input = text_input(&state.draft, type_::BODY)
        .key("composer")
        .label("Message Hippocompass")
        .placeholder("Message Hippocompass…", TEXT_FAINT)
        .color(TEXT)
        .grow(1.0)
        .h(44.0)
        .padding(12.0)
        .radius(10.0)
        .fill(SURFACE)
        .border(1.0, BORDER)
        .on_edit(|state: &mut State| &mut state.draft)
        .on_submit(|state: &mut State, _| send_current(state));

    let mic_button = match state.mic {
        MicState::Idle => el()
            .key("mic")
            .size(44.0, 44.0)
            .center()
            .radius(10.0)
            .fill(SURFACE)
            .border(1.0, BORDER)
            .child(mic_icon(MicState::Idle, TEXT_DIM))
            .on_press(|state: &mut State| toggle_mic(state)),
        MicState::Recording => el()
            .key("mic")
            .size(44.0, 44.0)
            .center()
            .radius(10.0)
            .fill(SURFACE2)
            .border(1.0, ACCENT)
            .child(mic_icon(MicState::Recording, ACCENT))
            .on_press(|state: &mut State| toggle_mic(state)),
        MicState::Transcribing => el()
            .key("mic")
            .size(44.0, 44.0)
            .center()
            .radius(10.0)
            .fill(SURFACE)
            .border(1.0, BORDER)
            .child(mic_icon(MicState::Transcribing, TEXT_FAINT)),
    };

    let send_button = el()
        .key("send")
        .h(44.0)
        .px(16.0)
        .center()
        .radius(10.0)
        .fill(ACCENT)
        .child(text("Send").font(TextStyle::new(13.0, 700.0)).color(BG))
        .on_press(|state: &mut State| send_current(state));

    let (hint, hint_color) = match state.mic {
        MicState::Idle => (
            "Click the mic to start a voice clip; click it again to stop. The Voxtype transcript lands in the composer — Send is separate, and you can stage several clips.",
            TEXT_FAINT,
        ),
        MicState::Recording => (
            "Recording… click the stop button in the composer to finish this clip.",
            ACCENT,
        ),
        MicState::Transcribing => ("Transcribing with Voxtype…", TEXT_DIM),
    };

    col()
        .key("composer-shell")
        .w_full()
        .px(16.0)
        .pt(8.0)
        .pb(14.0)
        .gap(7.0)
        .fill(BG)
        .border(1.0, BORDER)
        .child(
            row()
                .key("composer-row")
                .w_full()
                .gap(8.0)
                .child(input)
                .child(mic_button)
                .child(send_button),
        )
        .child(
            text(hint)
                .key("composer-hint")
                .font(TextStyle::new(11.0, 450.0))
                .color(hint_color)
                .wrap(),
        )
}

fn mic_icon(state: MicState, color: Color) -> El {
    let shape = match state {
        MicState::Idle => Shape::new()
            .rounded_rect([7.0, 1.0, 6.0, 11.0], 3.0, color)
            .line([10.0, 13.0], [10.0, 16.0], 1.5, LineCap::Round, color)
            .line([6.5, 16.5], [13.5, 16.5], 1.5, LineCap::Round, color)
            .view_box(20.0, 20.0),
        MicState::Recording => Shape::new()
            .rounded_rect([5.0, 5.0, 10.0, 10.0], 2.0, color)
            .view_box(20.0, 20.0),
        MicState::Transcribing => Shape::new()
            .rounded_rect([3.0, 8.5, 3.0, 3.0], 1.5, color)
            .rounded_rect([8.5, 8.5, 3.0, 3.0], 1.5, color)
            .rounded_rect([14.0, 8.5, 3.0, 3.0], 1.5, color)
            .view_box(20.0, 20.0),
    };
    canvas(shape).key("mic-icon").size(20.0, 20.0)
}

fn main() {
    rune::run(AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        scenes: &[],
        ..AppSpec::new(APP_NAME, WINDOW, init, view)
    });
}
