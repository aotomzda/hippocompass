//! Imperative Rune view shell: renders pure `CoreState` and `PlexLayout` into
//! elements, and forwards user intents to `shell::app` event dispatch.

use hippocompass_core::Thought;
use hippocompass_core::graph::Relation;
use rune::tok::type_;
use rune::{
    Color, Cx, El, LineCap, ScrollSpec, Shape, TextStyle, Tx, canvas, col, el, row, text,
    text_input,
};

use crate::core::chat::{self, MessageFormat};
use crate::core::commands;
use crate::core::keymap::{self, Panel};
use crate::core::plex;
use crate::core::speech;
use crate::core::state::{ActionCard, Activity, ActivityStatus, Item, Message, MicState};
use crate::core::update::{self, UpdateAction, UpdateTone};
use crate::core::voice;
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
    if state.core.palette_open {
        root = root.child(command_palette(state, win_w, win_h));
    }
    if state.core.voice.picker_open {
        root = root.child(voice_picker(state, win_w, win_h));
    }
    root
}

fn command_palette(state: &AppState, win_w: f32, win_h: f32) -> El {
    let list = commands::filtered(&state.palette_query.text);
    let selected = if list.is_empty() {
        0
    } else {
        state.core.palette_selected.min(list.len() - 1)
    };
    let panel_w = (win_w * 0.56)
        .clamp(380.0, 620.0)
        .min((win_w - 32.0).max(280.0));

    let header = row()
        .key("command-palette-header")
        .w_full()
        .items_center()
        .gap(10.0)
        .px(14.0)
        .pt(12.0)
        .pb(8.0)
        .child(
            text("Commands")
                .key("command-palette-title")
                .font(TextStyle::new(12.5, 700.0))
                .color(TEXT),
        )
        .child(el().grow(1.0))
        .child(
            text("↑↓  Enter  Esc")
                .font(TextStyle::new(10.5, 500.0))
                .color(TEXT_FAINT),
        );

    let search = col().w_full().px(14.0).pb(8.0).child(
        text_input(&state.palette_query, TextStyle::new(13.5, 440.0))
            .key("palette-query")
            .label("Search commands")
            .placeholder("Search commands", TEXT_FAINT)
            .color(TEXT)
            .w_full()
            .h(38.0)
            .padding(2.0)
            .fill(SURFACE)
            .border(0.0, SURFACE)
            .autofocus()
            .on_edit(|state: &mut AppState| &mut state.palette_query)
            .on_input_change(|state: &mut AppState, _| {
                crate::shell::app::palette_query_changed(state)
            }),
    );

    let mut list_col = col()
        .key("command-palette-list")
        .w_full()
        .gap(2.0)
        .px(8.0)
        .pb(8.0);
    if list.is_empty() {
        list_col = list_col.child(
            text("No matching commands")
                .font(TextStyle::new(12.0, 480.0))
                .color(TEXT_FAINT)
                .px(10.0)
                .py(10.0),
        );
    } else {
        for (index, cmd) in list.iter().enumerate() {
            let is_selected = index == selected;
            let action = cmd.action;
            let title_color = if is_selected { TEXT } else { TEXT_DIM };
            let keys_color = if is_selected { ACCENT } else { TEXT_FAINT };
            list_col = list_col.child(
                row()
                    .key(format!("command-row-{}", cmd.id))
                    .w_full()
                    .items_center()
                    .gap(10.0)
                    .px(10.0)
                    .py(8.0)
                    .radius(8.0)
                    .fill(if is_selected { SURFACE2 } else { SURFACE })
                    .border(1.0, if is_selected { ACCENT_DIM } else { SURFACE })
                    .on_press(move |state: &mut AppState, tx: &mut Tx| {
                        crate::shell::app::run_palette_command(state, action, tx)
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(1.0)
                            .child(
                                text(cmd.title)
                                    .font(TextStyle::new(12.5, 600.0))
                                    .color(title_color),
                            )
                            .child(
                                text(cmd.description)
                                    .font(TextStyle::new(11.0, 450.0))
                                    .color(TEXT_FAINT)
                                    .wrap()
                                    .max_lines(1),
                            ),
                    )
                    .child({
                        let mut hints = col().items_end().gap(1.0).child(
                            text(cmd.group.to_uppercase())
                                .font(TextStyle::new(10.0, 650.0))
                                .color(TEXT_FAINT),
                        );
                        if !cmd.keys.is_empty() {
                            hints = hints.child(
                                text(cmd.keys)
                                    .font(TextStyle::new(10.5, 550.0))
                                    .color(keys_color),
                            );
                        }
                        hints
                    }),
            );
        }
    }

    let dialog = col()
        .key("command-palette")
        .role("dialog")
        .labelled_by("command-palette-title")
        .modal_tx(true, |state: &mut AppState, tx: &mut Tx| {
            crate::shell::app::close_palette(state, tx)
        })
        .on_escape(|state: &mut AppState, tx: &mut Tx| crate::shell::app::close_palette(state, tx))
        .w(panel_w)
        .max_h((win_h - 100.0).max(200.0))
        .gap(0.0)
        .radius(14.0)
        .fill(SURFACE)
        .border(1.0, ACCENT_DIM)
        .child(header)
        .child(search)
        .child(list_col);

    el().key("command-palette-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(PALETTE_SCRIM)
        .child(dialog)
}

/// In-app read-aloud voice picker modal.
///
/// No always-visible voice UI exists elsewhere: the picker is only reachable
/// via `Space C V` or the "Choose voice" palette command. It opens in list
/// mode (search input not focused) with the current/effective voice marked by
/// a `☑` prefix. There is no auto-preview; `p`/Preview plays the highlighted
/// voice immediately, `c`/Enter/Choose saves the device config atomically and
/// closes, `/` or clicking the search box focuses search, and single click
/// only highlights a row while double click chooses it.
fn voice_picker(state: &AppState, win_w: f32, win_h: f32) -> El {
    let voice_state = &state.core.voice;
    let catalog = voice_state.catalog.as_ref();
    let voices = voice_state.voices();
    let filtered = speech::filtered_voices(voices, &state.voice_query.text);
    let selected = if filtered.is_empty() {
        0
    } else {
        voice_state.picker_selected.min(filtered.len() - 1)
    };
    let current_id = voice_state.effective_voice();
    let current_label = voice_state.current_label();
    let panel_w = (win_w * 0.56)
        .clamp(380.0, 620.0)
        .min((win_w - 32.0).max(280.0));
    let max_panel_h = (win_h - 80.0).max(240.0);
    let max_list_h = (win_h - 340.0).max(160.0);
    let list_h = (filtered.len() as f32 * 58.0 + 8.0).clamp(64.0, max_list_h);

    let hint = if state.voice_search_focused {
        "Type to filter  Enter Apply  Esc Close"
    } else {
        "↑↓ Move  p Preview  c Choose  / Search  Esc Close"
    };
    let header = row()
        .key("voice-picker-header")
        .w_full()
        .items_center()
        .gap(10.0)
        .px(14.0)
        .pt(12.0)
        .pb(6.0)
        .child(
            text("Read-aloud voice")
                .key("voice-picker-title")
                .font(TextStyle::new(12.5, 700.0))
                .color(TEXT),
        )
        .child(el().grow(1.0))
        .child(
            text(hint)
                .key("voice-picker-hint")
                .font(TextStyle::new(10.5, 500.0))
                .color(TEXT_FAINT),
        );

    let current_line = row()
        .key("voice-picker-current-row")
        .w_full()
        .items_center()
        .px(14.0)
        .pb(8.0)
        .child(
            text(format!("Current · {current_label}"))
                .key("voice-picker-current")
                .font(TextStyle::new(11.5, 620.0))
                .color(ACCENT),
        );

    // Search input: intentionally NOT autofocused (list mode is the default).
    // Clicking it or pressing `/` focuses it; typing filters live.
    let search = col().w_full().px(14.0).pb(8.0).child(
        text_input(&state.voice_query, TextStyle::new(13.5, 440.0))
            .key("voice-query")
            .label("Search voices")
            .placeholder("Search voices  /", TEXT_FAINT)
            .color(TEXT)
            .w_full()
            .h(38.0)
            .padding(2.0)
            .fill(SURFACE)
            .border(0.0, SURFACE)
            .on_edit(|state: &mut AppState| &mut state.voice_query)
            .on_input_change(|state: &mut AppState, tx: &mut Tx| {
                crate::shell::app::voice_query_changed(state, tx)
            })
            .on_focus_change(|state: &mut AppState, focused, _| {
                crate::shell::app::voice_focus_changed(state, focused)
            }),
    );

    let mut rows = col().key("voice-picker-rows").w_full().gap(2.0);
    if catalog.is_none() && voice_state.loading {
        rows = rows.child(
            text("Loading voices…")
                .key("voice-picker-loading")
                .font(TextStyle::new(12.0, 480.0))
                .color(TEXT_FAINT)
                .px(10.0)
                .py(12.0),
        );
    } else if catalog.is_none() {
        if let Some(error) = &voice_state.load_error {
            rows = rows.child(
                col()
                    .key("voice-picker-load-error-box")
                    .w_full()
                    .gap(4.0)
                    .px(10.0)
                    .py(8.0)
                    .child(
                        text(format!("Could not load voices: {error}"))
                            .key("voice-picker-load-error")
                            .font(TextStyle::new(12.0, 500.0))
                            .color(ERROR)
                            .wrap(),
                    )
                    .child(
                        text("Press Enter to retry")
                            .key("voice-picker-retry-hint")
                            .font(TextStyle::new(10.5, 480.0))
                            .color(TEXT_FAINT),
                    ),
            );
        } else {
            rows = rows.child(
                text("No matching voices")
                    .key("voice-picker-empty")
                    .font(TextStyle::new(12.0, 480.0))
                    .color(TEXT_FAINT)
                    .px(10.0)
                    .py(12.0),
            );
        }
    } else if filtered.is_empty() {
        let message = if state.voice_query.text.trim().is_empty() {
            "No voices available"
        } else {
            "No matching voices"
        };
        rows = rows.child(
            text(message)
                .key("voice-picker-empty")
                .font(TextStyle::new(12.0, 480.0))
                .color(TEXT_FAINT)
                .px(10.0)
                .py(12.0),
        );
    } else {
        for (index, voice) in filtered.iter().enumerate() {
            let is_selected = index == selected;
            let is_current = voice.id == current_id;
            let name_color = if is_selected || is_current {
                TEXT
            } else {
                TEXT_DIM
            };
            let meta_parts: Vec<&str> = [voice.language_label.trim(), voice.gender.trim()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect();
            let meta = meta_parts.join(" · ");
            let row_voice_id = voice.id.clone();
            let double_voice_id = voice.id.clone();
            let mut row_el = row()
                .key(format!("voice-row-{}", voice.id))
                .w_full()
                .items_center()
                .gap(8.0)
                .px(10.0)
                .py(8.0)
                .radius(8.0)
                .fill(if is_selected { SURFACE2 } else { SURFACE })
                .border(1.0, if is_selected { ACCENT_DIM } else { SURFACE })
                .on_press(move |state: &mut AppState, tx: &mut Tx| {
                    crate::shell::app::voice_row_clicked(state, index, tx)
                })
                .on_double_press(move |state: &mut AppState, tx: &mut Tx| {
                    crate::shell::app::voice_row_double_clicked(state, double_voice_id.clone(), tx)
                })
                .child(
                    text(if is_current { "☑" } else { "" })
                        .key(format!("voice-mark-{}", row_voice_id))
                        .w(16.0)
                        .font(TextStyle::new(13.0, 650.0))
                        .color(if is_current { ACCENT } else { TEXT_FAINT }),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .gap(1.0)
                        .child(
                            row()
                                .items_center()
                                .gap(8.0)
                                .child(
                                    text(voice.name.clone())
                                        .font(TextStyle::new(12.5, 620.0))
                                        .color(name_color),
                                )
                                .child(
                                    text(meta)
                                        .font(TextStyle::new(11.0, 450.0))
                                        .color(TEXT_FAINT),
                                ),
                        )
                        .child(
                            text(voice.id.clone())
                                .font(TextStyle::new(10.5, 500.0))
                                .color(TEXT_FAINT),
                        ),
                );
            if is_current {
                row_el = row_el.border(1.0, if is_selected { ACCENT } else { ACCENT_DIM });
            }
            rows = rows.child(row_el);
        }
    }

    // Scroll viewport with an explicit bounded height so the dialog hugs its
    // content when short and never grows past the window when long.
    let list = col()
        .key("voice-picker-list")
        .w_full()
        .h(list_h)
        .px(8.0)
        .pb(4.0)
        .scroll(ScrollSpec::default())
        .child(rows);

    let mut dialog = col()
        .key("voice-picker")
        .role("dialog")
        .labelled_by("voice-picker-title")
        .modal_tx(true, |state: &mut AppState, tx: &mut Tx| {
            crate::shell::app::close_voice_picker(state, tx)
        })
        .on_escape(|state: &mut AppState, tx: &mut Tx| {
            crate::shell::app::close_voice_picker(state, tx)
        })
        .w(panel_w)
        .max_h(max_panel_h)
        .gap(0.0)
        .radius(14.0)
        .fill(SURFACE)
        .border(1.0, ACCENT_DIM)
        // First tab stop inside the modal: a tiny invisible focus sink so
        // Rune's modal initial focus does not land on the search field. The
        // picker therefore opens in list mode (search not focused); `/` or
        // clicking the search box moves focus there and enters search mode.
        .child(
            el().key("voice-picker-focus-anchor")
                .absolute(0.0, 0.0)
                .size(1.0, 1.0)
                .focusable(true),
        )
        .child(header)
        .child(current_line)
        .child(search);

    // Cached catalog refresh failure is subtle and inline (cached rows remain).
    if let Some(error) = &voice_state.load_error
        && catalog.is_some()
    {
        dialog = dialog.child(
            text(format!("Couldn't refresh voices: {error}"))
                .key("voice-refresh-error")
                .w_full()
                .px(14.0)
                .pb(6.0)
                .font(TextStyle::new(10.5, 480.0))
                .color(TEXT_FAINT)
                .wrap(),
        );
    }

    dialog = dialog.child(list);

    if let Some(error) = &voice_state.preview_error {
        dialog = dialog.child(
            text(format!("Preview unavailable: {error}"))
                .key("voice-preview-error")
                .w_full()
                .px(14.0)
                .pb(6.0)
                .font(TextStyle::new(11.5, 480.0))
                .color(ERROR)
                .wrap(),
        );
    }
    if let Some(error) = &voice_state.picker_error {
        dialog = dialog.child(
            text(error.clone())
                .key("voice-save-error")
                .w_full()
                .px(14.0)
                .pb(6.0)
                .font(TextStyle::new(11.5, 520.0))
                .color(ERROR)
                .wrap(),
        );
    }

    let preview_button = el()
        .key("voice-preview-button")
        .h(32.0)
        .px(14.0)
        .center()
        .radius(9.0)
        .fill(SURFACE2)
        .border(1.0, BORDER)
        .child(
            text("Preview")
                .font(TextStyle::new(11.5, 620.0))
                .color(TEXT_DIM),
        )
        .on_press(|state: &mut AppState| crate::shell::app::preview_highlighted(state));
    let choose_button = el()
        .key("voice-choose-button")
        .h(32.0)
        .px(16.0)
        .center()
        .radius(9.0)
        .fill(ACCENT)
        .border(1.0, ACCENT)
        .child(text("Choose").font(TextStyle::new(11.5, 700.0)).color(BG))
        .on_press(|state: &mut AppState, tx: &mut Tx| {
            crate::shell::app::choose_highlighted(state, tx)
        });
    let footer = row()
        .key("voice-picker-footer")
        .w_full()
        .items_center()
        .gap(8.0)
        .px(14.0)
        .pt(8.0)
        .pb(12.0)
        .child(
            text("p Preview · c Choose")
                .font(TextStyle::new(10.5, 500.0))
                .color(TEXT_FAINT),
        )
        .child(el().grow(1.0))
        .child(preview_button)
        .child(choose_button);
    dialog = dialog.child(footer);

    el().key("voice-picker-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(PALETTE_SCRIM)
        .child(dialog)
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
    if let Some(label) = speech::pill_label(state.core.speech) {
        bar = bar.child(
            el().key("speech-pill")
                .h(22.0)
                .px(8.0)
                .center()
                .radius(999.0)
                .fill(SURFACE2)
                .border(1.0, ACCENT_DIM)
                .child(text(label).font(TextStyle::new(10.5, 650.0)).color(ACCENT))
                .on_press(|state: &mut AppState| crate::shell::app::toggle_speech(state)),
        );
    }
    let mode_label = keymap::status_label(
        state.core.mode,
        state.core.panel,
        state.core.palette_open,
        state.core.voice.picker_open,
        state
            .leader_pending
            .as_ref()
            .map(|pending| pending.prefix.as_slice()),
    );
    let mode_active = state.core.palette_open
        || state.core.voice.picker_open
        || state.leader_pending.is_some()
        || state.core.mode == keymap::Mode::Insert;
    bar = bar.child(
        el().key("mode-indicator")
            .h(22.0)
            .px(8.0)
            .center()
            .radius(999.0)
            .fill(SURFACE)
            .border(1.0, if mode_active { ACCENT_DIM } else { BORDER })
            .child(
                text(mode_label)
                    .font(TextStyle::new(10.5, 650.0))
                    .color(if mode_active { ACCENT } else { TEXT_DIM }),
            ),
    );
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
    let plex_focused = state.core.panel == Panel::Plex && !state.core.palette_open;
    let mut panel = panel
        .fill(BG)
        .border(1.0, if plex_focused { ACCENT_DIM } else { BORDER });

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
        // Keep the item wrapper a column: wrapped text children need a
        // stretchable width instead of a flex row's max-content width.
        let mut wrapper = col()
            .key(format!("transcript-item-{index}"))
            .w_full()
            .child(render_item(
                index,
                item,
                &assistant_style,
                &user_style,
                bubble_max,
            ));
        if state.core.panel == Panel::Transcript && state.core.transcript_selected == Some(index) {
            wrapper = wrapper
                .px(10.0)
                .py(6.0)
                .radius(10.0)
                .border(1.0, ACCENT_DIM)
                .fill(SURFACE);
        }
        content = content.child(wrapper);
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
    let chat_focused = state.core.panel != Panel::Plex && !state.core.palette_open;
    panel
        .gap(0.0)
        .fill(BG)
        .border(1.0, if chat_focused { ACCENT_DIM } else { BORDER })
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
            .w_full()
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

/// Dot-matrix voice panel shown inside the composer card: a warm near-black
/// rounded slab with a dim grid of small dots and a single pulse-like waveform
/// trace drawn as larger amber dots, following the mic button's accent palette.
///
/// Layout: `composer-card` pads by `px(14.0)` and this panel by `px(12.0)`, so
/// the canvas width is `column_w - 28.0 - 24.0 = column_w - 52.0`. Columns are
/// spread evenly across that width at a fixed row pitch, keeping the matrix
/// inside the card at any column width.
#[allow(clippy::too_many_arguments)]
fn voice_panel(
    key: String,
    matrix_key: String,
    label: &'static str,
    label_color: Color,
    duration_ms: u64,
    waveform: &[f32],
    column_w: f32,
    remove_id: Option<u64>,
) -> El {
    let mut header = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(
            text(label)
                .font(TextStyle::new(10.5, 700.0))
                .color(label_color),
        )
        .child(el().grow(1.0))
        .child(
            text(voice::format_duration(duration_ms))
                .font(TextStyle::new(10.5, 600.0))
                .color(TEXT_FAINT),
        );
    if let Some(id) = remove_id {
        header = header.child(
            el().key(format!("voice-remove-{id}"))
                .size(18.0, 18.0)
                .center()
                .radius(5.0)
                .border(1.0, BORDER)
                .child(
                    text("×")
                        .font(TextStyle::new(11.0, 600.0))
                        .color(TEXT_FAINT),
                )
                .on_press(move |state: &mut AppState| {
                    crate::shell::app::remove_voice_clip(state, id);
                }),
        );
    }

    const DOT: f32 = 4.6;
    const GRID_DOT: f32 = 2.2;
    const PITCH_Y: f32 = 7.2;
    const PAD: f32 = 2.0;
    let matrix_w = (column_w - 52.0).max(1.0);
    let matrix_h = 2.0 * PAD + (voice::MATRIX_ROWS - 1) as f32 * PITCH_Y + DOT;
    let pitch_x = ((matrix_w - 2.0 * PAD - DOT) / (voice::MATRIX_COLS - 1) as f32).max(0.0);

    // Pad or trim levels to the matrix width so an empty preview still draws
    // a flat baseline trace across the full grid.
    let levels: Vec<f32> = (0..voice::MATRIX_COLS)
        .map(|i| waveform.get(i).copied().unwrap_or(0.0))
        .collect();
    let trace = voice::trace_cells(&levels, voice::MATRIX_ROWS, voice::BASELINE_ROW);

    // Every grid intersection gets a small dim dot; lit trace cells replace
    // them in place with larger amber dots at the same centers.
    let mut shape = Shape::with_capacity(voice::MATRIX_COLS * voice::MATRIX_ROWS * 2);
    for row_index in 0..voice::MATRIX_ROWS {
        let cy = PAD + DOT / 2.0 + row_index as f32 * PITCH_Y;
        for col_index in 0..voice::MATRIX_COLS {
            let cx = PAD + DOT / 2.0 + col_index as f32 * pitch_x;
            shape = shape.rounded_rect(
                [cx - GRID_DOT / 2.0, cy - GRID_DOT / 2.0, GRID_DOT, GRID_DOT],
                GRID_DOT / 2.0,
                MATRIX_GRID,
            );
        }
    }
    for (col_index, row_index) in trace {
        let cx = PAD + DOT / 2.0 + col_index as f32 * pitch_x;
        let cy = PAD + DOT / 2.0 + row_index as f32 * PITCH_Y;
        shape = shape.rounded_rect(
            [cx - DOT / 2.0, cy - DOT / 2.0, DOT, DOT],
            DOT / 2.0,
            ACCENT,
        );
    }

    col()
        .key(key)
        .w_full()
        .gap(6.0)
        .px(12.0)
        .py(9.0)
        .radius(12.0)
        .fill(MATRIX_BG)
        .border(1.0, ACCENT_DIM)
        .child(header)
        .child(canvas(shape).key(matrix_key).size(matrix_w, matrix_h))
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
        .on_focus_change(|state: &mut AppState, focused, _| {
            crate::shell::app::composer_focus_changed(state, focused)
        })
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

    // Voice panels live inside the input frame above the text field: a live
    // preview while recording, then a TRANSCRIBING panel while the upload and
    // transcription are in flight; the panel is dismissed automatically once
    // the transcript lands.
    let composer_focused = state.core.panel == Panel::Composer && !state.core.palette_open;
    let mut card = col()
        .key("composer-card")
        .w_full()
        .gap(8.0)
        .px(14.0)
        .pt(12.0)
        .pb(10.0)
        .radius(18.0)
        .fill(SURFACE)
        .border(1.0, if composer_focused { ACCENT_DIM } else { BORDER });

    if state.core.mic == MicState::Transcribing {
        for clip in &state.core.voice_clips {
            card = card.child(voice_panel(
                format!("voice-clip-{}", clip.id),
                format!("voice-matrix-{}", clip.id),
                "TRANSCRIBING",
                TEXT_DIM,
                clip.duration_ms,
                &clip.waveform,
                column_w,
                Some(clip.id),
            ));
        }
    }
    if state.core.mic == MicState::Recording {
        let (duration_ms, waveform): (u64, &[f32]) = match &state.core.voice_preview {
            Some(preview) => (preview.duration_ms, preview.waveform.as_slice()),
            None => (0, &[]),
        };
        card = card.child(voice_panel(
            "voice-preview".into(),
            "voice-preview-matrix".into(),
            "RECORDING",
            ACCENT,
            duration_ms,
            waveform,
            column_w,
            None,
        ));
    }

    let card = card.child(input).child(
        row()
            .key("composer-row")
            .w_full()
            .gap(8.0)
            .items_center()
            .child(mic_button)
            .child(el().grow(1.0))
            .child(send_button),
    );

    row()
        .key("composer-shell")
        .w_full()
        .justify_center()
        .px(16.0)
        .pt(6.0)
        .pb(12.0)
        .fill(BG)
        .child(col().key("composer-column").w(column_w).child(card))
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
