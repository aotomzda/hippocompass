//! Imperative shell runtime state: owns channels, `TextEdit`, background worker
//! lifecycle, and translates user intents ↔ pure reducer events/effects.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use hippocompass_core::{APP_NAME, ThoughtId};
use rune::{AppSpec, TextEdit, Tx, Waker};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::core::state::{self, CoreState, Effect, ServerMsg, UiEvent};
use crate::shell::backend::{self, BackendCommand};
use crate::shell::updater::UpdaterHandle;
use crate::shell::view;

const WINDOW: (f32, f32) = (1280.0, 820.0);

pub struct AppState {
    pub core: CoreState,
    pub draft: TextEdit,
    pub cmd_tx: UnboundedSender<BackendCommand>,
    pub msg_rx: Receiver<ServerMsg>,
    cmd_rx: Option<UnboundedReceiver<BackendCommand>>,
    msg_tx: Option<std::sync::mpsc::Sender<ServerMsg>>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
    runtime_started: bool,
    updater: Option<UpdaterHandle>,
}

fn init() -> AppState {
    let (cmd_tx, cmd_rx, msg_tx, msg_rx) = backend::channels();
    AppState {
        core: CoreState::default(),
        draft: TextEdit::default(),
        cmd_tx,
        msg_rx,
        cmd_rx: Some(cmd_rx),
        msg_tx: Some(msg_tx),
        waker_slot: Arc::new(Mutex::new(None)),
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
        backend::spawn_runtime(cmd_rx, state.cmd_tx.clone(), msg_tx, waker.clone());
    }
    // Mirrors OpenCode Desktop: start the background self-updater off the UI
    // path (headless snapshots and source/disabled builds get no updater).
    state.updater = UpdaterHandle::start(waker);
}

fn poll(state: &mut AppState, _now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    loop {
        match state.msg_rx.try_recv() {
            Ok(message) => {
                dispatch(state, UiEvent::Server(message));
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

pub fn toggle_mic(state: &mut AppState) {
    dispatch(state, UiEvent::MicClicked);
}

pub fn focus_thought(state: &mut AppState, id: ThoughtId) {
    dispatch(state, UiEvent::FocusThought(id));
}

pub fn update_clicked(state: &mut AppState) {
    dispatch(state, UiEvent::UpdateChipClicked);
}

pub fn run() {
    rune::run(AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        scenes: &[],
        ..AppSpec::new(APP_NAME, WINDOW, init, view::view)
    });
}
