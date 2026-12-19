//! Pure modal keymap for the client: Normal/Insert modes, panel focus, and
//! Vim-style Plex/transcript navigation.
//!
//! The shell translates Rune key events into `KeyInput` and executes the
//! returned `NormalAction`s. No I/O, clocks, threads, Rune types, or external
//! crates live here.

use hippocompass_core::graph::{Relation, neighbors};
use hippocompass_core::{GraphResponse, ThoughtId, choose_initial_focus};

use crate::core::state::Item;

/// Editing mode. Normal is the default; typing in the composer uses Insert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
        }
    }
}

/// Focused panel in the client layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Plex,
    Transcript,
    Composer,
}

impl Panel {
    pub fn label(self) -> &'static str {
        match self {
            Panel::Plex => "PLEX",
            Panel::Transcript => "TRANSCRIPT",
            Panel::Composer => "COMPOSER",
        }
    }
}

/// Spatial movement direction for Plex and transcript navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

/// Normalized key event handed to the pure keymap by the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInput {
    Escape,
    Enter,
    Up,
    Down,
    Left,
    Right,
    Space,
    Char(char),
    Ctrl(char),
    Other,
}

/// Decision produced for a key press in Normal mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NormalAction {
    None,
    Escape,
    EnterInput,
    OpenPalette,
    BeginLeader,
    FocusPanel(Panel),
    Navigate(Direction),
}

/// Panel focused by a Ctrl+h/j/k/l chord, ASCII case-insensitively.
///
/// Left (`Ctrl+h`) focuses the Plex, down (`Ctrl+j`) the composer, and both up
/// (`Ctrl+k`) and right (`Ctrl+l`) focus the transcript/chat.
pub fn ctrl_panel(key: char) -> Option<Panel> {
    match key.to_ascii_lowercase() {
        'h' => Some(Panel::Plex),
        'j' => Some(Panel::Composer),
        'k' => Some(Panel::Transcript),
        'l' => Some(Panel::Transcript),
        _ => None,
    }
}

/// Map a key press in Normal mode to its action.
///
/// Enter, arrow keys, and other characters return `NormalAction::None` so they
/// remain available to whichever control currently has focus.
pub fn normal_action(input: KeyInput) -> NormalAction {
    match input {
        KeyInput::Escape => NormalAction::Escape,
        KeyInput::Space => NormalAction::BeginLeader,
        KeyInput::Char('i') => NormalAction::EnterInput,
        KeyInput::Char(':') => NormalAction::OpenPalette,
        KeyInput::Char('h') => NormalAction::Navigate(Direction::Left),
        KeyInput::Char('j') => NormalAction::Navigate(Direction::Down),
        KeyInput::Char('k') => NormalAction::Navigate(Direction::Up),
        KeyInput::Char('l') => NormalAction::Navigate(Direction::Right),
        KeyInput::Ctrl(key) => ctrl_panel(key)
            .map(NormalAction::FocusPanel)
            .unwrap_or(NormalAction::None),
        KeyInput::Enter
        | KeyInput::Up
        | KeyInput::Down
        | KeyInput::Left
        | KeyInput::Right
        | KeyInput::Char(_)
        | KeyInput::Other => NormalAction::None,
    }
}

/// Move the Plex focus one step in `dir`.
///
/// Parents sit above, children below, and jumps beside:
/// - Up selects the first parent neighbor.
/// - Down selects the first child neighbor.
/// - Left/Right cycle sorted jump neighbors, or all neighbors when no jumps
///   exist, wrapping at the ends.
///
/// Neighbors missing from `graph.thoughts` are ignored. When `active` is not
/// present in the graph, the initial focus (highest degree, then newest)
/// starts the step.
pub fn plex_step(
    graph: &GraphResponse,
    active: Option<ThoughtId>,
    dir: Direction,
) -> Option<ThoughtId> {
    let exists = |id: ThoughtId| graph.thoughts.iter().any(|thought| thought.id == id);
    let current = active
        .filter(|id| exists(*id))
        .or_else(|| choose_initial_focus(&graph.thoughts, &graph.links))?;

    let present: Vec<_> = neighbors(&graph.links, current)
        .into_iter()
        .filter(|neighbor| exists(neighbor.thought_id))
        .collect();

    match dir {
        Direction::Up => present
            .iter()
            .find(|neighbor| neighbor.relation == Relation::Parent)
            .map(|neighbor| neighbor.thought_id),
        Direction::Down => present
            .iter()
            .find(|neighbor| neighbor.relation == Relation::Child)
            .map(|neighbor| neighbor.thought_id),
        Direction::Left | Direction::Right => {
            let jumps: Vec<ThoughtId> = present
                .iter()
                .filter(|neighbor| neighbor.relation == Relation::Jump)
                .map(|neighbor| neighbor.thought_id)
                .collect();
            let mut candidates = if jumps.is_empty() {
                present
                    .iter()
                    .map(|neighbor| neighbor.thought_id)
                    .collect::<Vec<_>>()
            } else {
                jumps
            };
            candidates.sort_by_key(|id| id.0);
            candidates.dedup();
            if candidates.is_empty() {
                return None;
            }
            if dir == Direction::Right {
                candidates
                    .iter()
                    .find(|id| **id > current)
                    .or_else(|| candidates.first())
                    .copied()
            } else {
                candidates
                    .iter()
                    .rev()
                    .find(|id| **id < current)
                    .or_else(|| candidates.last())
                    .copied()
            }
        }
    }
}

/// Move the transcript selection one step in `dir`, clamping at the ends.
///
/// Left/Up move backward and Down/Right move forward. An unselected transcript
/// starts at the first item when moving forward and the last item when moving
/// backward. An empty transcript returns `None`.
pub fn transcript_step(items: &[Item], selected: Option<usize>, dir: Direction) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let last = items.len() - 1;
    let forward = matches!(dir, Direction::Down | Direction::Right);
    match selected {
        Some(index) => {
            let clamped = index.min(last);
            let next = if forward {
                (clamped + 1).min(last)
            } else {
                clamped.saturating_sub(1)
            };
            Some(next)
        }
        None => Some(if forward { 0 } else { last }),
    }
}

/// Compact status-bar text for mode, focused panel, modals, and leader state.
///
/// Priority: open voice picker ("VOICE"), open palette ("COMMAND"), pending
/// Space leader ("NORMAL · SPACE" at the root, "NORMAL · SPACE C" while a
/// prefix is pending), otherwise "MODE · PANEL".
pub fn status_label(
    mode: Mode,
    panel: Panel,
    palette_open: bool,
    voice_picker_open: bool,
    leader_pending: Option<&[char]>,
) -> String {
    if voice_picker_open {
        "VOICE".to_string()
    } else if palette_open {
        "COMMAND".to_string()
    } else if let Some(prefix) = leader_pending {
        if prefix.is_empty() {
            "NORMAL · SPACE".to_string()
        } else {
            let keys: Vec<String> = prefix
                .iter()
                .map(|key| key.to_ascii_uppercase().to_string())
                .collect();
            format!("NORMAL · SPACE {}", keys.join(" "))
        }
    } else {
        format!("{} · {}", mode.label(), panel.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hippocompass_core::{Link, LinkId, LinkKind, Thought};

    fn thought(id: i64, title: &str) -> Thought {
        Thought {
            id: ThoughtId(id),
            title: title.into(),
            note_markdown: String::new(),
            thought_type: None,
            tags: vec![],
            created_at: 0,
            updated_at: 0,
        }
    }

    fn link(id: i64, source: i64, target: i64, kind: LinkKind) -> Link {
        Link {
            id: LinkId(id),
            source: ThoughtId(source),
            target: ThoughtId(target),
            kind,
            label: None,
            color: None,
            created_at: 0,
        }
    }

    fn demo_graph() -> GraphResponse {
        // Language(1) -> English(2) -> Vocabulary(4) -> apple(6);
        // Vocabulary(4) —jump— 語彙(5).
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

    fn items(count: usize) -> Vec<Item> {
        (0..count)
            .map(|index| Item::Notice {
                text: format!("note {index}"),
                error: false,
            })
            .collect()
    }

    #[test]
    fn ctrl_panel_maps_hjkl_case_insensitively() {
        for (key, expected) in [
            ('h', Panel::Plex),
            ('H', Panel::Plex),
            ('j', Panel::Composer),
            ('J', Panel::Composer),
            ('k', Panel::Transcript),
            ('K', Panel::Transcript),
            ('l', Panel::Transcript),
            ('L', Panel::Transcript),
        ] {
            assert_eq!(ctrl_panel(key), Some(expected), "key {key:?}");
        }
        for key in ['x', 'X', 'i', '1', ':'] {
            assert_eq!(ctrl_panel(key), None, "key {key:?}");
        }
    }

    #[test]
    fn normal_action_maps_every_modal_key() {
        assert_eq!(normal_action(KeyInput::Escape), NormalAction::Escape);
        assert_eq!(normal_action(KeyInput::Space), NormalAction::BeginLeader);
        assert_eq!(normal_action(KeyInput::Char('i')), NormalAction::EnterInput);
        assert_eq!(
            normal_action(KeyInput::Char(':')),
            NormalAction::OpenPalette
        );
        assert_eq!(
            normal_action(KeyInput::Char('h')),
            NormalAction::Navigate(Direction::Left)
        );
        assert_eq!(
            normal_action(KeyInput::Char('j')),
            NormalAction::Navigate(Direction::Down)
        );
        assert_eq!(
            normal_action(KeyInput::Char('k')),
            NormalAction::Navigate(Direction::Up)
        );
        assert_eq!(
            normal_action(KeyInput::Char('l')),
            NormalAction::Navigate(Direction::Right)
        );
        assert_eq!(
            normal_action(KeyInput::Ctrl('h')),
            NormalAction::FocusPanel(Panel::Plex)
        );
        assert_eq!(
            normal_action(KeyInput::Ctrl('j')),
            NormalAction::FocusPanel(Panel::Composer)
        );
        assert_eq!(
            normal_action(KeyInput::Ctrl('k')),
            NormalAction::FocusPanel(Panel::Transcript)
        );
        assert_eq!(
            normal_action(KeyInput::Ctrl('l')),
            NormalAction::FocusPanel(Panel::Transcript)
        );
        assert_eq!(
            normal_action(KeyInput::Ctrl('L')),
            NormalAction::FocusPanel(Panel::Transcript)
        );
        assert_eq!(normal_action(KeyInput::Ctrl('x')), NormalAction::None);

        for input in [
            KeyInput::Enter,
            KeyInput::Up,
            KeyInput::Down,
            KeyInput::Left,
            KeyInput::Right,
            KeyInput::Other,
            KeyInput::Char('x'),
            KeyInput::Char('I'),
            KeyInput::Char('H'),
            KeyInput::Char(' '),
        ] {
            assert_eq!(normal_action(input), NormalAction::None, "{input:?}");
        }
    }

    #[test]
    fn labels_report_mode_and_panel_names() {
        assert_eq!(Mode::Normal.label(), "NORMAL");
        assert_eq!(Mode::Insert.label(), "INSERT");
        assert_eq!(Panel::Plex.label(), "PLEX");
        assert_eq!(Panel::Transcript.label(), "TRANSCRIPT");
        assert_eq!(Panel::Composer.label(), "COMPOSER");
    }

    #[test]
    fn plex_step_moves_up_to_parent_down_to_child_and_sideways_to_jump() {
        let graph = demo_graph();
        let vocabulary = Some(ThoughtId(4));
        assert_eq!(
            plex_step(&graph, vocabulary, Direction::Up),
            Some(ThoughtId(2))
        );
        assert_eq!(
            plex_step(&graph, vocabulary, Direction::Down),
            Some(ThoughtId(6))
        );
        assert_eq!(
            plex_step(&graph, vocabulary, Direction::Left),
            Some(ThoughtId(5))
        );
        assert_eq!(
            plex_step(&graph, vocabulary, Direction::Right),
            Some(ThoughtId(5))
        );
    }

    #[test]
    fn plex_step_falls_back_to_all_neighbors_when_no_jumps_exist() {
        let graph = demo_graph();
        // English(2) has parent Language(1) and child Vocabulary(4), no jumps.
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(2)), Direction::Left),
            Some(ThoughtId(1))
        );
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(2)), Direction::Right),
            Some(ThoughtId(4))
        );
        // Language(1) only has a higher child; apple(6) only a lower parent.
        // Both sides wrap to the single candidate.
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(1)), Direction::Right),
            Some(ThoughtId(2))
        );
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(1)), Direction::Left),
            Some(ThoughtId(2))
        );
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(6)), Direction::Left),
            Some(ThoughtId(4))
        );
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(6)), Direction::Right),
            Some(ThoughtId(4))
        );
    }

    #[test]
    fn plex_step_wraps_across_sorted_jump_candidates() {
        // Hub(1) jumps to 2 and 3 (all higher): left wraps to the last one.
        // Tail(5) jumps to 3 and 4 (all lower): right wraps to the first one.
        let graph = GraphResponse {
            thoughts: vec![
                thought(1, "Hub"),
                thought(2, "Two"),
                thought(3, "Three"),
                thought(4, "Four"),
                thought(5, "Tail"),
            ],
            links: vec![
                link(1, 1, 2, LinkKind::Jump),
                link(2, 1, 3, LinkKind::Jump),
                link(3, 5, 3, LinkKind::Jump),
                link(4, 5, 4, LinkKind::Jump),
            ],
        };
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(1)), Direction::Right),
            Some(ThoughtId(2))
        );
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(1)), Direction::Left),
            Some(ThoughtId(3))
        );
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(5)), Direction::Left),
            Some(ThoughtId(4))
        );
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(5)), Direction::Right),
            Some(ThoughtId(3))
        );
    }

    #[test]
    fn plex_step_picks_initial_focus_when_active_is_none_or_missing() {
        let graph = demo_graph();
        // Vocabulary(4) has the highest degree (3), so it is the initial focus.
        assert_eq!(plex_step(&graph, None, Direction::Up), Some(ThoughtId(2)));
        assert_eq!(plex_step(&graph, None, Direction::Down), Some(ThoughtId(6)));
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(999)), Direction::Down),
            Some(ThoughtId(6))
        );

        let empty = GraphResponse {
            thoughts: vec![],
            links: vec![],
        };
        assert_eq!(plex_step(&empty, None, Direction::Up), None);
        assert_eq!(plex_step(&empty, Some(ThoughtId(1)), Direction::Left), None);
    }

    #[test]
    fn plex_step_ignores_neighbors_missing_from_thoughts() {
        let graph = GraphResponse {
            thoughts: vec![thought(4, "Vocabulary")],
            links: vec![
                link(1, 2, 4, LinkKind::Child),
                link(2, 4, 6, LinkKind::Child),
                link(3, 4, 5, LinkKind::Jump),
            ],
        };
        assert_eq!(plex_step(&graph, Some(ThoughtId(4)), Direction::Up), None);
        assert_eq!(plex_step(&graph, Some(ThoughtId(4)), Direction::Down), None);
        assert_eq!(plex_step(&graph, Some(ThoughtId(4)), Direction::Left), None);
        assert_eq!(
            plex_step(&graph, Some(ThoughtId(4)), Direction::Right),
            None
        );

        // A missing jump target does not hide existing hierarchy neighbors.
        let partial = GraphResponse {
            thoughts: vec![thought(2, "English"), thought(4, "Vocabulary")],
            links: vec![
                link(1, 2, 4, LinkKind::Child),
                link(2, 4, 5, LinkKind::Jump),
            ],
        };
        assert_eq!(
            plex_step(&partial, Some(ThoughtId(4)), Direction::Up),
            Some(ThoughtId(2))
        );
        assert_eq!(
            plex_step(&partial, Some(ThoughtId(4)), Direction::Right),
            Some(ThoughtId(2))
        );
        assert_eq!(
            plex_step(&partial, Some(ThoughtId(4)), Direction::Down),
            None
        );
    }

    #[test]
    fn transcript_step_handles_empty_and_unselected_transcripts() {
        let empty: Vec<Item> = vec![];
        for dir in [
            Direction::Left,
            Direction::Down,
            Direction::Up,
            Direction::Right,
        ] {
            assert_eq!(transcript_step(&empty, None, dir), None);
            assert_eq!(transcript_step(&empty, Some(0), dir), None);
        }

        let list = items(4);
        assert_eq!(transcript_step(&list, None, Direction::Down), Some(0));
        assert_eq!(transcript_step(&list, None, Direction::Right), Some(0));
        assert_eq!(transcript_step(&list, None, Direction::Up), Some(3));
        assert_eq!(transcript_step(&list, None, Direction::Left), Some(3));
    }

    #[test]
    fn transcript_step_moves_by_one_and_clamps() {
        let list = items(4);
        assert_eq!(transcript_step(&list, Some(1), Direction::Down), Some(2));
        assert_eq!(transcript_step(&list, Some(1), Direction::Right), Some(2));
        assert_eq!(transcript_step(&list, Some(1), Direction::Up), Some(0));
        assert_eq!(transcript_step(&list, Some(1), Direction::Left), Some(0));
        assert_eq!(transcript_step(&list, Some(0), Direction::Up), Some(0));
        assert_eq!(transcript_step(&list, Some(3), Direction::Down), Some(3));
        assert_eq!(transcript_step(&list, Some(99), Direction::Up), Some(2));
        assert_eq!(transcript_step(&list, Some(99), Direction::Down), Some(3));

        let single = items(1);
        assert_eq!(transcript_step(&single, None, Direction::Up), Some(0));
        assert_eq!(transcript_step(&single, None, Direction::Down), Some(0));
        assert_eq!(transcript_step(&single, Some(0), Direction::Down), Some(0));
        assert_eq!(transcript_step(&single, Some(0), Direction::Left), Some(0));
    }

    #[test]
    fn status_label_reports_voice_command_leader_or_mode_and_panel() {
        let root: &[char] = &[];
        let prefix_c: &[char] = &['c'];
        let prefix_cv: &[char] = &['c', 'v'];

        assert_eq!(
            status_label(Mode::Normal, Panel::Plex, false, false, None),
            "NORMAL · PLEX"
        );
        assert_eq!(
            status_label(Mode::Insert, Panel::Composer, false, false, None),
            "INSERT · COMPOSER"
        );
        assert_eq!(
            status_label(Mode::Normal, Panel::Transcript, false, false, None),
            "NORMAL · TRANSCRIPT"
        );
        assert_eq!(
            status_label(Mode::Insert, Panel::Plex, false, false, None),
            "INSERT · PLEX"
        );

        // Picker beats palette and leader.
        assert_eq!(
            status_label(Mode::Normal, Panel::Plex, false, true, None),
            "VOICE"
        );
        assert_eq!(
            status_label(Mode::Normal, Panel::Plex, true, true, Some(root)),
            "VOICE"
        );
        assert_eq!(
            status_label(Mode::Insert, Panel::Composer, false, true, None),
            "VOICE"
        );

        // Palette beats leader pending.
        assert_eq!(
            status_label(Mode::Normal, Panel::Plex, true, false, None),
            "COMMAND"
        );
        assert_eq!(
            status_label(Mode::Insert, Panel::Composer, true, false, Some(root)),
            "COMMAND"
        );

        // Pending leader: root and prefixes.
        assert_eq!(
            status_label(Mode::Normal, Panel::Plex, false, false, Some(root)),
            "NORMAL · SPACE"
        );
        assert_eq!(
            status_label(Mode::Insert, Panel::Composer, false, false, Some(root)),
            "NORMAL · SPACE"
        );
        assert_eq!(
            status_label(Mode::Normal, Panel::Plex, false, false, Some(prefix_c)),
            "NORMAL · SPACE C"
        );
        assert_eq!(
            status_label(Mode::Insert, Panel::Composer, false, false, Some(prefix_c)),
            "NORMAL · SPACE C"
        );
        assert_eq!(
            status_label(Mode::Normal, Panel::Plex, false, false, Some(prefix_cv)),
            "NORMAL · SPACE C V"
        );
        // Lowercase prefix chars are rendered uppercase.
        let lower: &[char] = &['c'];
        assert_eq!(
            status_label(Mode::Normal, Panel::Plex, false, false, Some(lower)),
            "NORMAL · SPACE C"
        );
    }
}
