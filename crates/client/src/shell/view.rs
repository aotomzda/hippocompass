//! Imperative Rune view shell: renders pure `CoreState` and `PlexLayout` into
//! elements, and forwards user intents to `shell::app` event dispatch.

use hippocompass_core::Thought;
use hippocompass_core::graph::Relation;
use rune::tok::type_;
use rune::{
    Color, Cx, El, LineCap, ScrollSpec, Shape, TextStyle, canvas, col, el, row, text, text_input,
};

use crate::core::plex;
use crate::core::state::{ActionCard, Activity, ActivityStatus, Item, Message, MicState, Role};
use crate::core::update::{self, UpdateAction, UpdateTone};
use crate::shell::app::AppState;

const TOP_H: f32 = 50.0;
const MODEL_LABEL: &str = "beam-contributor · free";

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

pub fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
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

fn top_bar(state: &AppState, width: f32) -> El {
    let compact = width < 560.0;
    let status = if state.core.busy {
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
    let status_color = if state.core.busy { ACCENT } else { TEXT_DIM };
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
    bar = bar.child(el().grow(1.0));
    if let Some(chip) = update::update_chip(&state.core.update, state.core.manual_check_pending) {
        let accent = chip.tone == UpdateTone::Accent;
        let chip_color = match chip.tone {
            UpdateTone::Faint => TEXT_FAINT,
            UpdateTone::Accent => ACCENT,
        };
        let mut pill = el()
            .key("update-chip")
            .h(26.0)
            .px(10.0)
            .center()
            .radius(999.0)
            .fill(if accent { SURFACE2 } else { SURFACE })
            .border(1.0, if accent { ACCENT_DIM } else { BORDER })
            .child(
                text(chip.label)
                    .font(TextStyle::new(11.0, 600.0))
                    .color(chip_color),
            );
        if chip.action != UpdateAction::None {
            pill = pill.on_press(|state: &mut AppState| crate::shell::app::update_clicked(state));
        }
        bar = bar.child(pill);
    }
    bar = bar.child(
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

fn plex_panel(state: &AppState, panel_w: f32, panel_h: f32, portrait: bool) -> El {
    let layout = plex::layout(&state.core.graph, state.core.active, panel_w, panel_h);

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

    if layout.active_id.is_none() {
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
    }

    let center = layout.center;
    let halo = layout.halo;
    panel = panel.child(
        el().key("plex-halo")
            .absolute(center[0] - halo, center[1] - halo)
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

    let mut shape = Shape::new();
    for link in &layout.links {
        let color = match link.relation {
            Relation::Jump => ACCENT_DIM,
            Relation::Parent | Relation::Child => LINK_CHILD,
        };
        let width = if link.relation == Relation::Jump {
            1.8
        } else {
            1.3
        };
        shape = shape.line(link.from, link.to, width, LineCap::Round, color);
    }
    if !layout.links.is_empty() {
        shape = shape.view_box(panel_w, panel_h);
        panel = panel.child(
            canvas(shape)
                .key("plex-links")
                .absolute(0.0, 0.0)
                .size(panel_w, panel_h),
        );
    }

    for node in &layout.nodes {
        panel = panel.child(thought_node(
            &node.thought,
            node.position[0],
            node.position[1],
            node.active,
            node.jump_related,
        ));
    }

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

fn thought_node(thought: &Thought, cx: f32, cy: f32, active: bool, jump_related: bool) -> El {
    let (width, height, size, weight) = plex::node_size(&thought.title, active);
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
        node = node.on_press(move |state: &mut AppState| {
            crate::shell::app::focus_thought(state, id);
        });
    }
    node
}

fn chat_panel(state: &AppState, portrait: bool) -> El {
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
            text(if state.core.busy {
                "thinking…"
            } else {
                "OpenCode proxy · live"
            })
            .font(TextStyle::new(11.0, 500.0))
            .color(if state.core.busy { ACCENT } else { TEXT_FAINT }),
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

    if state.core.items.is_empty() {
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

    for (index, item) in state.core.items.iter().enumerate() {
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
            button = button.on_press(move |state: &mut AppState| {
                crate::shell::app::undo(state, kind.clone(), id);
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

fn composer(state: &AppState) -> El {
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
        .on_edit(|state: &mut AppState| &mut state.draft)
        .on_submit(|state: &mut AppState, _| crate::shell::app::submit(state));

    let mic_button = match state.core.mic {
        MicState::Idle => el()
            .key("mic")
            .size(44.0, 44.0)
            .center()
            .radius(10.0)
            .fill(SURFACE)
            .border(1.0, BORDER)
            .child(mic_icon(MicState::Idle, TEXT_DIM))
            .on_press(|state: &mut AppState| crate::shell::app::toggle_mic(state)),
        MicState::Recording => el()
            .key("mic")
            .size(44.0, 44.0)
            .center()
            .radius(10.0)
            .fill(SURFACE2)
            .border(1.0, ACCENT)
            .child(mic_icon(MicState::Recording, ACCENT))
            .on_press(|state: &mut AppState| crate::shell::app::toggle_mic(state)),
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
        .on_press(|state: &mut AppState| crate::shell::app::submit(state));

    let (hint, hint_color) = match state.core.mic {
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
