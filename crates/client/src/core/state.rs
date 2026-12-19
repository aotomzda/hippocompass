//! Pure UI state and reducer.
//!
//! `update(CoreState, UiEvent) -> (CoreState, Vec<Effect>)` is deterministic and
//! side-effect free. The imperative shell executes returned effects (network
//! commands, draft edits) and feeds server messages back in as events.

use hippocompass_core::voice::{VoiceCatalog, VoiceOption, normalize_voice_id};
use hippocompass_core::{
    ChatEvent, ChatHistoryMessage, GraphResponse, ThoughtId, choose_initial_focus,
};

use crate::core::keymap::{self, Direction, Mode, Panel};
use crate::core::speech;
use crate::core::update::{self, UpdateAction, UpdatePhase, UpdateProblem, UpdateState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicState {
    Idle,
    Recording,
    Transcribing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechState {
    Idle,
    Preparing,
    Speaking,
}

/// Messages delivered from the imperative networking shell.
#[derive(Debug, Clone)]
pub enum ServerMsg {
    Graph(GraphResponse),
    History(Vec<ChatHistoryMessage>),
    ChatEvent(ChatEvent),
    ChatError(String),
    UndoDone {
        kind: String,
        id: i64,
    },
    UndoError {
        kind: String,
        id: i64,
        message: String,
    },
    MicState(MicState),
    VoicePreview {
        duration_ms: u64,
        waveform: Vec<f32>,
    },
    VoiceClip {
        duration_ms: u64,
        waveform: Vec<f32>,
    },
    Transcript(String),
    MicError(String),
    SpeechState {
        generation: u64,
        state: SpeechState,
    },
    SpeechError {
        generation: u64,
        message: String,
    },
    VoiceCatalog {
        generation: u64,
        catalog: VoiceCatalog,
    },
    VoiceLoadError {
        generation: u64,
        message: String,
    },
    PreviewError {
        generation: u64,
        message: String,
    },
    Update(UpdateState),
    UpdateError(String),
}

/// Side effects requested by the pure core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    SendChat(String),
    Undo { kind: String, id: i64 },
    ToggleMic,
    Speak { text: String, generation: u64 },
    StopSpeech,
    FetchVoices { generation: u64 },
    PreviewVoice { voice: String, generation: u64 },
    StopPreview,
    FetchGraph,
    ClearDraft,
    AppendDraft(String),
    CheckUpdate,
    InstallUpdate,
}

/// Inputs accepted by the pure reducer.
#[derive(Debug, Clone)]
pub enum UiEvent {
    Server(ServerMsg),
    SubmitDraft(String),
    RemoveVoiceClip(u64),
    UndoClicked {
        kind: String,
        id: i64,
    },
    MicClicked,
    ToggleSpeech,
    FocusThought(ThoughtId),
    UpdateChipClicked,
    EnterInput,
    ExitInput,
    FocusPanel(Panel),
    Navigate(Direction),
    OpenPalette,
    ClosePalette,
    PaletteSelect(usize),
    ClearComposer,
    OpenVoicePicker,
    CloseVoicePicker,
    VoicePickerSelect(usize),
    VoicePickerQueryChanged,
    PreviewVoice(String),
    #[allow(dead_code)] // shell-driven stop hook; reducer behavior covered by tests
    StopPreview,
    VoiceChosen(String),
    VoiceSaveFailed(String),
    VoiceConfigLoaded(Option<String>),
    RetryVoices,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VoiceClip {
    pub id: u64,
    pub duration_ms: u64,
    pub waveform: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct VoicePreview {
    pub duration_ms: u64,
    pub waveform: Vec<f32>,
}

/// In-app read-aloud voice picker state. WAV bytes never live here (preview
/// audio is handled entirely by the backend shell and its device cache).
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceState {
    /// Device-configured voice id from the app config (validated syntax).
    pub configured: Option<String>,
    /// Last fetched voice catalog (cached for rendering while refreshing).
    pub catalog: Option<VoiceCatalog>,
    pub loading: bool,
    pub load_error: Option<String>,
    pub preview_error: Option<String>,
    pub picker_error: Option<String>,
    pub picker_open: bool,
    pub picker_selected: usize,
    preview_generation: u64,
    /// Monotonic catalog-fetch request id; only the latest response applies.
    fetch_generation: u64,
    /// True until the highlight is anchored to the current/effective voice.
    anchor_pending: bool,
}

impl Default for VoiceState {
    fn default() -> Self {
        Self {
            configured: None,
            catalog: None,
            loading: false,
            load_error: None,
            preview_error: None,
            picker_error: None,
            picker_open: false,
            picker_selected: 0,
            preview_generation: 0,
            fetch_generation: 0,
            anchor_pending: false,
        }
    }
}

impl VoiceState {
    /// Catalog voices in server order (empty when no catalog is loaded).
    pub fn voices(&self) -> &[VoiceOption] {
        self.catalog
            .as_ref()
            .map(|catalog| catalog.voices.as_slice())
            .unwrap_or(&[])
    }

    /// Effective/current voice id for display and highlight anchoring.
    pub fn effective_voice(&self) -> String {
        speech::effective_voice_id(self.configured.as_deref(), self.catalog.as_ref())
    }

    /// User-facing label for the current/effective voice.
    pub fn current_label(&self) -> String {
        speech::current_voice_label(self.configured.as_deref(), self.catalog.as_ref())
    }

    fn anchor_selection(&mut self) {
        let effective = self.effective_voice();
        let position = self.voices().iter().position(|voice| voice.id == effective);
        self.picker_selected = position.unwrap_or(0);
    }

    fn clamp_selection(&mut self) {
        let len = self.voices().len();
        self.picker_selected = if len == 0 {
            0
        } else {
            self.picker_selected.min(len - 1)
        };
    }
}

fn normalize_config_voice(configured: Option<String>) -> Option<String> {
    let voice = configured?;
    let trimmed = voice.trim();
    if trimmed.is_empty() {
        return None;
    }
    normalize_voice_id(trimmed).ok().map(str::to_owned)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub text: String,
    pub streaming: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityStatus {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub call_id: String,
    pub label: String,
    pub detail: String,
    pub status: ActivityStatus,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionCard {
    pub kind: String,
    pub id: i64,
    pub title: String,
    pub detail: Option<String>,
    pub undone: bool,
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Message(Message),
    Activity(Activity),
    Action(ActionCard),
    Notice { text: String, error: bool },
}

#[derive(Debug, Clone)]
pub struct CoreState {
    pub graph: GraphResponse,
    pub active: Option<ThoughtId>,
    pub items: Vec<Item>,
    pub mic: MicState,
    pub voice_clips: Vec<VoiceClip>,
    pub voice_preview: Option<VoicePreview>,
    voice_seq: u64,
    pub speech: SpeechState,
    speech_seq: u64,
    pub busy: bool,
    pub local_seq: u64,
    pub update: UpdateState,
    pub manual_check_pending: bool,
    /// Manual update failures stay as a compact top-bar retry state instead of
    /// being appended to the conversation transcript.
    pub update_problem: UpdateProblem,
    pub mode: Mode,
    pub panel: Panel,
    pub palette_open: bool,
    pub palette_selected: usize,
    pub transcript_selected: Option<usize>,
    pub voice: VoiceState,
}

impl Default for CoreState {
    fn default() -> Self {
        Self {
            graph: GraphResponse {
                thoughts: Vec::new(),
                links: Vec::new(),
            },
            active: None,
            items: Vec::new(),
            mic: MicState::Idle,
            voice_clips: Vec::new(),
            voice_preview: None,
            voice_seq: 0,
            speech: SpeechState::Idle,
            speech_seq: 0,
            busy: false,
            local_seq: 0,
            update: UpdateState::default(),
            manual_check_pending: false,
            update_problem: UpdateProblem::None,
            mode: Mode::Normal,
            panel: Panel::Plex,
            palette_open: false,
            palette_selected: 0,
            transcript_selected: None,
            voice: VoiceState::default(),
        }
    }
}

/// Pure transition function: `(state, event) -> (next state, effects)`.
pub fn update(mut state: CoreState, event: UiEvent) -> (CoreState, Vec<Effect>) {
    let mut effects = Vec::new();
    match event {
        UiEvent::SubmitDraft(text) => {
            let text = text.trim().to_owned();
            if text.is_empty() {
                return (state, effects);
            }
            state.local_seq += 1;
            state.items.push(Item::Message(Message {
                id: format!("local-{}", state.local_seq),
                role: Role::User,
                text: text.clone(),
                streaming: false,
            }));
            state.busy = true;
            state.voice_clips.clear();
            state.voice_preview = None;
            effects.push(Effect::SendChat(text));
            effects.push(Effect::ClearDraft);
        }
        UiEvent::RemoveVoiceClip(id) => {
            state.voice_clips.retain(|clip| clip.id != id);
        }
        UiEvent::UndoClicked { kind, id } => {
            if let Some(card) = find_action_mut(&mut state.items, &kind, id) {
                if card.undone || card.busy {
                    return (state, effects);
                }
                card.busy = true;
                effects.push(Effect::Undo { kind, id });
            }
        }
        UiEvent::MicClicked => {
            if state.mic != MicState::Transcribing {
                effects.push(Effect::ToggleMic);
            }
        }
        UiEvent::ToggleSpeech => {
            // Read-aloud toggling is ignored while the voice picker modal is
            // open so preview and read-aloud never overlap.
            if !state.voice.picker_open {
                match state.speech {
                    SpeechState::Idle => {
                        if let Some(text) = speech::latest_assistant_speech(&state.items) {
                            state.speech_seq += 1;
                            state.speech = SpeechState::Preparing;
                            effects.push(Effect::Speak {
                                text,
                                generation: state.speech_seq,
                            });
                        } else {
                            state.items.push(Item::Notice {
                                text: speech::NOTHING_TO_READ.to_owned(),
                                error: false,
                            });
                        }
                    }
                    SpeechState::Preparing | SpeechState::Speaking => {
                        state.speech_seq += 1;
                        state.speech = SpeechState::Idle;
                        effects.push(Effect::StopSpeech);
                    }
                }
            }
        }
        UiEvent::FocusThought(id) => {
            if state.graph.thoughts.iter().any(|thought| thought.id == id) {
                state.active = Some(id);
            }
        }
        UiEvent::UpdateChipClicked => {
            let Some(chip) = update::update_chip(
                &state.update,
                state.manual_check_pending,
                state.update_problem,
            ) else {
                return (state, effects);
            };
            match chip.action {
                UpdateAction::Check => {
                    if !matches!(
                        state.update.phase,
                        UpdatePhase::Checking
                            | UpdatePhase::Downloading
                            | UpdatePhase::Installing(_)
                    ) {
                        state.manual_check_pending = true;
                        state.update_problem = UpdateProblem::None;
                        effects.push(Effect::CheckUpdate);
                    }
                }
                UpdateAction::Install => {
                    if matches!(
                        state.update.phase,
                        UpdatePhase::Ready(_) | UpdatePhase::DownloadRequired(_)
                    ) {
                        effects.push(Effect::InstallUpdate);
                    }
                }
                UpdateAction::None => {}
            }
        }
        UiEvent::EnterInput => {
            if !state.palette_open && !state.voice.picker_open {
                state.mode = Mode::Insert;
                state.panel = Panel::Composer;
            }
        }
        UiEvent::ExitInput => {
            state.mode = Mode::Normal;
        }
        UiEvent::FocusPanel(panel) => {
            if !state.palette_open && !state.voice.picker_open {
                state.panel = panel;
                if panel == Panel::Transcript
                    && state.transcript_selected.is_none()
                    && !state.items.is_empty()
                {
                    state.transcript_selected = Some(state.items.len() - 1);
                }
            }
        }
        UiEvent::Navigate(direction) => {
            if state.mode == Mode::Normal && !state.palette_open && !state.voice.picker_open {
                match state.panel {
                    Panel::Plex => {
                        if let Some(next) = keymap::plex_step(&state.graph, state.active, direction)
                        {
                            state.active = Some(next);
                        }
                    }
                    Panel::Transcript => {
                        state.transcript_selected = keymap::transcript_step(
                            &state.items,
                            state.transcript_selected,
                            direction,
                        );
                    }
                    Panel::Composer => {}
                }
            }
        }
        UiEvent::OpenPalette => {
            if state.mode == Mode::Normal && !state.palette_open && !state.voice.picker_open {
                state.palette_open = true;
                state.palette_selected = 0;
            }
        }
        UiEvent::ClosePalette => {
            state.palette_open = false;
            state.palette_selected = 0;
        }
        UiEvent::PaletteSelect(index) => {
            if state.palette_open {
                state.palette_selected = index;
            }
        }
        UiEvent::ClearComposer => {
            state.voice_clips.clear();
            state.voice_preview = None;
            effects.push(Effect::ClearDraft);
        }
        UiEvent::OpenVoicePicker => {
            if state.palette_open || state.voice.picker_open {
                return (state, effects);
            }
            // Opening the picker stops active read-aloud so preview and
            // read-aloud can never overlap.
            state.speech_seq += 1;
            state.speech = SpeechState::Idle;
            effects.push(Effect::StopSpeech);

            state.voice.picker_open = true;
            state.voice.preview_generation += 1;
            state.voice.loading = true;
            state.voice.load_error = None;
            state.voice.preview_error = None;
            state.voice.picker_error = None;
            state.voice.anchor_pending = true;
            if state.voice.catalog.is_some() {
                state.voice.anchor_selection();
                state.voice.anchor_pending = false;
            } else {
                state.voice.picker_selected = 0;
            }
            effects.push(Effect::StopPreview);
            state.voice.fetch_generation += 1;
            effects.push(Effect::FetchVoices {
                generation: state.voice.fetch_generation,
            });
        }
        UiEvent::CloseVoicePicker => {
            if state.voice.picker_open {
                state.voice.picker_open = false;
                state.voice.preview_error = None;
                state.voice.picker_error = None;
                state.voice.anchor_pending = false;
                state.voice.preview_generation += 1;
                effects.push(Effect::StopPreview);
            }
        }
        UiEvent::VoicePickerSelect(index) => {
            if state.voice.picker_open {
                state.voice.picker_selected = index;
                state.voice.anchor_pending = false;
                state.voice.preview_error = None;
                state.voice.preview_generation += 1;
                effects.push(Effect::StopPreview);
            }
        }
        UiEvent::VoicePickerQueryChanged => {
            if state.voice.picker_open {
                state.voice.picker_selected = 0;
                state.voice.anchor_pending = false;
                state.voice.preview_error = None;
                state.voice.preview_generation += 1;
                effects.push(Effect::StopPreview);
            }
        }
        UiEvent::PreviewVoice(voice) => {
            if state.voice.picker_open && !voice.trim().is_empty() {
                state.voice.preview_generation += 1;
                state.voice.preview_error = None;
                effects.push(Effect::PreviewVoice {
                    voice,
                    generation: state.voice.preview_generation,
                });
            }
        }
        UiEvent::StopPreview => {
            state.voice.preview_generation += 1;
            state.voice.preview_error = None;
            effects.push(Effect::StopPreview);
        }
        UiEvent::VoiceChosen(id) => {
            state.voice.configured = normalize_config_voice(Some(id));
            state.voice.picker_open = false;
            state.voice.preview_error = None;
            state.voice.picker_error = None;
            state.voice.anchor_pending = false;
            state.voice.preview_generation += 1;
            effects.push(Effect::StopPreview);
        }
        UiEvent::VoiceSaveFailed(message) => {
            if state.voice.picker_open {
                state.voice.picker_error = Some(message);
            }
        }
        UiEvent::VoiceConfigLoaded(configured) => {
            state.voice.configured = normalize_config_voice(configured);
            if state.voice.picker_open
                && state.voice.anchor_pending
                && state.voice.catalog.is_some()
            {
                state.voice.anchor_selection();
                state.voice.anchor_pending = false;
            }
        }
        UiEvent::RetryVoices => {
            if state.voice.picker_open {
                state.voice.loading = true;
                state.voice.load_error = None;
                state.voice.preview_error = None;
                state.voice.fetch_generation += 1;
                effects.push(Effect::FetchVoices {
                    generation: state.voice.fetch_generation,
                });
            }
        }
        UiEvent::Server(message) => apply_server_msg(&mut state, message, &mut effects),
    }
    (state, effects)
}

fn apply_server_msg(state: &mut CoreState, message: ServerMsg, effects: &mut Vec<Effect>) {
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
            state.active = choose_initial_focus(&state.graph.thoughts, &state.graph.links);
        }
        ServerMsg::History(history) => {
            if state.items.is_empty() {
                for message in history {
                    if message.text.trim().is_empty() {
                        continue;
                    }
                    state.items.push(Item::Message(Message {
                        id: message.id,
                        role: if message.role == "user" {
                            Role::User
                        } else {
                            Role::Assistant
                        },
                        text: message.text,
                        streaming: false,
                    }));
                }
            }
        }
        ServerMsg::ChatEvent(event) => apply_chat_event(state, event, effects),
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
        ServerMsg::MicState(mic) => {
            state.mic = mic;
            if mic == MicState::Recording {
                state.voice_preview = Some(VoicePreview::default());
            } else {
                state.voice_preview = None;
            }
            if mic != MicState::Transcribing {
                state.voice_clips.clear();
            }
        }
        ServerMsg::VoicePreview {
            duration_ms,
            waveform,
        } => {
            if state.mic == MicState::Recording {
                state.voice_preview = Some(VoicePreview {
                    duration_ms,
                    waveform,
                });
            }
        }
        ServerMsg::VoiceClip {
            duration_ms,
            waveform,
        } => {
            state.voice_seq += 1;
            state.voice_clips.push(VoiceClip {
                id: state.voice_seq,
                duration_ms,
                waveform,
            });
            state.voice_preview = None;
        }
        ServerMsg::Transcript(text) => {
            state.voice_clips.clear();
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                effects.push(Effect::AppendDraft(trimmed.to_owned()));
            }
        }
        ServerMsg::MicError(message) => {
            state.mic = MicState::Idle;
            state.voice_preview = None;
            state.voice_clips.clear();
            state.items.push(Item::Notice {
                text: message,
                error: true,
            });
        }
        ServerMsg::SpeechState {
            generation,
            state: next,
        } => {
            if generation == state.speech_seq {
                state.speech = next;
            }
        }
        ServerMsg::SpeechError {
            generation,
            message,
        } => {
            if generation == state.speech_seq {
                state.speech = SpeechState::Idle;
                state.items.push(Item::Notice {
                    text: message,
                    error: true,
                });
            }
        }
        ServerMsg::VoiceCatalog {
            generation,
            catalog,
        } => {
            // Stale responses from superseded fetches are ignored entirely.
            if generation != state.voice.fetch_generation {
                return;
            }
            let anchor_pending = state.voice.anchor_pending;
            state.voice.catalog = Some(catalog);
            state.voice.loading = false;
            state.voice.load_error = None;
            if state.voice.picker_open {
                if anchor_pending {
                    state.voice.anchor_selection();
                    state.voice.anchor_pending = false;
                } else {
                    state.voice.clamp_selection();
                }
            }
        }
        ServerMsg::VoiceLoadError {
            generation,
            message,
        } => {
            if generation != state.voice.fetch_generation {
                return;
            }
            state.voice.loading = false;
            state.voice.load_error = Some(message);
        }
        ServerMsg::PreviewError {
            generation,
            message,
        } => {
            if state.voice.picker_open && generation == state.voice.preview_generation {
                state.voice.preview_error = Some(message);
            }
        }
        ServerMsg::Update(update) => {
            state.update = update;
            match &state.update.phase {
                UpdatePhase::Error(_) => {
                    if state.manual_check_pending {
                        state.manual_check_pending = false;
                        state.update_problem = UpdateProblem::CheckFailed;
                    }
                }
                UpdatePhase::Idle
                | UpdatePhase::Checking
                | UpdatePhase::Downloading
                | UpdatePhase::Installing(_) => {}
                UpdatePhase::Disabled
                | UpdatePhase::UpToDate
                | UpdatePhase::Installed(_)
                | UpdatePhase::Ready(_)
                | UpdatePhase::DownloadRequired(_) => {
                    state.manual_check_pending = false;
                    state.update_problem = UpdateProblem::None;
                }
            }
        }
        ServerMsg::UpdateError(_message) => {
            state.manual_check_pending = false;
            state.update_problem = UpdateProblem::ApplyFailed;
        }
    }
}

fn apply_chat_event(state: &mut CoreState, event: ChatEvent, effects: &mut Vec<Effect>) {
    match event {
        ChatEvent::User { .. } => {
            // The UI already echoes the user's message locally on submit.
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
            effects.push(Effect::FetchGraph);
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

fn find_action_mut<'a>(items: &'a mut [Item], kind: &str, id: i64) -> Option<&'a mut ActionCard> {
    items.iter_mut().rev().find_map(|item| match item {
        Item::Action(card) if card.kind == kind && card.id == id => Some(card),
        _ => None,
    })
}

/// Pure helper for appending a voice transcript to existing composer text.
pub fn append_draft(existing: &str, addition: &str) -> String {
    let addition = addition.trim();
    if addition.is_empty() {
        return existing.to_owned();
    }
    let mut next = existing.to_owned();
    if !next.is_empty() && !next.ends_with(char::is_whitespace) {
        next.push(' ');
    }
    next.push_str(addition);
    next
}

pub fn describe_tool(name: &str, input: &serde_json::Value) -> (String, String) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use hippocompass_core::voice::DEFAULT_SPEECH_VOICE;
    use hippocompass_core::{Link, LinkId, LinkKind, Thought};

    fn graph() -> GraphResponse {
        GraphResponse {
            thoughts: vec![
                Thought {
                    id: ThoughtId(1),
                    title: "Language".into(),
                    note_markdown: String::new(),
                    thought_type: None,
                    tags: vec![],
                    created_at: 0,
                    updated_at: 0,
                },
                Thought {
                    id: ThoughtId(2),
                    title: "English".into(),
                    note_markdown: String::new(),
                    thought_type: None,
                    tags: vec![],
                    created_at: 0,
                    updated_at: 0,
                },
            ],
            links: vec![Link {
                id: LinkId(1),
                source: ThoughtId(1),
                target: ThoughtId(2),
                kind: LinkKind::Child,
                label: None,
                color: None,
                created_at: 0,
            }],
        }
    }

    #[test]
    fn submit_emits_send_and_clear_effects() {
        let (state, effects) = update(
            CoreState::default(),
            UiEvent::SubmitDraft("  hello  ".into()),
        );
        assert_eq!(
            effects,
            vec![Effect::SendChat("hello".into()), Effect::ClearDraft]
        );
        assert!(state.busy);
        assert_eq!(state.items.len(), 1);
        assert_eq!(
            state.items[0],
            Item::Message(Message {
                id: "local-1".into(),
                role: Role::User,
                text: "hello".into(),
                streaming: false,
            })
        );
    }

    #[test]
    fn empty_submit_is_ignored() {
        let (state, effects) = update(CoreState::default(), UiEvent::SubmitDraft("   ".into()));
        assert!(effects.is_empty());
        assert!(state.items.is_empty());
    }

    #[test]
    fn graph_sets_initial_focus_to_highest_degree() {
        let (state, effects) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::Graph(graph())),
        );
        assert!(effects.is_empty());
        assert_eq!(state.active, Some(ThoughtId(2))); // degree tie → newest id
    }

    #[test]
    fn streaming_chat_events_build_transcript_and_action_cards_trigger_fetch() {
        let (state, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::ChatEvent(ChatEvent::TurnStarted {
                message_id: "m1".into(),
            })),
        );
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::ChatEvent(ChatEvent::TextDelta {
                message_id: "m1".into(),
                delta: "Hi".into(),
            })),
        );
        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::ChatEvent(ChatEvent::ActionCard {
                kind: "create_thought".into(),
                id: 9,
                title: "Created thought “x”".into(),
                detail: None,
            })),
        );
        assert_eq!(effects, vec![Effect::FetchGraph]);
        assert_eq!(
            state.items[0],
            Item::Message(Message {
                id: "m1".into(),
                role: Role::Assistant,
                text: "Hi".into(),
                streaming: true,
            })
        );
        assert!(matches!(
            state.items[1],
            Item::Action(ActionCard { id: 9, .. })
        ));

        let (state, effects) = update(
            state,
            UiEvent::UndoClicked {
                kind: "create_thought".into(),
                id: 9,
            },
        );
        assert_eq!(
            effects,
            vec![Effect::Undo {
                kind: "create_thought".into(),
                id: 9
            }]
        );
        assert!(matches!(&state.items[1], Item::Action(card) if card.busy));

        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::UndoDone {
                kind: "create_thought".into(),
                id: 9,
            }),
        );
        assert!(matches!(&state.items[1], Item::Action(card) if card.undone && !card.busy));
    }

    #[test]
    fn tool_activity_and_transcript_draft_effects() {
        let input = serde_json::json!({"agent": "curator", "description": "Add river"});
        let (state, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::ChatEvent(ChatEvent::ToolStarted {
                call_id: "c1".into(),
                name: "tool".into(),
                input,
            })),
        );
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::ChatEvent(ChatEvent::ToolFinished {
                call_id: "c1".into(),
                name: None,
                ok: true,
                summary: Some("done\nmore".into()),
            })),
        );
        assert!(matches!(
            &state.items[0],
            Item::Activity(activity)
                if activity.label == "Subagent · curator"
                    && activity.status == ActivityStatus::Done
                    && activity.summary.as_deref() == Some("done")
        ));

        let (state, effects) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::Transcript(" hello ".into())),
        );
        assert_eq!(effects, vec![Effect::AppendDraft("hello".into())]);
        assert_eq!(state.mic, MicState::Idle);
        assert_eq!(append_draft("", "hello"), "hello");
        assert_eq!(append_draft("hi", "there"), "hi there");
        assert_eq!(append_draft("hi ", "there"), "hi there");
    }

    #[test]
    fn mic_click_only_emits_when_not_transcribing() {
        let (state, effects) = update(CoreState::default(), UiEvent::MicClicked);
        assert_eq!(effects, vec![Effect::ToggleMic]);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::MicState(MicState::Transcribing)),
        );
        let (_, effects) = update(state, UiEvent::MicClicked);
        assert!(effects.is_empty());
    }

    fn update_state(phase: UpdatePhase) -> UpdateState {
        UpdateState {
            phase,
            current_version: "0.1.0".into(),
            target_version: None,
            progress_percent: None,
            error: None,
        }
    }

    #[test]
    fn manual_update_check_updates_top_bar_without_touching_transcript() {
        let (state, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::Idle))),
        );
        let (state, effects) = update(state, UiEvent::UpdateChipClicked);
        assert_eq!(effects, vec![Effect::CheckUpdate]);
        assert!(state.manual_check_pending);

        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::Checking))),
        );
        assert!(state.manual_check_pending);

        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::UpToDate))),
        );
        assert!(!state.manual_check_pending);
        assert_eq!(state.update_problem, UpdateProblem::None);
        assert!(state.items.is_empty(), "up-to-date stays out of the chat");
    }

    #[test]
    fn ready_update_installs_on_click_and_manual_check_is_quiet_in_chat() {
        let (state, effects) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::Ready(
                "0.2.0".into(),
            )))),
        );
        assert!(effects.is_empty());
        assert!(update::corner_update_button(&state.update).is_some());
        let (state, effects) = update(state, UiEvent::UpdateChipClicked);
        assert_eq!(effects, vec![Effect::InstallUpdate]);
        assert!(state.items.is_empty());

        let (mut manual, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::Idle))),
        );
        manual = update(manual, UiEvent::UpdateChipClicked).0;
        let (manual, _) = update(
            manual,
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::Ready(
                "0.2.0".into(),
            )))),
        );
        assert!(!manual.manual_check_pending);
        assert!(manual.items.is_empty());
        assert!(update::corner_update_button(&manual.update).is_some());
    }

    #[test]
    fn manual_check_failures_stay_compact_in_top_bar_and_never_spam_chat() {
        let (state, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::Update(update_state(
                UpdatePhase::DownloadRequired("0.2.0".into()),
            ))),
        );
        let (_, effects) = update(state, UiEvent::UpdateChipClicked);
        assert_eq!(effects, vec![Effect::InstallUpdate]);

        let (state, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::Idle))),
        );
        let (state, _) = update(state, UiEvent::UpdateChipClicked);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::Error(
                "offline".into(),
            )))),
        );
        assert!(!state.manual_check_pending);
        assert_eq!(state.update_problem, UpdateProblem::CheckFailed);
        assert!(
            state.items.is_empty(),
            "failure must not append chat notices"
        );

        // Repeated manual clicks replace the same compact top-bar state.
        let (state, _) = update(state, UiEvent::UpdateChipClicked);
        assert_eq!(state.update_problem, UpdateProblem::None);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::Error(
                "offline".into(),
            )))),
        );
        assert_eq!(state.update_problem, UpdateProblem::CheckFailed);
        assert!(state.items.is_empty());

        // Automatic failures (no manual check pending) stay invisible.
        let (state, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::Update(update_state(UpdatePhase::Error(
                "offline".into(),
            )))),
        );
        assert_eq!(state.update_problem, UpdateProblem::None);
        assert!(state.items.is_empty());
    }

    fn transcribing_with_clip() -> CoreState {
        let (state, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::MicState(MicState::Transcribing)),
        );
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::VoiceClip {
                duration_ms: 1200,
                waveform: vec![0.1, 0.3, 0.5],
            }),
        );
        state
    }

    #[test]
    fn recording_cycle_tracks_preview_and_transcribing_clip() {
        let (state, effects) = update(CoreState::default(), UiEvent::MicClicked);
        assert_eq!(effects, vec![Effect::ToggleMic]);

        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::MicState(MicState::Recording)),
        );
        assert!(effects.is_empty());
        assert_eq!(state.mic, MicState::Recording);
        assert_eq!(state.voice_preview, Some(VoicePreview::default()));
        assert!(state.voice_clips.is_empty());

        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::VoicePreview {
                duration_ms: 250,
                waveform: vec![0.1, 0.4, 0.2],
            }),
        );
        assert_eq!(
            state.voice_preview,
            Some(VoicePreview {
                duration_ms: 250,
                waveform: vec![0.1, 0.4, 0.2],
            })
        );

        // Stopping clears the live preview; no clip panel exists yet.
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::MicState(MicState::Transcribing)),
        );
        assert_eq!(state.mic, MicState::Transcribing);
        assert_eq!(state.voice_preview, None);
        assert!(state.voice_clips.is_empty());

        // The stopped clip arrives while transcribing and stays visible.
        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::VoiceClip {
                duration_ms: 1200,
                waveform: vec![0.1, 0.3, 0.5],
            }),
        );
        assert!(effects.is_empty());
        assert_eq!(state.voice_preview, None);
        assert_eq!(
            state.voice_clips,
            vec![VoiceClip {
                id: 1,
                duration_ms: 1200,
                waveform: vec![0.1, 0.3, 0.5],
            }]
        );

        // A stale preview arriving while transcribing is ignored.
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::VoicePreview {
                duration_ms: 999,
                waveform: vec![0.9],
            }),
        );
        assert_eq!(state.voice_preview, None);

        // Removing the clip early dismisses the transcribing panel.
        let (state, effects) = update(state, UiEvent::RemoveVoiceClip(1));
        assert!(effects.is_empty());
        assert!(state.voice_clips.is_empty());
    }

    #[test]
    fn transcript_dismisses_clip_panel_and_appends_trimmed_text() {
        let state = transcribing_with_clip();
        assert_eq!(state.voice_clips.len(), 1);

        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::Transcript(" hello ".into())),
        );
        assert_eq!(effects, vec![Effect::AppendDraft("hello".into())]);
        assert!(state.voice_clips.is_empty());
        assert_eq!(state.voice_preview, None);
    }

    #[test]
    fn whitespace_transcript_still_dismisses_clip_panel() {
        let state = transcribing_with_clip();
        assert_eq!(state.voice_clips.len(), 1);

        let (state, effects) = update(state, UiEvent::Server(ServerMsg::Transcript("   ".into())));
        assert!(effects.is_empty());
        assert!(state.voice_clips.is_empty());
        assert_eq!(state.voice_preview, None);
    }

    #[test]
    fn idle_clears_leftover_voice_clips_and_ignores_stale_preview() {
        let state = transcribing_with_clip();
        let (state, _) = update(state, UiEvent::Server(ServerMsg::MicState(MicState::Idle)));
        assert_eq!(state.mic, MicState::Idle);
        assert!(state.voice_clips.is_empty());
        assert_eq!(state.voice_preview, None);

        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::VoicePreview {
                duration_ms: 50,
                waveform: vec![0.5],
            }),
        );
        assert_eq!(state.voice_preview, None);
    }

    #[test]
    fn starting_a_new_recording_drops_stale_voice_clips() {
        let state = transcribing_with_clip();
        assert_eq!(state.voice_clips.len(), 1);

        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::MicState(MicState::Recording)),
        );
        assert_eq!(state.mic, MicState::Recording);
        assert!(state.voice_clips.is_empty());
        assert_eq!(state.voice_preview, Some(VoicePreview::default()));
    }

    #[test]
    fn submit_clears_clips_and_preview_but_whitespace_does_not() {
        let mut state = CoreState::default();
        state.voice_clips.push(VoiceClip {
            id: 1,
            duration_ms: 500,
            waveform: vec![0.3],
        });
        state.voice_preview = Some(VoicePreview {
            duration_ms: 100,
            waveform: vec![0.4],
        });

        let (state, effects) = update(state, UiEvent::SubmitDraft("   ".into()));
        assert!(effects.is_empty());
        assert_eq!(state.voice_clips.len(), 1);
        assert_eq!(state.voice_clips[0].id, 1);
        assert_eq!(
            state.voice_preview,
            Some(VoicePreview {
                duration_ms: 100,
                waveform: vec![0.4],
            })
        );

        let (state, effects) = update(state, UiEvent::SubmitDraft(" hello ".into()));
        assert_eq!(
            effects,
            vec![Effect::SendChat("hello".into()), Effect::ClearDraft]
        );
        assert!(state.voice_clips.is_empty());
        assert_eq!(state.voice_preview, None);
        assert_eq!(state.items.len(), 1);
    }

    #[test]
    fn mic_error_clears_preview_sets_idle_and_notices() {
        let (state, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::MicState(MicState::Recording)),
        );
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::VoicePreview {
                duration_ms: 300,
                waveform: vec![0.2, 0.1],
            }),
        );
        assert!(state.voice_preview.is_some());

        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::MicError("microphone missing".into())),
        );
        assert!(effects.is_empty());
        assert_eq!(state.mic, MicState::Idle);
        assert_eq!(state.voice_preview, None);
        assert!(matches!(
            state.items.last(),
            Some(Item::Notice { text, error: true }) if text == "microphone missing"
        ));
    }

    #[test]
    fn mic_error_dismisses_in_flight_transcribing_clip() {
        let state = transcribing_with_clip();
        assert_eq!(state.voice_clips.len(), 1);

        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::MicError("transcription failed".into())),
        );
        assert!(effects.is_empty());
        assert_eq!(state.mic, MicState::Idle);
        assert_eq!(state.voice_preview, None);
        assert!(state.voice_clips.is_empty());
        assert!(matches!(
            state.items.last(),
            Some(Item::Notice { text, error: true }) if text == "transcription failed"
        ));
    }

    fn navigation_graph() -> GraphResponse {
        // Language(1) -> English(2) -> Vocabulary(4) -> apple(6);
        // Vocabulary(4) —jump— 語彙(5).
        let thought = |id: i64, title: &str| Thought {
            id: ThoughtId(id),
            title: title.into(),
            note_markdown: String::new(),
            thought_type: None,
            tags: vec![],
            created_at: 0,
            updated_at: 0,
        };
        let link = |id: i64, source: i64, target: i64, kind: LinkKind| Link {
            id: LinkId(id),
            source: ThoughtId(source),
            target: ThoughtId(target),
            kind,
            label: None,
            color: None,
            created_at: 0,
        };
        GraphResponse {
            thoughts: vec![
                thought(1, "Language"),
                thought(2, "English"),
                thought(4, "Vocabulary"),
                thought(5, "語彙"),
                thought(6, "apple"),
            ],
            links: vec![
                link(1, 1, 2, LinkKind::Child),
                link(2, 2, 4, LinkKind::Child),
                link(3, 4, 6, LinkKind::Child),
                link(4, 4, 5, LinkKind::Jump),
            ],
        }
    }

    fn navigation_items(count: usize) -> Vec<Item> {
        (0..count)
            .map(|index| Item::Notice {
                text: format!("note {index}"),
                error: false,
            })
            .collect()
    }

    #[test]
    fn vim_modes_panels_and_palette_state() {
        let (state, effects) = update(CoreState::default(), UiEvent::OpenPalette);
        assert!(effects.is_empty());
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.panel, Panel::Plex);
        assert!(state.palette_open);
        assert_eq!(state.palette_selected, 0);
        assert_eq!(state.transcript_selected, None);

        // While the palette is open, modal transitions and navigation are ignored.
        let mut blocked = state.clone();
        blocked.graph = navigation_graph();
        blocked.active = Some(ThoughtId(4));
        blocked.items = navigation_items(3);
        let (blocked, _) = update(blocked, UiEvent::EnterInput);
        assert_eq!(blocked.mode, Mode::Normal);
        assert_eq!(blocked.panel, Panel::Plex);
        let (blocked, _) = update(blocked, UiEvent::FocusPanel(Panel::Transcript));
        assert_eq!(blocked.panel, Panel::Plex);
        assert_eq!(blocked.transcript_selected, None);
        let (blocked, _) = update(blocked, UiEvent::Navigate(Direction::Down));
        assert_eq!(blocked.active, Some(ThoughtId(4)));
        assert_eq!(blocked.transcript_selected, None);

        // ExitInput leaves an open palette untouched.
        let (state, _) = update(state, UiEvent::ExitInput);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.palette_open);

        let (state, _) = update(state, UiEvent::PaletteSelect(2));
        assert_eq!(state.palette_selected, 2);
        let (state, _) = update(state, UiEvent::ClosePalette);
        assert!(!state.palette_open);
        assert_eq!(state.palette_selected, 0);

        // Palette selection is ignored while closed.
        let (state, _) = update(state, UiEvent::PaletteSelect(5));
        assert_eq!(state.palette_selected, 0);

        let (state, _) = update(state, UiEvent::EnterInput);
        assert_eq!(state.mode, Mode::Insert);
        assert_eq!(state.panel, Panel::Composer);
        let (state, _) = update(state, UiEvent::OpenPalette);
        assert!(!state.palette_open);
        let (state, _) = update(state, UiEvent::ExitInput);
        assert_eq!(state.mode, Mode::Normal);
    }

    #[test]
    fn normal_navigation_moves_plex_and_transcript() {
        let (mut state, _) = update(
            CoreState::default(),
            UiEvent::Server(ServerMsg::Graph(navigation_graph())),
        );
        assert_eq!(state.active, Some(ThoughtId(4)));
        state.items = navigation_items(4);
        state.transcript_selected = None;

        // Focusing the transcript selects the last item when there is one.
        let (state_after_focus, _) = update(state, UiEvent::FocusPanel(Panel::Transcript));
        assert_eq!(state_after_focus.panel, Panel::Transcript);
        assert_eq!(state_after_focus.transcript_selected, Some(3));
        assert_eq!(state_after_focus.active, Some(ThoughtId(4)));

        let mut state = state_after_focus;
        for (direction, expected) in [
            (Direction::Up, 2),
            (Direction::Up, 1),
            (Direction::Left, 0),
            (Direction::Up, 0),
            (Direction::Down, 1),
            (Direction::Right, 2),
            (Direction::Down, 3),
            (Direction::Down, 3),
        ] {
            let (next, _) = update(state, UiEvent::Navigate(direction));
            assert_eq!(
                next.transcript_selected,
                Some(expected),
                "{direction:?} should land on {expected}"
            );
            assert_eq!(next.active, Some(ThoughtId(4)));
            state = next;
        }

        let (state, _) = update(state, UiEvent::FocusPanel(Panel::Plex));
        assert_eq!(state.panel, Panel::Plex);
        assert_eq!(state.transcript_selected, Some(3));

        let (state, _) = update(state, UiEvent::Navigate(Direction::Down));
        assert_eq!(state.active, Some(ThoughtId(6)));
        let (state, _) = update(state, UiEvent::Navigate(Direction::Up));
        assert_eq!(state.active, Some(ThoughtId(4)));
        let (state, _) = update(state, UiEvent::Navigate(Direction::Left));
        assert_eq!(state.active, Some(ThoughtId(5)));

        let mut state = state;
        state.active = Some(ThoughtId(4));
        let (state, _) = update(state, UiEvent::Navigate(Direction::Right));
        assert_eq!(state.active, Some(ThoughtId(5)));

        // Composer navigation is a no-op.
        let (mut state, _) = update(state, UiEvent::FocusPanel(Panel::Composer));
        assert_eq!(state.panel, Panel::Composer);
        for direction in [
            Direction::Left,
            Direction::Down,
            Direction::Up,
            Direction::Right,
        ] {
            let (next, _) = update(state, UiEvent::Navigate(direction));
            assert_eq!(next.active, Some(ThoughtId(5)));
            assert_eq!(next.transcript_selected, Some(3));
            state = next;
        }

        // Navigation is ignored in Insert mode, even after focusing another panel.
        let (state, _) = update(state, UiEvent::EnterInput);
        let (state, _) = update(state, UiEvent::FocusPanel(Panel::Plex));
        assert_eq!(state.mode, Mode::Insert);
        assert_eq!(state.panel, Panel::Plex);
        let (state, _) = update(state, UiEvent::Navigate(Direction::Up));
        assert_eq!(state.active, Some(ThoughtId(5)));
        let (state, _) = update(state, UiEvent::FocusPanel(Panel::Transcript));
        let (state, _) = update(state, UiEvent::Navigate(Direction::Up));
        assert_eq!(state.transcript_selected, Some(3));
    }

    #[test]
    fn clear_composer_clears_voice_clips_and_draft() {
        let (state, _) = update(CoreState::default(), UiEvent::EnterInput);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::MicState(MicState::Recording)),
        );
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::VoiceClip {
                duration_ms: 1200,
                waveform: vec![0.1, 0.3],
            }),
        );
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::VoicePreview {
                duration_ms: 250,
                waveform: vec![0.4, 0.2],
            }),
        );
        assert_eq!(state.voice_clips.len(), 1);
        assert!(state.voice_preview.is_some());

        let (state, effects) = update(state, UiEvent::ClearComposer);
        assert_eq!(effects, vec![Effect::ClearDraft]);
        assert!(state.voice_clips.is_empty());
        assert_eq!(state.voice_preview, None);
        assert_eq!(state.mode, Mode::Insert);
        assert_eq!(state.panel, Panel::Composer);
    }

    fn with_assistant(text: &str) -> CoreState {
        let mut state = CoreState::default();
        state.items.push(Item::Message(Message {
            id: "assistant-1".into(),
            role: Role::Assistant,
            text: text.into(),
            streaming: false,
        }));
        state
    }

    #[test]
    fn toggle_speech_without_assistant_text_notices_and_stays_idle() {
        let mut user_only = CoreState::default();
        user_only.items.push(Item::Message(Message {
            id: "user-1".into(),
            role: Role::User,
            text: "hello".into(),
            streaming: false,
        }));

        for state in [CoreState::default(), user_only] {
            let before = state.items.len();
            let (next, effects) = update(state, UiEvent::ToggleSpeech);
            assert!(effects.is_empty());
            assert_eq!(next.speech, SpeechState::Idle);
            assert_eq!(next.speech_seq, 0);
            assert_eq!(next.items.len(), before + 1);
            assert!(matches!(
                next.items.last(),
                Some(Item::Notice { text, error: false }) if text == speech::NOTHING_TO_READ
            ));
        }
    }

    #[test]
    fn toggle_speech_does_not_fall_back_when_latest_assistant_is_code_only() {
        let mut state = CoreState::default();
        state.items.push(Item::Message(Message {
            id: "assistant-old".into(),
            role: Role::Assistant,
            text: "Older reply".into(),
            streaming: false,
        }));
        state.items.push(Item::Message(Message {
            id: "assistant-code".into(),
            role: Role::Assistant,
            text: "```\nonly code\n```".into(),
            streaming: false,
        }));

        let before = state.items.len();
        let (next, effects) = update(state, UiEvent::ToggleSpeech);
        assert!(effects.is_empty());
        assert_eq!(next.speech, SpeechState::Idle);
        assert_eq!(next.speech_seq, 0);
        assert_eq!(next.items.len(), before + 1);
        assert!(matches!(
            next.items.last(),
            Some(Item::Notice { text, error: false }) if text == speech::NOTHING_TO_READ
        ));
    }

    #[test]
    fn toggle_speech_with_assistant_starts_preparing_and_emits_speak() {
        let (state, effects) = update(
            with_assistant("# Hello\n\n**world**"),
            UiEvent::ToggleSpeech,
        );
        assert_eq!(state.speech, SpeechState::Preparing);
        assert_eq!(state.speech_seq, 1);
        assert_eq!(
            effects,
            vec![Effect::Speak {
                text: "Hello world".into(),
                generation: 1,
            }]
        );
    }

    #[test]
    fn speech_state_messages_apply_only_to_current_generation() {
        let (state, _) = update(with_assistant("Hello"), UiEvent::ToggleSpeech);
        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 1,
                state: SpeechState::Speaking,
            }),
        );
        assert!(effects.is_empty());
        assert_eq!(state.speech, SpeechState::Speaking);

        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 2,
                state: SpeechState::Idle,
            }),
        );
        assert_eq!(state.speech, SpeechState::Speaking);

        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 1,
                state: SpeechState::Idle,
            }),
        );
        assert_eq!(state.speech, SpeechState::Idle);
    }

    #[test]
    fn stop_while_speaking_is_idle_and_ignores_stale_updates() {
        let (state, _) = update(with_assistant("Hello"), UiEvent::ToggleSpeech);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 1,
                state: SpeechState::Speaking,
            }),
        );

        let (state, effects) = update(state, UiEvent::ToggleSpeech);
        assert_eq!(state.speech, SpeechState::Idle);
        assert_eq!(state.speech_seq, 2);
        assert_eq!(effects, vec![Effect::StopSpeech]);

        // A late backend update from the cancelled generation is ignored.
        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 1,
                state: SpeechState::Speaking,
            }),
        );
        assert!(effects.is_empty());
        assert_eq!(state.speech, SpeechState::Idle);
        assert_eq!(state.items.len(), 1);

        // A stale error is ignored as well (no notice, still idle).
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechError {
                generation: 1,
                message: "stale".into(),
            }),
        );
        assert_eq!(state.speech, SpeechState::Idle);
        assert_eq!(state.items.len(), 1);

        // Toggling again starts a fresh generation and accepts its updates.
        let (state, effects) = update(state, UiEvent::ToggleSpeech);
        assert_eq!(state.speech, SpeechState::Preparing);
        assert_eq!(state.speech_seq, 3);
        assert_eq!(
            effects,
            vec![Effect::Speak {
                text: "Hello".into(),
                generation: 3,
            }]
        );
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 1,
                state: SpeechState::Speaking,
            }),
        );
        assert_eq!(state.speech, SpeechState::Preparing);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 3,
                state: SpeechState::Speaking,
            }),
        );
        assert_eq!(state.speech, SpeechState::Speaking);
    }

    #[test]
    fn stop_while_preparing_also_returns_to_idle() {
        let (state, _) = update(with_assistant("Hello"), UiEvent::ToggleSpeech);
        assert_eq!(state.speech, SpeechState::Preparing);
        let (state, effects) = update(state, UiEvent::ToggleSpeech);
        assert_eq!(state.speech, SpeechState::Idle);
        assert_eq!(state.speech_seq, 2);
        assert_eq!(effects, vec![Effect::StopSpeech]);
    }

    #[test]
    fn speech_error_returns_idle_with_error_notice_only_for_current_generation() {
        let (state, _) = update(with_assistant("Hello"), UiEvent::ToggleSpeech);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 1,
                state: SpeechState::Speaking,
            }),
        );

        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechError {
                generation: 2,
                message: "late failure".into(),
            }),
        );
        assert!(effects.is_empty());
        assert_eq!(state.speech, SpeechState::Speaking);
        assert_eq!(state.items.len(), 1);

        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechError {
                generation: 1,
                message: "Hippocompass speech failed (502): boom".into(),
            }),
        );
        assert!(effects.is_empty());
        assert_eq!(state.speech, SpeechState::Idle);
        assert_eq!(state.items.len(), 2);
        assert!(matches!(
            state.items.last(),
            Some(Item::Notice { text, error: true })
                if text == "Hippocompass speech failed (502): boom"
        ));
    }

    fn voice_option(
        id: &str,
        name: &str,
        language_label: &str,
        gender: &str,
        label: &str,
    ) -> VoiceOption {
        VoiceOption {
            id: id.into(),
            name: name.into(),
            language: "xx".into(),
            language_label: language_label.into(),
            gender: gender.into(),
            label: label.into(),
        }
    }

    fn voice_catalog() -> VoiceCatalog {
        VoiceCatalog {
            default_voice: "bf_emma".into(),
            preview_version: "pv1".into(),
            voices: vec![
                voice_option(
                    "bf_emma",
                    "Emma",
                    "British English",
                    "Female",
                    "British female · Emma",
                ),
                voice_option(
                    "bf_alice",
                    "Alice",
                    "British English",
                    "Female",
                    "British female · Alice",
                ),
                voice_option(
                    "jf_alpha",
                    "Alpha",
                    "Japanese",
                    "Female",
                    "Japanese female · Alpha",
                ),
                voice_option(
                    "jf_aya",
                    "Aya",
                    "Japanese",
                    "Female",
                    "Japanese female · Aya",
                ),
            ],
        }
    }

    fn catalog_msg(generation: u64) -> UiEvent {
        UiEvent::Server(ServerMsg::VoiceCatalog {
            generation,
            catalog: voice_catalog(),
        })
    }

    fn catalog_msg_with(generation: u64, catalog: VoiceCatalog) -> UiEvent {
        UiEvent::Server(ServerMsg::VoiceCatalog {
            generation,
            catalog,
        })
    }

    fn load_error_msg(generation: u64, message: &str) -> UiEvent {
        UiEvent::Server(ServerMsg::VoiceLoadError {
            generation,
            message: message.to_owned(),
        })
    }

    fn open_picker_with_catalog() -> CoreState {
        let (state, _) = update(CoreState::default(), UiEvent::OpenVoicePicker);
        let (state, _) = update(state, catalog_msg(1));
        state
    }

    #[test]
    fn open_voice_picker_stops_speech_and_starts_loading() {
        let (speaking, _) = update(with_assistant("Hello"), UiEvent::ToggleSpeech);
        assert_eq!(speaking.speech, SpeechState::Preparing);

        let (state, effects) = update(speaking, UiEvent::OpenVoicePicker);
        assert_eq!(
            effects,
            vec![
                Effect::StopSpeech,
                Effect::StopPreview,
                Effect::FetchVoices { generation: 1 }
            ]
        );
        assert_eq!(state.voice.fetch_generation, 1);
        assert_eq!(state.speech, SpeechState::Idle);
        assert_eq!(state.speech_seq, 2);
        assert!(state.voice.picker_open);
        assert!(state.voice.loading);
        assert_eq!(state.voice.load_error, None);
        assert_eq!(state.voice.preview_error, None);
        assert_eq!(state.voice.picker_error, None);
        assert_eq!(state.voice.picker_selected, 0);
        assert_eq!(state.voice.catalog, None);
        assert!(state.items.len() == 1, "opening must not append notices");

        // Opening again while open is a no-op.
        let (again, effects) = update(state.clone(), UiEvent::OpenVoicePicker);
        assert!(effects.is_empty());
        assert!(again.voice.picker_open);
        assert_eq!(again.voice.loading, state.voice.loading);
        assert_eq!(again.voice.picker_selected, state.voice.picker_selected);
        assert_eq!(again.speech_seq, state.speech_seq);
        assert_eq!(again.items, state.items);

        // Palette blocks the picker, and the picker blocks the palette.
        let (palette, _) = update(CoreState::default(), UiEvent::OpenPalette);
        assert!(palette.palette_open);
        let (state, effects) = update(palette, UiEvent::OpenVoicePicker);
        assert!(effects.is_empty());
        assert!(!state.voice.picker_open);

        let (state, effects) = update(open_picker_with_catalog(), UiEvent::OpenPalette);
        assert!(effects.is_empty());
        assert!(!state.palette_open);
        assert!(state.voice.picker_open);
    }

    #[test]
    fn catalog_anchors_selection_to_configured_then_default() {
        let (state, _) = update(
            CoreState::default(),
            UiEvent::VoiceConfigLoaded(Some("jf_alpha".into())),
        );
        let (state, effects) = update(state, UiEvent::OpenVoicePicker);
        assert_eq!(effects[2], Effect::FetchVoices { generation: 1 });
        assert_eq!(state.voice.picker_selected, 0);
        let (state, effects) = update(state, catalog_msg(1));
        assert!(effects.is_empty());
        assert!(!state.voice.loading);
        assert_eq!(state.voice.load_error, None);
        assert_eq!(state.voice.picker_selected, 2, "anchored to jf_alpha");
        assert_eq!(state.voice.effective_voice(), "jf_alpha");

        // Unknown configured voice anchors to the catalog default.
        let (state, _) = update(
            CoreState::default(),
            UiEvent::VoiceConfigLoaded(Some("zz_unknown".into())),
        );
        let (state, _) = update(state, UiEvent::OpenVoicePicker);
        let (state, _) = update(state, catalog_msg(1));
        assert_eq!(state.voice.picker_selected, 0);
        assert_eq!(state.voice.effective_voice(), "bf_emma");
    }

    #[test]
    fn catalog_arrival_preserves_earlier_user_selection_and_clamps() {
        let (state, _) = update(CoreState::default(), UiEvent::OpenVoicePicker);
        let (state, effects) = update(state, UiEvent::VoicePickerSelect(2));
        assert_eq!(effects, vec![Effect::StopPreview]);
        let (state, _) = update(state, catalog_msg(1));
        assert_eq!(state.voice.picker_selected, 2, "user selection respected");

        // Out-of-range selection clamps when a shorter catalog arrives.
        let (state, _) = update(state, UiEvent::VoicePickerSelect(99));
        let (state, _) = update(state, catalog_msg(1));
        assert_eq!(state.voice.picker_selected, 3);

        // Empty catalog clamps to 0.
        let (state, _) = update(
            state,
            catalog_msg_with(
                1,
                VoiceCatalog {
                    default_voice: "bf_emma".into(),
                    preview_version: "pv1".into(),
                    voices: vec![],
                },
            ),
        );
        assert_eq!(state.voice.picker_selected, 0);
    }

    #[test]
    fn cached_catalog_renders_while_refreshing_and_anchors_on_open() {
        let mut state = CoreState::default();
        state.voice.configured = Some("jf_aya".into());
        state.voice.catalog = Some(voice_catalog());
        let (state, effects) = update(state, UiEvent::OpenVoicePicker);
        assert_eq!(
            effects,
            vec![
                Effect::StopSpeech,
                Effect::StopPreview,
                Effect::FetchVoices { generation: 1 }
            ]
        );
        assert!(state.voice.loading);
        assert!(state.voice.catalog.is_some());
        assert_eq!(state.voice.picker_selected, 3, "anchored immediately");

        // Refresh arrival keeps the selection and clears loading.
        let (state, _) = update(state, catalog_msg(1));
        assert!(!state.voice.loading);
        assert_eq!(state.voice.picker_selected, 3);
    }

    #[test]
    fn preview_generations_select_query_and_stale_errors() {
        let state = open_picker_with_catalog();
        let (state, effects) = update(state, UiEvent::PreviewVoice("bf_emma".into()));
        let generation_1 = match &effects[..] {
            [Effect::PreviewVoice { voice, generation }] => {
                assert_eq!(voice, "bf_emma");
                *generation
            }
            other => panic!("unexpected effects: {other:?}"),
        };
        assert_eq!(state.voice.preview_error, None);

        // A second preview request replaces the first with a new generation.
        let (state, effects) = update(state, UiEvent::PreviewVoice("jf_alpha".into()));
        let generation_2 = match &effects[..] {
            [Effect::PreviewVoice { voice, generation }] => {
                assert_eq!(voice, "jf_alpha");
                *generation
            }
            other => panic!("unexpected effects: {other:?}"),
        };
        assert!(generation_2 > generation_1);

        // Stale preview error is ignored; current generation sets inline error.
        let (state, effects) = update(
            state,
            UiEvent::Server(ServerMsg::PreviewError {
                generation: generation_1,
                message: "stale".into(),
            }),
        );
        assert!(effects.is_empty());
        assert_eq!(state.voice.preview_error, None);
        let (state, _) = update(
            state.clone(),
            UiEvent::Server(ServerMsg::PreviewError {
                generation: generation_2,
                message: "Preview failed".into(),
            }),
        );
        assert_eq!(state.voice.preview_error.as_deref(), Some("Preview failed"));

        // Selecting a row clears the preview error and stops preview.
        let (state, effects) = update(state, UiEvent::VoicePickerSelect(1));
        assert_eq!(effects, vec![Effect::StopPreview]);
        assert_eq!(state.voice.picker_selected, 1);
        assert_eq!(state.voice.preview_error, None);
        // Late error from generation_2 is now stale.
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::PreviewError {
                generation: generation_2,
                message: "late".into(),
            }),
        );
        assert_eq!(state.voice.preview_error, None);

        // Query change resets selection to 0, clears errors, stops preview.
        let mut state = state;
        state.voice.preview_error = Some("old".into());
        state.voice.picker_selected = 2;
        let (state, effects) = update(state, UiEvent::VoicePickerQueryChanged);
        assert_eq!(effects, vec![Effect::StopPreview]);
        assert_eq!(state.voice.picker_selected, 0);
        assert_eq!(state.voice.preview_error, None);

        // StopPreview clears the error and bumps the generation.
        let (state, effects) = update(state, UiEvent::PreviewVoice("bf_emma".into()));
        let generation_3 = match &effects[..] {
            [Effect::PreviewVoice { generation, .. }] => *generation,
            other => panic!("unexpected effects: {other:?}"),
        };
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::PreviewError {
                generation: generation_3,
                message: "boom".into(),
            }),
        );
        assert!(state.voice.preview_error.is_some());
        let (state, effects) = update(state, UiEvent::StopPreview);
        assert_eq!(effects, vec![Effect::StopPreview]);
        assert_eq!(state.voice.preview_error, None);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::PreviewError {
                generation: generation_3,
                message: "stale".into(),
            }),
        );
        assert_eq!(state.voice.preview_error, None);

        // Preview requests are ignored while the picker is closed or blank.
        let (_, effects) = update(
            CoreState::default(),
            UiEvent::PreviewVoice("bf_emma".into()),
        );
        assert!(effects.is_empty());
        let (_, effects) = update(
            open_picker_with_catalog(),
            UiEvent::PreviewVoice("  ".into()),
        );
        assert!(effects.is_empty());
    }

    #[test]
    fn preview_error_requires_open_picker_and_clears_on_close() {
        let state = open_picker_with_catalog();
        let (state, effects) = update(state, UiEvent::PreviewVoice("bf_emma".into()));
        let generation = match &effects[..] {
            [Effect::PreviewVoice { generation, .. }] => *generation,
            other => panic!("unexpected effects: {other:?}"),
        };
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::PreviewError {
                generation,
                message: "Preview unavailable".into(),
            }),
        );
        assert!(state.voice.preview_error.is_some());
        let (state, effects) = update(state, UiEvent::CloseVoicePicker);
        assert_eq!(effects, vec![Effect::StopPreview]);
        assert!(!state.voice.picker_open);
        assert_eq!(state.voice.preview_error, None);
        assert_eq!(state.voice.picker_error, None);

        // Error arriving after close is ignored.
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::PreviewError {
                generation,
                message: "late".into(),
            }),
        );
        assert_eq!(state.voice.preview_error, None);
        // Closing again is a no-op.
        let (state, effects) = update(state, UiEvent::CloseVoicePicker);
        assert!(effects.is_empty());
        assert!(!state.voice.picker_open);
    }

    #[test]
    fn choose_voice_updates_config_closes_picker_and_stops_preview() {
        let mut state = open_picker_with_catalog();
        state.voice.preview_error = Some("err".into());
        state.voice.picker_error = Some("save failed".into());
        let before_items = state.items.clone();
        let (state, effects) = update(state, UiEvent::VoiceChosen("jf_alpha".into()));
        assert_eq!(effects, vec![Effect::StopPreview]);
        assert_eq!(state.voice.configured.as_deref(), Some("jf_alpha"));
        assert!(!state.voice.picker_open);
        assert_eq!(state.voice.preview_error, None);
        assert_eq!(state.voice.picker_error, None);
        assert_eq!(state.voice.effective_voice(), "jf_alpha");
        assert_eq!(state.voice.current_label(), "Japanese female · Alpha");
        assert_eq!(state.items, before_items);

        // A catalog is kept for the next open.
        assert!(state.voice.catalog.is_some());

        // Reopening re-anchors to the newly configured voice.
        let (state, _) = update(state, UiEvent::OpenVoicePicker);
        assert_eq!(state.voice.picker_selected, 2);
        // Invalid chosen ids fall back to default rather than poisoning config.
        let (state, _) = update(state, UiEvent::VoiceChosen("Not A Voice!".into()));
        assert_eq!(state.voice.configured, None);
        assert_eq!(state.voice.effective_voice(), "bf_emma");
    }

    #[test]
    fn save_failure_keeps_modal_open_and_old_config_intact() {
        let (state, _) = update(
            CoreState::default(),
            UiEvent::VoiceConfigLoaded(Some("bf_emma".into())),
        );
        let (state, _) = update(state, UiEvent::OpenVoicePicker);
        let (state, effects) = update(
            state,
            UiEvent::VoiceSaveFailed("Could not save voice: permission denied".into()),
        );
        assert!(effects.is_empty());
        assert!(state.voice.picker_open);
        assert_eq!(
            state.voice.picker_error.as_deref(),
            Some("Could not save voice: permission denied")
        );
        assert_eq!(state.voice.configured.as_deref(), Some("bf_emma"));
        assert_eq!(state.items.len(), 0, "save errors never hit the transcript");

        // Next save failure replaces the inline message; choosing clears it.
        let (state, _) = update(
            state,
            UiEvent::VoiceSaveFailed("Could not save voice: disk full".into()),
        );
        assert_eq!(
            state.voice.picker_error.as_deref(),
            Some("Could not save voice: disk full")
        );
        let (state, _) = update(state, UiEvent::VoiceChosen("jf_alpha".into()));
        assert_eq!(state.voice.picker_error, None);
        assert_eq!(state.voice.configured.as_deref(), Some("jf_alpha"));
    }

    #[test]
    fn load_errors_keep_cached_catalog_and_retry_reloads() {
        let (state, _) = update(CoreState::default(), UiEvent::OpenVoicePicker);
        assert!(state.voice.loading);
        let (state, _) = update(state, load_error_msg(1, "server unreachable"));
        assert!(!state.voice.loading);
        assert_eq!(
            state.voice.load_error.as_deref(),
            Some("server unreachable")
        );
        assert!(state.voice.catalog.is_none());
        assert!(state.items.is_empty());

        // Enter/reopen retry: RetryVoices clears the error and re-fetches
        // with a fresh fetch generation.
        let (state, effects) = update(state, UiEvent::RetryVoices);
        assert_eq!(effects, vec![Effect::FetchVoices { generation: 2 }]);
        assert!(state.voice.loading);
        assert_eq!(state.voice.load_error, None);
        let (state, effects) = update(state, catalog_msg(2));
        assert!(effects.is_empty());
        assert!(!state.voice.loading);
        assert_eq!(state.voice.load_error, None);

        // Cached refresh failure: catalog stays, inline error is set.
        let (state, _) = update(state, UiEvent::CloseVoicePicker);
        let (state, _) = update(state, UiEvent::OpenVoicePicker);
        assert_eq!(state.voice.fetch_generation, 3);
        assert!(state.voice.loading);
        assert!(state.voice.catalog.is_some());
        let (state, _) = update(state, load_error_msg(3, "refresh failed"));
        assert!(!state.voice.loading);
        assert_eq!(state.voice.load_error.as_deref(), Some("refresh failed"));
        assert_eq!(state.voice.voices().len(), 4);
        assert_eq!(state.voice.preview_error, None);

        // Successful refresh clears the subtle error.
        let (state, _) = update(state, catalog_msg(3));
        assert_eq!(state.voice.load_error, None);
        assert!(!state.voice.loading);

        // RetryVoices is ignored while the picker is closed.
        let (closed, _) = update(CoreState::default(), UiEvent::RetryVoices);
        assert!(!closed.voice.loading);
        assert!(update(closed, UiEvent::RetryVoices).1.is_empty());
    }

    #[test]
    fn voice_config_loaded_normalizes_and_updates_effective_voice() {
        let (state, _) = update(
            CoreState::default(),
            UiEvent::VoiceConfigLoaded(Some("  jf_alpha  ".into())),
        );
        assert_eq!(state.voice.configured.as_deref(), Some("jf_alpha"));
        assert_eq!(state.voice.effective_voice(), "jf_alpha");
        assert_eq!(state.voice.current_label(), "jf_alpha");

        let (state, _) = update(
            CoreState::default(),
            UiEvent::VoiceConfigLoaded(Some("Not A Voice!".into())),
        );
        assert_eq!(state.voice.configured, None);
        assert_eq!(state.voice.effective_voice(), "bf_emma");

        let (state, _) = update(
            CoreState::default(),
            UiEvent::VoiceConfigLoaded(Some("   ".into())),
        );
        assert_eq!(state.voice.configured, None);
        assert_eq!(state.voice.effective_voice(), DEFAULT_SPEECH_VOICE);

        // Catalog loaded: configured voice resolves through catalog, label
        // comes from the catalog option, and unknown configured falls back to
        // the catalog default.
        let mut state = CoreState::default();
        state.voice.configured = Some("jf_aya".into());
        state.voice.catalog = Some(voice_catalog());
        assert_eq!(state.voice.effective_voice(), "jf_aya");
        assert_eq!(state.voice.current_label(), "Japanese female · Aya");
        state.voice.configured = Some("zz_unknown".into());
        assert_eq!(state.voice.effective_voice(), "bf_emma");
        assert_eq!(state.voice.current_label(), "British female · Emma");
        assert_eq!(state.voice.voices().len(), 4);

        // Hand edits apply live via VoiceConfigLoaded (re-read before open).
        let (state, _) = update(state, UiEvent::VoiceConfigLoaded(Some("bf_alice".into())));
        assert_eq!(state.voice.effective_voice(), "bf_alice");
        assert_eq!(state.voice.current_label(), "British female · Alice");
    }

    #[test]
    fn voice_picker_blocks_modal_shortcuts_and_speech_toggle() {
        let mut state = open_picker_with_catalog();
        state.graph = navigation_graph();
        state.active = Some(ThoughtId(4));
        state.items = vec![Item::Message(Message {
            id: "assistant-1".into(),
            role: Role::Assistant,
            text: "Hello".into(),
            streaming: false,
        })];
        let before = state.clone();

        let (state, effects) = update(state, UiEvent::EnterInput);
        assert!(effects.is_empty());
        assert_eq!(state.mode, before.mode);
        assert_eq!(state.panel, before.panel);

        let (state, effects) = update(state, UiEvent::FocusPanel(Panel::Transcript));
        assert!(effects.is_empty());
        assert_eq!(state.panel, Panel::Plex);
        assert_eq!(state.transcript_selected, None);

        let (state, effects) = update(state, UiEvent::Navigate(Direction::Down));
        assert!(effects.is_empty());
        assert_eq!(state.active, Some(ThoughtId(4)));

        let (state, effects) = update(state, UiEvent::OpenPalette);
        assert!(effects.is_empty());
        assert!(!state.palette_open);

        // ToggleSpeech is ignored while the picker is open (no notice, no
        // effect, speech stays idle).
        let (state, effects) = update(state, UiEvent::ToggleSpeech);
        assert!(effects.is_empty());
        assert_eq!(state.speech, SpeechState::Idle);
        assert_eq!(state.items.len(), 1);

        // Closing restores normal input handling.
        let (state, _) = update(state, UiEvent::CloseVoicePicker);
        let (state, _) = update(state, UiEvent::EnterInput);
        assert_eq!(state.mode, Mode::Insert);
        assert_eq!(state.panel, Panel::Composer);
    }

    #[test]
    fn opening_picker_cancels_active_speech_and_ignores_late_updates() {
        let (state, _) = update(with_assistant("Hello"), UiEvent::ToggleSpeech);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 1,
                state: SpeechState::Speaking,
            }),
        );
        let (state, effects) = update(state, UiEvent::OpenVoicePicker);
        assert_eq!(state.speech, SpeechState::Idle);
        assert_eq!(state.speech_seq, 2);
        assert!(effects.contains(&Effect::StopSpeech));

        // Late state/error from the cancelled read-aloud are ignored.
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechState {
                generation: 1,
                state: SpeechState::Speaking,
            }),
        );
        assert_eq!(state.speech, SpeechState::Idle);
        let (state, _) = update(
            state,
            UiEvent::Server(ServerMsg::SpeechError {
                generation: 1,
                message: "late speech error".into(),
            }),
        );
        assert_eq!(state.speech, SpeechState::Idle);
        assert_eq!(state.items.len(), 1);
    }

    #[test]
    fn stale_catalog_and_load_error_responses_are_ignored() {
        // Configured voice anchors when the fresh catalog finally arrives.
        let (state, _) = update(
            CoreState::default(),
            UiEvent::VoiceConfigLoaded(Some("jf_alpha".into())),
        );
        let (state, effects) = update(state, UiEvent::OpenVoicePicker);
        assert_eq!(effects[2], Effect::FetchVoices { generation: 1 });
        assert_eq!(state.voice.fetch_generation, 1);

        // Retry bumps the generation while the first fetch is still in flight.
        let (state, effects) = update(state, UiEvent::RetryVoices);
        assert_eq!(effects, vec![Effect::FetchVoices { generation: 2 }]);
        assert_eq!(state.voice.fetch_generation, 2);
        assert!(state.voice.loading);

        // Stale success from gen 1 is ignored: no catalog, still loading,
        // selection stays at 0 (not anchored).
        let (state, effects) = update(state, catalog_msg(1));
        assert!(effects.is_empty());
        assert!(state.voice.catalog.is_none());
        assert!(state.voice.loading);
        assert_eq!(state.voice.picker_selected, 0);

        // Stale failure from gen 1 is ignored as well.
        let (state, _) = update(state, load_error_msg(1, "stale failure"));
        assert!(state.voice.loading);
        assert_eq!(state.voice.load_error, None);
        assert!(state.voice.catalog.is_none());

        // Fresh success (gen 2) applies and anchors to the configured voice.
        let (state, _) = update(state, catalog_msg(2));
        assert!(!state.voice.loading);
        assert_eq!(
            state.voice.catalog.as_ref().map(|c| c.voices.len()),
            Some(4)
        );
        assert_eq!(state.voice.load_error, None);
        assert_eq!(state.voice.picker_selected, 2, "anchored to jf_alpha");

        // Reopening with a cached catalog renders it while refreshing under a
        // new generation (gen 3).
        let (state, _) = update(state, UiEvent::CloseVoicePicker);
        let (state, effects) = update(state, UiEvent::OpenVoicePicker);
        assert_eq!(
            effects,
            vec![
                Effect::StopSpeech,
                Effect::StopPreview,
                Effect::FetchVoices { generation: 3 }
            ]
        );
        assert!(state.voice.loading);
        assert_eq!(state.voice.picker_selected, 2);
        let mut state = state;
        state.voice.preview_error = Some("preview failed".into());

        // A stale success (gen 2, older preview_version) must NOT replace the
        // cached catalog, selection, loading flag, or preview error.
        let stale_catalog = VoiceCatalog {
            default_voice: "jf_aya".into(),
            preview_version: "pv-old".into(),
            voices: vec![voice_option(
                "bf_emma",
                "Emma",
                "British English",
                "Female",
                "British female · Emma",
            )],
        };
        let (state, _) = update(state, catalog_msg_with(2, stale_catalog));
        assert!(state.voice.loading, "stale success must not stop loading");
        assert_eq!(state.voice.catalog.as_ref().unwrap().preview_version, "pv1");
        assert_eq!(state.voice.catalog.as_ref().unwrap().voices.len(), 4);
        assert_eq!(state.voice.picker_selected, 2);
        assert_eq!(state.voice.preview_error.as_deref(), Some("preview failed"));

        // Stale failure (gen 2) must not set a false refresh error.
        let (state, _) = update(state, load_error_msg(2, "stale refresh failure"));
        assert!(state.voice.loading);
        assert_eq!(state.voice.load_error, None);
        assert!(state.voice.catalog.is_some());

        // Fresh failure (gen 3) applies to the cached catalog subtly.
        let (state, _) = update(state, load_error_msg(3, "refresh failed"));
        assert!(!state.voice.loading);
        assert_eq!(state.voice.load_error.as_deref(), Some("refresh failed"));
        assert_eq!(state.voice.voices().len(), 4);
        assert_eq!(state.voice.preview_error.as_deref(), Some("preview failed"));

        // Retry (gen 4) clears the error; stale gen 3 responses are ignored.
        let (state, effects) = update(state, UiEvent::RetryVoices);
        assert_eq!(effects, vec![Effect::FetchVoices { generation: 4 }]);
        assert!(state.voice.loading);
        assert_eq!(state.voice.load_error, None);
        let (state, _) = update(state, load_error_msg(3, "late gen 3 failure"));
        assert!(state.voice.loading);
        assert_eq!(state.voice.load_error, None);
        let (state, _) = update(state, catalog_msg(3));
        assert!(state.voice.loading, "gen 3 catalog is stale after retry");
        assert_eq!(state.voice.catalog.as_ref().unwrap().preview_version, "pv1");

        // Fresh gen 4 success replaces the catalog with the newer version.
        let new_catalog = VoiceCatalog {
            default_voice: "bf_emma".into(),
            preview_version: "pv2".into(),
            voices: vec![],
        };
        let (state, _) = update(state, catalog_msg_with(4, new_catalog));
        assert!(!state.voice.loading);
        assert_eq!(state.voice.load_error, None);
        assert_eq!(state.voice.catalog.as_ref().unwrap().preview_version, "pv2");
        assert!(state.voice.catalog.as_ref().unwrap().voices.is_empty());
        assert_eq!(state.voice.picker_selected, 0, "clamped to empty catalog");
    }
}
