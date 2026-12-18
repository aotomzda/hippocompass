//! Imperative Rune view shell: renders pure `CoreState` and `PlexLayout` into
//! elements, and forwards user intents to `shell::app` event dispatch.

use hippocompass_core::Thought;
use hippocompass_core::graph::Relation;
use rune::tok::type_;
use rune::{
    Color, Cx, El, LineCap, ScrollSpec, Shape, TextStyle, canvas, col, el, row, text, text_input,
};

use crate::core::chat::{self, HintTone, MessageFormat};
use crate::core::plex;
use crate::core::state::{ActionCard, Activity, ActivityStatus, Item, Message, MicState};
use crate::core::update::{self, UpdateAction, UpdateTone};
use crate::shell::app::AppState;
use crate::shell::markdown;
use crate::shell::theme::*;
use crate::shell::updater;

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
            .child(chat_panel(state, win_w, true))
    } else {
        row()
            .key("main")
            .w_full()
            .h(0.0)
            .grow(1.0)
            .min_h(0.0)
            .gap(0.0)
            .child(plex_panel(state, win_w / 2.0, main_h, false))
            .child(chat_panel(state, win_w / 2.0, false))
    };
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .gap(0.0)
        .fill(BG)
        .child(top_bar(state, win_w))
        .child(main);
    if let Some(cta) = update::corner_update_button(&state.core.update) {
        let actionable = cta.action != UpdateAction::None;
        let mut button = el()
            .key("update-corner-button")
            .pin(None, Some(TOP_H + 12.0), Some(18.0), None)
            .h(38.0)
            .px(16.0)
            .center()
            .radius(19.0)
            .fill(if actionable { ACCENT } else { SURFACE2 })
            .border(1.0, if actionable { ACCENT } else { ACCENT_DIM })
            .child(
                text(cta.label)
                    .font(TextStyle::new(12.0, 650.0))
                    .color(if actionable { BG } else { ACCENT }),
            );
        if actionable {
            button =
                button.on_press(|state: &mut AppState| crate::shell::app::update_clicked(state));
        }
        root = root.child(button);
    }
    root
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
    if let Some(chip) = update::update_chip(
        &state.core.update,
        state.core.manual_check_pending,
        state.core.update_problem,
    )
    .or_else(|| update::build_badge(updater::build_channel(), updater::version()))
    {
        let emphasis = chip.tone != UpdateTone::Faint;
        let chip_color = match chip.tone {
            UpdateTone::Faint => TEXT_FAINT,
            UpdateTone::Accent => ACCENT,
            UpdateTone::Error => ERROR,
        };
        let border_color = match chip.tone {
            UpdateTone::Faint => BORDER,
            UpdateTone::Accent => ACCENT_DIM,
            UpdateTone::Error => ERROR,
        };
        let mut pill = el()
            .key("update-chip")
            .h(26.0)
            .px(10.0)
            .center()
            .radius(999.0)
            .fill(if emphasis { SURFACE2 } else { SURFACE })
            .border(1.0, border_color)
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
            .motion(PLEX_SPRING)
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

    // Links are connector shapes built from the nodes' *presented* frames
    // (`shape_between`), so they stay attached while Rune springs the plaques
    // from their old positions to the new focus layout.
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
        let from_key = format!("node-{}", link.from_id.0);
        let to_key = format!("node-{}", link.to_id.0);
        panel = panel.child(
            el().key(format!(
                "plex-link-{}-{}-{:?}",
                link.from_id.0, link.to_id.0, link.relation
            ))
            .absolute(0.0, 0.0)
            .size(panel_w, panel_h)
            .shape_between([from_key, to_key], move |frames, shape| {
                let Some([from_rect, to_rect]) = frames else {
                    return shape;
                };
                let center = |rect: [f32; 4]| [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0];
                shape
                    .line(
                        center(from_rect),
                        center(to_rect),
                        width,
                        LineCap::Round,
                        color,
                    )
                    .view_box(panel_w, panel_h)
            }),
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
        .motion(PLEX_SPRING)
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

fn chat_panel(state: &AppState, panel_w: f32, portrait: bool) -> El {
    let column_w = chat::column_width(panel_w);
    let bubble_max = chat::bubble_max_width(column_w);
    let assistant_style = markdown::assistant_style(column_w);
    // Markdown wraps inside the bubble's padded content box.
    let user_style = markdown::user_style((bubble_max - 28.0).max(120.0));

    let mut content = col()
        .key("transcript-content")
        .w(column_w)
        .gap(16.0)
        .pt(18.0)
        .pb(10.0);

    if state.core.items.is_empty() {
        content = content.child(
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
        content = content.child(render_item(
            index,
            item,
            &assistant_style,
            &user_style,
            bubble_max,
        ));
    }

    let transcript = col()
        .key("transcript")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::stick_bottom())
        .child(
            row()
                .key("transcript-center")
                .w_full()
                .justify_center()
                .child(content),
        );

    let composer = composer(state, column_w);

    let panel = if portrait {
        col().key("chat").w_full().h(0.0).grow(1.0).min_h(0.0)
    } else {
        col().key("chat").w(0.0).grow(1.0).min_w(0.0).h_full()
    };
    panel
        .gap(0.0)
        .fill(BG)
        .border(1.0, BORDER)
        .child(transcript)
        .child(composer)
}

fn render_item(
    index: usize,
    item: &Item,
    assistant_style: &rune_kit::MarkdownStyle,
    user_style: &rune_kit::MarkdownStyle,
    bubble_max: f32,
) -> El {
    match item {
        Item::Message(message) => {
            render_message(index, message, assistant_style, user_style, bubble_max)
        }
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

fn render_message(
    index: usize,
    message: &Message,
    assistant_style: &rune_kit::MarkdownStyle,
    user_style: &rune_kit::MarkdownStyle,
    bubble_max: f32,
) -> El {
    match chat::message_format(message.role) {
        MessageFormat::UserBubble => {
            let bubble = col()
                .key(format!("msg-{index}"))
                .max_w(bubble_max)
                .shrink()
                .px(14.0)
                .py(10.0)
                .radius(14.0)
                .fill(SURFACE2)
                .child(markdown::user_message(
                    format!("md-{index}"),
                    &message.text,
                    user_style,
                ));
            row()
                .key(format!("msg-row-{index}"))
                .w_full()
                .justify_end()
                .child(bubble)
        }
        MessageFormat::AssistantPlain => {
            let Some(body) = chat::assistant_text(message) else {
                return el().key(format!("msg-row-{index}")).size(0.0, 0.0);
            };
            col()
                .key(format!("msg-row-{index}"))
                .w_full()
                .child(markdown::assistant_message(
                    format!("md-{index}"),
                    body,
                    assistant_style,
                    message.streaming,
                ))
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

fn composer(state: &AppState, column_w: f32) -> El {
    let input = text_input(&state.draft, TextStyle::new(13.5, 430.0))
        .key("composer")
        .label("Message Hippocompass")
        .placeholder("Ask Hippocompass anything…", TEXT_FAINT)
        .color(TEXT)
        .w_full()
        .h(28.0)
        .padding(2.0)
        .fill(SURFACE)
        .border(0.0, SURFACE)
        .on_edit(|state: &mut AppState| &mut state.draft)
        .on_submit(|state: &mut AppState, _| crate::shell::app::submit(state));

    // Mic and Send share the same button chrome (amber fill, border, radius
    // and BG ink) so the voice control visually belongs with Send.
    let mic_button = match state.core.mic {
        MicState::Idle => el()
            .key("mic")
            .size(36.0, 36.0)
            .center()
            .radius(10.0)
            .fill(ACCENT)
            .border(1.0, ACCENT)
            .child(mic_icon(MicState::Idle, BG))
            .on_press(|state: &mut AppState| crate::shell::app::toggle_mic(state)),
        MicState::Recording => el()
            .key("mic")
            .size(36.0, 36.0)
            .center()
            .radius(10.0)
            .fill(ACCENT)
            .border(1.0, ACCENT)
            .child(mic_icon(MicState::Recording, BG))
            .on_press(|state: &mut AppState| crate::shell::app::toggle_mic(state)),
        MicState::Transcribing => el()
            .key("mic")
            .size(36.0, 36.0)
            .center()
            .radius(10.0)
            .fill(ACCENT)
            .border(1.0, ACCENT)
            .child(mic_icon(MicState::Transcribing, BG)),
    };

    let send_button = el()
        .key("send")
        .h(36.0)
        .px(15.0)
        .center()
        .radius(10.0)
        .fill(ACCENT)
        .border(1.0, ACCENT)
        .child(text("Send").font(TextStyle::new(12.5, 700.0)).color(BG))
        .on_press(|state: &mut AppState| crate::shell::app::submit(state));

    let hint = chat::composer_hint(state.core.mic);
    let hint_color = match hint.tone {
        HintTone::Faint => TEXT_FAINT,
        HintTone::Accent => ACCENT,
        HintTone::Dim => TEXT_DIM,
    };

    row()
        .key("composer-shell")
        .w_full()
        .justify_center()
        .px(16.0)
        .pt(6.0)
        .pb(12.0)
        .fill(BG)
        .child(
            col()
                .key("composer-column")
                .w(column_w)
                .gap(6.0)
                .child(
                    col()
                        .key("composer-card")
                        .w_full()
                        .gap(8.0)
                        .px(14.0)
                        .pt(12.0)
                        .pb(10.0)
                        .radius(18.0)
                        .fill(SURFACE)
                        .border(1.0, BORDER)
                        .child(input)
                        .child(
                            row()
                                .key("composer-row")
                                .w_full()
                                .gap(8.0)
                                .items_center()
                                .child(mic_button)
                                .child(el().grow(1.0))
                                .child(send_button),
                        ),
                )
                .child(
                    text(hint.text)
                        .key("composer-hint")
                        .font(TextStyle::new(10.5, 450.0))
                        .color(hint_color)
                        .wrap(),
                ),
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
