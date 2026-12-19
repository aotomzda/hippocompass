//! Imperative shell runtime state: owns channels, `TextEdit`, background worker
//! lifecycle, and translates user intents ↔ pure reducer events/effects.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hippocompass_core::{APP_NAME, ThoughtId};
use rune::{AppSpec, Key, KeyEvent, TextEdit, Tx, Waker};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::core::commands::{self, CommandAction, LeaderStep};
use crate::core::keymap::{self, KeyInput, Mode, NormalAction, Panel};
use crate::core::speech;
use crate::core::state::{self, CoreState, Effect, ServerMsg, UiEvent};
use crate::shell::backend::{self, BackendCommand};
use crate::shell::config::ClientConfigStore;
use crate::shell::reload;
use crate::shell::updater::UpdaterHandle;
use crate::shell::view;

const WINDOW: (f32, f32) = (1280.0, 820.0);
/// Maximum time the UI thread waits for backend cleanup on quit.
const BACKEND_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(400);

/// A pending Space leader sequence waiting for its next key.
#[derive(Debug, Clone, PartialEq)]
pub struct LeaderPending {
    /// Keys already accepted after Space (empty at the root leader).
    pub prefix: Vec<char>,
    pub deadline: f64,
}

pub struct AppState {
    pub core: CoreState,
    pub draft: TextEdit,
    pub palette_query: TextEdit,
    /// Voice picker search text (shell-owned so the core stays pure).
    pub voice_query: TextEdit,
    /// Whether the picker search input currently owns keyboard focus.
    pub voice_search_focused: bool,
    /// Device JSON app config store (read per use; saved atomically).
    pub config: ClientConfigStore,
    pub leader_pending: Option<LeaderPending>,
    pub cmd_tx: UnboundedSender<BackendCommand>,
    pub msg_rx: Receiver<ServerMsg>,
    cmd_rx: Option<UnboundedReceiver<BackendCommand>>,
    msg_tx: Option<std::sync::mpsc::Sender<ServerMsg>>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
    shutdown_ack: backend::ShutdownAck,
    runtime_started: bool,
    updater: Option<UpdaterHandle>,
}

impl AppState {
    /// Ask the background runtime to stop and wait briefly for it to kill and
    /// reap any active `pw-play`/`pw-record` child before the process exits.
    /// Bounded by [`BACKEND_SHUTDOWN_TIMEOUT`] so quitting can never hang.
    pub fn shutdown_backend(&mut self) {
        if !self.runtime_started {
            return;
        }
        let _ = self.cmd_tx.send(BackendCommand::Shutdown);
        let _ = backend::wait_shutdown(&self.shutdown_ack, BACKEND_SHUTDOWN_TIMEOUT);
    }
}

fn init() -> AppState {
    let (cmd_tx, cmd_rx, msg_tx, msg_rx) = backend::channels();
    // Read the device config best-effort to seed the configured voice. No
    // file is written here (headless snapshots/init stay read-only); the
    // backend creates the default file best-effort when its runtime starts.
    let config = ClientConfigStore::from_env();
    let configured = config.configured_voice();
    let mut core = CoreState::default();
    core.voice.configured = configured;
    AppState {
        core,
        draft: TextEdit::default(),
        palette_query: TextEdit::default(),
        voice_query: TextEdit::default(),
        voice_search_focused: false,
        config,
        leader_pending: None,
        cmd_tx,
        msg_rx,
        cmd_rx: Some(cmd_rx),
        msg_tx: Some(msg_tx),
        waker_slot: Arc::new(Mutex::new(None)),
        shutdown_ack: backend::shutdown_ack(),
        runtime_started: false,
        updater: None,
    }
}

fn setup(state: &mut AppState, waker: Waker) {
    if state.runtime_started {
        return;
    }
    state.runtime_started = true;
    if let Ok(mut slot) = state.waker_slot.lock() {
        *slot = Some(waker.clone());
    }
    if let (Some(cmd_rx), Some(msg_tx)) = (state.cmd_rx.take(), state.msg_tx.take()) {
        backend::spawn_runtime(
            cmd_rx,
            state.cmd_tx.clone(),
            msg_tx,
            waker.clone(),
            state.shutdown_ack.clone(),
            state.config.clone(),
        );
    }
    // Mirrors OpenCode Desktop: start the background self-updater off the UI
    // path (headless snapshots and source/disabled builds get no updater).
    state.updater = UpdaterHandle::start(waker);
}

fn poll(state: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(pending) = &state.leader_pending
        && pending.deadline <= now
    {
        state.leader_pending = None;
        changed = true;
    }
    loop {
        match state.msg_rx.try_recv() {
            Ok(message) => {
                // When a freshly fetched catalog anchors/clamps the highlighted
                // voice, reveal that row inside the picker list viewport.
                let catalog_arrived = matches!(&message, ServerMsg::VoiceCatalog { .. });
                dispatch(state, UiEvent::Server(message));
                if catalog_arrived {
                    scroll_selected_voice_into_view(state, tx);
                }
                changed = true;
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
    let update_poll = state.updater.as_mut().map(|updater| updater.poll(tx));
    if let Some(polled) = update_poll {
        if let Some(update) = polled.state {
            dispatch(state, UiEvent::Server(ServerMsg::Update(update)));
            changed = true;
        }
        if let Some(error) = polled.apply_error {
            dispatch(state, UiEvent::Server(ServerMsg::UpdateError(error)));
            changed = true;
        }
        if polled.handoff_quit {
            changed = true;
        }
    }
    if changed {
        tx.instant();
    }
    changed
}

/// Apply a pure core event and execute the resulting side effects.
pub fn dispatch(state: &mut AppState, event: UiEvent) {
    let core = std::mem::take(&mut state.core);
    let (next, effects) = state::update(core, event);
    state.core = next;
    apply_effects(state, effects);
}

fn apply_effects(state: &mut AppState, effects: Vec<Effect>) {
    for effect in effects {
        match effect {
            Effect::SendChat(text) => {
                let _ = state.cmd_tx.send(BackendCommand::SendChat(text));
            }
            Effect::Undo { kind, id } => {
                let _ = state.cmd_tx.send(BackendCommand::Undo { kind, id });
            }
            Effect::ToggleMic => {
                let _ = state.cmd_tx.send(BackendCommand::ToggleMic);
            }
            Effect::Speak { text, generation } => {
                let _ = state
                    .cmd_tx
                    .send(BackendCommand::Speak { text, generation });
            }
            Effect::StopSpeech => {
                let _ = state.cmd_tx.send(BackendCommand::StopSpeech);
            }
            Effect::FetchVoices { generation } => {
                let _ = state
                    .cmd_tx
                    .send(BackendCommand::FetchVoices { generation });
            }
            Effect::PreviewVoice { voice, generation } => {
                let _ = state
                    .cmd_tx
                    .send(BackendCommand::PreviewVoice { voice, generation });
            }
            Effect::StopPreview => {
                let _ = state.cmd_tx.send(BackendCommand::StopPreview);
            }
            Effect::FetchGraph => {
                let _ = state.cmd_tx.send(BackendCommand::FetchGraph);
            }
            Effect::ClearDraft => {
                state.draft = TextEdit::new("");
            }
            Effect::AppendDraft(text) => {
                let next = state::append_draft(&state.draft.text, &text);
                state.draft = TextEdit::new(next);
            }
            Effect::CheckUpdate => {
                if let Some(updater) = state.updater.as_mut() {
                    updater.check();
                }
            }
            Effect::InstallUpdate => {
                if let Some(updater) = state.updater.as_mut() {
                    updater.install();
                }
            }
        }
    }
}

pub fn submit(state: &mut AppState) {
    let text = state.draft.text.clone();
    dispatch(state, UiEvent::SubmitDraft(text));
}

pub fn undo(state: &mut AppState, kind: String, id: i64) {
    dispatch(state, UiEvent::UndoClicked { kind, id });
}

pub fn remove_voice_clip(state: &mut AppState, id: u64) {
    dispatch(state, UiEvent::RemoveVoiceClip(id));
}

pub fn toggle_mic(state: &mut AppState) {
    dispatch(state, UiEvent::MicClicked);
}

pub fn toggle_speech(state: &mut AppState) {
    dispatch(state, UiEvent::ToggleSpeech);
}

pub fn focus_thought(state: &mut AppState, id: ThoughtId) {
    dispatch(state, UiEvent::FocusThought(id));
}

pub fn update_clicked(state: &mut AppState) {
    dispatch(state, UiEvent::UpdateChipClicked);
}

fn normalize_key(ev: &KeyEvent) -> KeyInput {
    match &ev.key {
        Key::Escape => KeyInput::Escape,
        Key::Enter => KeyInput::Enter,
        Key::Up => KeyInput::Up,
        Key::Down => KeyInput::Down,
        Key::Left => KeyInput::Left,
        Key::Right => KeyInput::Right,
        Key::Command(c) => KeyInput::Ctrl(c.to_ascii_lowercase()),
        Key::Text(text) => {
            if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || ev.mods.logo {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if c.is_ascii_alphabetic() => {
                        KeyInput::Ctrl(c.to_ascii_lowercase())
                    }
                    _ => KeyInput::Other,
                }
            } else if text == " " {
                KeyInput::Space
            } else {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => KeyInput::Char(c),
                    _ => KeyInput::Other,
                }
            }
        }
        _ => KeyInput::Other,
    }
}

fn arm_leader(state: &mut AppState, tx: &mut Tx) {
    arm_leader_prefix(state, tx, Vec::new());
}

fn arm_leader_prefix(state: &mut AppState, tx: &mut Tx, prefix: Vec<char>) {
    state.leader_pending = Some(LeaderPending {
        prefix,
        deadline: tx.clock() + commands::LEADER_TIMEOUT_MS as f64 / 1000.0,
    });
    tx.wake_after(Duration::from_millis(commands::LEADER_TIMEOUT_MS));
}

fn key_capture(state: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let input = normalize_key(ev);

    if state.core.voice.picker_open {
        voice_picker_key(state, input, tx)
    } else if state.core.palette_open {
        match input {
            KeyInput::Escape => {
                close_palette(state, tx);
                true
            }
            KeyInput::Up | KeyInput::Ctrl('k') | KeyInput::Ctrl('p') => {
                let len = commands::filtered(&state.palette_query.text).len();
                let next = commands::move_selection(state.core.palette_selected, len, -1);
                dispatch(state, UiEvent::PaletteSelect(next));
                true
            }
            KeyInput::Down | KeyInput::Ctrl('j') | KeyInput::Ctrl('n') => {
                let len = commands::filtered(&state.palette_query.text).len();
                let next = commands::move_selection(state.core.palette_selected, len, 1);
                dispatch(state, UiEvent::PaletteSelect(next));
                true
            }
            KeyInput::Enter => {
                if let Some(cmd) =
                    commands::selected(&state.palette_query.text, state.core.palette_selected)
                {
                    run_palette_command(state, cmd.action, tx);
                }
                true
            }
            _ => false,
        }
    } else if state.core.mode == Mode::Insert {
        if input == KeyInput::Escape {
            dispatch(state, UiEvent::ExitInput);
            state.leader_pending = None;
            tx.blur();
            true
        } else {
            false
        }
    } else {
        normal_key(state, input, tx)
    }
}

/// Key handling while the voice picker modal is open (always first in
/// `key_capture`, before palette/Insert/Normal handling).
///
/// Search mode (search input focused): typing filters live, including the
/// letters `p` and `c`; Enter applies the filter and returns to list mode;
/// Esc closes the picker. List mode (default): `p` previews, `c`/Enter chooses,
/// `/` focuses search, arrows/Ctrl chords move the highlight, Esc closes, and
/// every other key is swallowed so Space never arms the Normal leader.
fn voice_picker_key(state: &mut AppState, input: KeyInput, tx: &mut Tx) -> bool {
    if state.voice_search_focused {
        match input {
            KeyInput::Escape => {
                close_voice_picker(state, tx);
                true
            }
            KeyInput::Enter => {
                // Apply filter, return to list mode; keep query and highlight.
                state.voice_search_focused = false;
                tx.blur();
                true
            }
            KeyInput::Up | KeyInput::Ctrl('k') | KeyInput::Ctrl('p') => {
                move_voice_selection(state, -1, tx);
                true
            }
            KeyInput::Down | KeyInput::Ctrl('j') | KeyInput::Ctrl('n') => {
                move_voice_selection(state, 1, tx);
                true
            }
            // Everything else goes to the search text input for typing/editing.
            _ => false,
        }
    } else {
        match input {
            KeyInput::Escape => {
                close_voice_picker(state, tx);
                true
            }
            KeyInput::Char('/') => {
                state.voice_search_focused = true;
                tx.focus_when_shown("voice-query", false);
                true
            }
            KeyInput::Up | KeyInput::Ctrl('k') | KeyInput::Ctrl('p') => {
                move_voice_selection(state, -1, tx);
                true
            }
            KeyInput::Down | KeyInput::Ctrl('j') | KeyInput::Ctrl('n') => {
                move_voice_selection(state, 1, tx);
                true
            }
            KeyInput::Char('p') | KeyInput::Char('P') => {
                preview_highlighted(state);
                true
            }
            KeyInput::Char('c') | KeyInput::Char('C') => {
                choose_highlighted(state, tx);
                true
            }
            KeyInput::Enter => {
                if highlighted_voice_id(state).is_some() {
                    choose_highlighted(state, tx);
                } else if state.core.voice.load_error.is_some() {
                    // Enter retries a failed catalog load.
                    dispatch(state, UiEvent::RetryVoices);
                }
                true
            }
            // List mode swallows Space and all other keys: Space never arms the
            // leader while the picker is open.
            _ => true,
        }
    }
}

fn normal_key(state: &mut AppState, input: KeyInput, tx: &mut Tx) -> bool {
    if let Some(pending) = state.leader_pending.take() {
        if tx.clock() >= pending.deadline {
            // Expired leader: fall through to plain Normal handling.
        } else if input == KeyInput::Escape {
            // Esc cancels a pending leader sequence.
            return true;
        } else if tx.key_repeat() && !pending.prefix.is_empty() {
            // Best effort: swallow held-key repeats while a prefix is pending.
            state.leader_pending = Some(pending);
            return true;
        } else if let KeyInput::Char(c) = input {
            match commands::leader_step(&pending.prefix, c) {
                LeaderStep::Execute(spec) => {
                    run_command(state, spec.action, tx);
                    return true;
                }
                LeaderStep::Prefix => {
                    let mut prefix = pending.prefix;
                    prefix.push(c.to_ascii_lowercase());
                    arm_leader_prefix(state, tx, prefix);
                    return true;
                }
                LeaderStep::None => {
                    // Cancel the leader and fall through to the plain Normal
                    // action of this key (e.g. `Space C x` is plain `x`).
                }
            }
        }
        // Non-character keys other than Esc cancel and fall through.
    }

    if input == KeyInput::Escape {
        dispatch(state, UiEvent::ExitInput);
        tx.blur();
        return true;
    }
    if input == KeyInput::Space {
        if !tx.key_repeat() {
            arm_leader(state, tx);
        }
        return true;
    }
    // Safety net for a mouse-focused composer whose focus handler has not yet
    // synced Insert mode: let the field take the key and sync the mode.
    if tx.text_focused() {
        dispatch(state, UiEvent::EnterInput);
        return false;
    }

    match keymap::normal_action(input) {
        NormalAction::Escape => {
            dispatch(state, UiEvent::ExitInput);
            tx.blur();
            true
        }
        NormalAction::EnterInput => {
            dispatch(state, UiEvent::EnterInput);
            tx.focus_when_shown("composer", false);
            true
        }
        NormalAction::OpenPalette => {
            open_palette(state, tx);
            true
        }
        NormalAction::BeginLeader => {
            arm_leader(state, tx);
            true
        }
        NormalAction::FocusPanel(panel) => {
            dispatch(state, UiEvent::FocusPanel(panel));
            tx.blur();
            if panel == Panel::Transcript
                && let Some(index) = state.core.transcript_selected
            {
                tx.scroll_into_view(format!("transcript-item-{index}"));
            }
            true
        }
        NormalAction::Navigate(direction) => {
            dispatch(state, UiEvent::Navigate(direction));
            if state.core.panel == Panel::Transcript
                && let Some(index) = state.core.transcript_selected
            {
                tx.scroll_into_view(format!("transcript-item-{index}"));
            }
            true
        }
        NormalAction::None => false,
    }
}

fn highlighted_voice_id(state: &AppState) -> Option<String> {
    speech::selected_voice(
        state.core.voice.voices(),
        &state.voice_query.text,
        state.core.voice.picker_selected,
    )
    .map(|voice| voice.id.clone())
}

/// Reveal the currently highlighted voice row in the picker's scroll viewport.
///
/// Mirrors transcript navigation: `scroll_into_view` queues a reveal request
/// for the keyed `voice-row-<id>` element, resolved when the updated state
/// commits (including rows just mounted by opening the picker).
fn scroll_selected_voice_into_view(state: &AppState, tx: &mut Tx) {
    if !state.core.voice.picker_open {
        return;
    }
    if let Some(voice) = speech::selected_voice(
        state.core.voice.voices(),
        &state.voice_query.text,
        state.core.voice.picker_selected,
    ) {
        tx.scroll_into_view(format!("voice-row-{}", voice.id));
    }
}

fn move_voice_selection(state: &mut AppState, delta: isize, tx: &mut Tx) {
    if !state.core.voice.picker_open {
        return;
    }
    let len = speech::filtered_voices(state.core.voice.voices(), &state.voice_query.text).len();
    let next = commands::move_selection(state.core.voice.picker_selected, len, delta);
    dispatch(state, UiEvent::VoicePickerSelect(next));
    scroll_selected_voice_into_view(state, tx);
}

/// Play/replay the highlighted voice preview immediately (no debounce, no
/// auto-preview). A new request replaces any prior preview request/playback.
pub fn preview_highlighted(state: &mut AppState) {
    if !state.core.voice.picker_open {
        return;
    }
    if let Some(voice) = highlighted_voice_id(state) {
        dispatch(state, UiEvent::PreviewVoice(voice));
    }
}

fn choose_voice_id(state: &mut AppState, tx: &mut Tx, voice_id: &str) {
    match state.config.set_speech_voice(voice_id) {
        Ok(()) => {
            state.voice_query = TextEdit::new("");
            state.voice_search_focused = false;
            tx.blur();
            dispatch(state, UiEvent::VoiceChosen(voice_id.to_owned()));
        }
        Err(error) => {
            // Modal stays open with an inline error; old config is untouched.
            dispatch(
                state,
                UiEvent::VoiceSaveFailed(format!("Could not save voice: {error}")),
            );
        }
    }
}

/// Choose the highlighted voice (`c`, Enter, or the footer Choose button).
/// Writes the device config synchronously before closing the picker.
pub fn choose_highlighted(state: &mut AppState, tx: &mut Tx) {
    if !state.core.voice.picker_open {
        return;
    }
    if let Some(voice) = highlighted_voice_id(state) {
        choose_voice_id(state, tx, &voice);
    }
}

/// Reset the highlight (and scroll back to the first row) when the picker
/// search query changes; also stops any preview playback.
pub fn voice_query_changed(state: &mut AppState, tx: &mut Tx) {
    if state.core.voice.picker_open {
        dispatch(state, UiEvent::VoicePickerQueryChanged);
        scroll_selected_voice_into_view(state, tx);
    }
}

/// Track whether the picker search input owns keyboard focus.
pub fn voice_focus_changed(state: &mut AppState, focused: bool) {
    if focused && state.core.voice.picker_open {
        state.voice_search_focused = true;
    } else if !focused {
        state.voice_search_focused = false;
    }
}

/// Single click on a voice row: highlight only, blur search, stop preview.
pub fn voice_row_clicked(state: &mut AppState, index: usize, tx: &mut Tx) {
    if !state.core.voice.picker_open {
        return;
    }
    state.voice_search_focused = false;
    tx.blur();
    dispatch(state, UiEvent::VoicePickerSelect(index));
    scroll_selected_voice_into_view(state, tx);
}

/// Double click on a voice row: choose that voice immediately.
pub fn voice_row_double_clicked(state: &mut AppState, voice_id: String, tx: &mut Tx) {
    if state.core.voice.picker_open {
        choose_voice_id(state, tx, &voice_id);
    }
}

/// Open the voice picker modal in list mode (no autofocus on search).
pub fn open_voice_picker(state: &mut AppState, tx: &mut Tx) {
    if state.core.palette_open || state.core.voice.picker_open {
        return;
    }
    state.leader_pending = None;
    state.voice_query = TextEdit::new("");
    state.voice_search_focused = false;
    // Re-read the device config so hand edits apply live on every open.
    let configured = state.config.configured_voice();
    dispatch(state, UiEvent::VoiceConfigLoaded(configured));
    dispatch(state, UiEvent::OpenVoicePicker);
    tx.blur();
    // If a cached catalog anchors the selection to an off-screen current
    // voice, reveal that row as soon as the picker mounts.
    scroll_selected_voice_into_view(state, tx);
}

/// Close the voice picker, clear its query/focus flag, and stop preview.
pub fn close_voice_picker(state: &mut AppState, tx: &mut Tx) {
    state.voice_query = TextEdit::new("");
    state.voice_search_focused = false;
    state.leader_pending = None;
    dispatch(state, UiEvent::CloseVoicePicker);
    tx.blur();
}

/// Open the command palette and focus its search input.
pub fn open_palette(state: &mut AppState, tx: &mut Tx) {
    if !state.core.palette_open && !state.core.voice.picker_open {
        state.palette_query = TextEdit::new("");
        state.leader_pending = None;
        dispatch(state, UiEvent::OpenPalette);
        tx.focus_when_shown("palette-query", false);
    }
}

/// Close the command palette, clear its query, and drop focus.
pub fn close_palette(state: &mut AppState, tx: &mut Tx) {
    state.palette_query = TextEdit::new("");
    state.leader_pending = None;
    dispatch(state, UiEvent::ClosePalette);
    tx.blur();
}

/// Reset palette selection when the search query changes.
pub fn palette_query_changed(state: &mut AppState) {
    if state.core.palette_open {
        dispatch(state, UiEvent::PaletteSelect(0));
    }
}

/// Sync Normal/Insert mode with the composer field's focus changes. Both
/// modals (palette and voice picker) block entering Insert from stray focus.
pub fn composer_focus_changed(state: &mut AppState, focused: bool) {
    let modal_open = state.core.palette_open || state.core.voice.picker_open;
    if focused {
        if state.core.mode == Mode::Normal && !modal_open {
            dispatch(state, UiEvent::EnterInput);
        }
    } else if state.core.mode == Mode::Insert && !modal_open {
        dispatch(state, UiEvent::ExitInput);
    }
}

/// Execute a native command action.
pub fn run_command(state: &mut AppState, action: CommandAction, tx: &mut Tx) {
    match action {
        CommandAction::ShowPalette => open_palette(state, tx),
        CommandAction::ReloadClient => {
            state.leader_pending = None;
            reload::reload_dev_client(tx);
        }
        CommandAction::ToggleVoice => dispatch(state, UiEvent::MicClicked),
        CommandAction::ToggleSpeech => dispatch(state, UiEvent::ToggleSpeech),
        CommandAction::ChooseVoice => open_voice_picker(state, tx),
        CommandAction::ClearComposer => dispatch(state, UiEvent::ClearComposer),
        CommandAction::FocusComposer => {
            dispatch(state, UiEvent::EnterInput);
            tx.focus_when_shown("composer", false);
        }
    }
}
/// Close the palette and execute the selected palette command.
pub fn run_palette_command(state: &mut AppState, action: CommandAction, tx: &mut Tx) {
    close_palette(state, tx);
    run_command(state, action, tx);
}

pub fn run() {
    rune::App::new(AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        scenes: &[],
        ..AppSpec::new(APP_NAME, WINDOW, init, view::view)
    })
    .on_key_capture(key_capture)
    .on_quit(|state: &mut AppState, _tx: &mut Tx| state.shutdown_backend())
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn key_event(key: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key, mods }
    }

    fn text(value: &str) -> Key {
        Key::Text(value.to_string())
    }

    #[test]
    fn normalize_key_maps_named_and_arrow_keys() {
        assert_eq!(
            normalize_key(&key_event(Key::Escape, Mods::NONE)),
            KeyInput::Escape
        );
        assert_eq!(
            normalize_key(&key_event(Key::Enter, Mods::NONE)),
            KeyInput::Enter
        );
        assert_eq!(normalize_key(&key_event(Key::Up, Mods::NONE)), KeyInput::Up);
        assert_eq!(
            normalize_key(&key_event(Key::Down, Mods::NONE)),
            KeyInput::Down
        );
        assert_eq!(
            normalize_key(&key_event(Key::Left, Mods::NONE)),
            KeyInput::Left
        );
        assert_eq!(
            normalize_key(&key_event(Key::Right, Mods::NONE)),
            KeyInput::Right
        );
        assert_eq!(
            normalize_key(&key_event(Key::Backspace, Mods::NONE)),
            KeyInput::Other
        );
    }

    #[test]
    fn normalize_key_maps_command_chords_to_lowercase_ctrl() {
        assert_eq!(
            normalize_key(&key_event(Key::Command('K'), Mods::CMD)),
            KeyInput::Ctrl('k')
        );
        // Text carrying the platform shortcut modifier is a chord too.
        assert_eq!(
            normalize_key(&key_event(text("P"), Mods::CTRL)),
            KeyInput::Ctrl('p')
        );
        assert_eq!(
            normalize_key(&key_event(text("R"), Mods::CMD)),
            KeyInput::Ctrl('r')
        );
        assert_eq!(
            normalize_key(&key_event(text("v"), Mods::ALT)),
            KeyInput::Ctrl('v')
        );
        assert_eq!(
            normalize_key(&key_event(text("x"), Mods::LOGO)),
            KeyInput::Ctrl('x')
        );
        // Non-letter chords are not Normal-mode bindings.
        assert_eq!(
            normalize_key(&key_event(text("1"), Mods::CTRL)),
            KeyInput::Other
        );
        assert_eq!(
            normalize_key(&key_event(text(" "), Mods::CMD)),
            KeyInput::Other
        );
        assert_eq!(
            normalize_key(&key_event(text("é"), Mods::CTRL)),
            KeyInput::Other
        );
    }

    #[test]
    fn normalize_key_maps_plain_text_shifted_chars_and_space() {
        assert_eq!(
            normalize_key(&key_event(text(" "), Mods::NONE)),
            KeyInput::Space
        );
        assert_eq!(
            normalize_key(&key_event(text("j"), Mods::NONE)),
            KeyInput::Char('j')
        );
        assert_eq!(
            normalize_key(&key_event(text(":"), Mods::SHIFT)),
            KeyInput::Char(':')
        );
        assert_eq!(
            normalize_key(&key_event(text("I"), Mods::SHIFT)),
            KeyInput::Char('I')
        );
        assert_eq!(
            normalize_key(&key_event(text("ab"), Mods::NONE)),
            KeyInput::Other
        );
        assert_eq!(
            normalize_key(&key_event(text(""), Mods::NONE)),
            KeyInput::Other
        );
    }

    #[test]
    fn shutdown_backend_skips_waiting_when_runtime_never_started() {
        let mut state = init();
        let started = std::time::Instant::now();
        state.shutdown_backend();
        assert!(started.elapsed() < BACKEND_SHUTDOWN_TIMEOUT);
        let command = state.cmd_rx.as_mut().expect("command receiver").try_recv();
        assert!(matches!(
            command,
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        assert!(!backend::wait_shutdown(&state.shutdown_ack, Duration::ZERO));
    }

    #[test]
    fn shutdown_backend_sends_shutdown_and_waits_for_ack() {
        let mut state = init();
        let mut cmd_rx = state.cmd_rx.take().expect("command receiver");
        state.runtime_started = true;
        let ack = state.shutdown_ack.clone();
        let worker = std::thread::spawn(move || {
            let command = cmd_rx.blocking_recv().expect("shutdown command");
            assert!(matches!(command, BackendCommand::Shutdown));
            std::thread::sleep(Duration::from_millis(20));
            backend::signal_shutdown(&ack);
        });

        let started = std::time::Instant::now();
        state.shutdown_backend();
        let elapsed = started.elapsed();
        assert!(backend::wait_shutdown(&state.shutdown_ack, Duration::ZERO));
        worker.join().unwrap();
        assert!(elapsed >= Duration::from_millis(15));
        assert!(elapsed < Duration::from_secs(5));
    }

    #[test]
    fn shutdown_backend_wait_is_bounded_without_ack() {
        let mut state = init();
        state.runtime_started = true;
        let started = std::time::Instant::now();
        state.shutdown_backend();
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(300));
        assert!(elapsed < Duration::from_secs(5));
        assert!(!backend::wait_shutdown(&state.shutdown_ack, Duration::ZERO));
    }
}
