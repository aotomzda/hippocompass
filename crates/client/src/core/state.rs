//! Pure UI state and reducer.
//!
//! `update(CoreState, UiEvent) -> (CoreState, Vec<Effect>)` is deterministic and
//! side-effect free. The imperative shell executes returned effects (network
//! commands, draft edits) and feeds server messages back in as events.

use hippocompass_core::{
    ChatEvent, ChatHistoryMessage, GraphResponse, ThoughtId, choose_initial_focus,
};

use crate::core::update::{self, UpdateAction, UpdatePhase, UpdateProblem, UpdateState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicState {
    Idle,
    Recording,
    Transcribing,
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
    Transcript(String),
    MicError(String),
    Update(UpdateState),
    UpdateError(String),
}

/// Side effects requested by the pure core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    SendChat(String),
    Undo { kind: String, id: i64 },
    ToggleMic,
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
    UndoClicked { kind: String, id: i64 },
    MicClicked,
    FocusThought(ThoughtId),
    UpdateChipClicked,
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
    pub busy: bool,
    pub local_seq: u64,
    pub update: UpdateState,
    pub manual_check_pending: bool,
    /// Manual update failures stay as a compact top-bar retry state instead of
    /// being appended to the conversation transcript.
    pub update_problem: UpdateProblem,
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
            busy: false,
            local_seq: 0,
            update: UpdateState::default(),
            manual_check_pending: false,
            update_problem: UpdateProblem::None,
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
            effects.push(Effect::SendChat(text));
            effects.push(Effect::ClearDraft);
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
        ServerMsg::MicState(mic) => state.mic = mic,
        ServerMsg::Transcript(text) => {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                effects.push(Effect::AppendDraft(trimmed.to_owned()));
            }
        }
        ServerMsg::MicError(message) => {
            state.mic = MicState::Idle;
            state.items.push(Item::Notice {
                text: message,
                error: true,
            });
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
}
