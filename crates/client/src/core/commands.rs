//! Pure native command catalog and command-palette filtering rules.
//!
//! Commands run in the client itself — no LLM, flash model, or server round
//! trip is involved. The shell maps key presses and palette selections to
//! `CommandAction` values; no I/O, clocks, Rune types, or external crates live
//! here.

/// How long the shell waits for the next key after a Space leader press (reset
/// whenever a leader prefix key is accepted).
pub const LEADER_TIMEOUT_MS: u64 = 1500;

/// A native client command, independent of how the shell executes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandAction {
    ShowPalette,
    ReloadClient,
    ToggleVoice,
    ToggleSpeech,
    ChooseVoice,
    ClearComposer,
    FocusComposer,
}

/// Static description of one native command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub group: &'static str,
    pub keys: &'static str,
    /// Sequence of keys after the Space leader (ASCII case-insensitive). Empty
    /// when the command has no leader binding.
    pub leader: &'static [char],
    pub action: CommandAction,
    /// Whether the command is listed in the command palette itself.
    pub palette: bool,
}

/// Result of feeding one key to a pending leader prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaderStep {
    /// The prefix plus this key completes a command binding.
    Execute(&'static CommandSpec),
    /// The prefix plus this key is a prefix of at least one longer binding.
    Prefix,
    /// No binding starts with the prefix plus this key.
    None,
}

/// Native command catalog in palette order.
pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "command.palette",
        title: "Show command list",
        description: "Open the command palette",
        group: "System",
        keys: ": / Space P",
        leader: &['p'],
        action: CommandAction::ShowPalette,
        palette: false,
    },
    CommandSpec {
        id: "client.reload",
        title: "Reload client",
        description: "Rebuild, reinstall, and relaunch the latest dev client",
        group: "System",
        keys: "Space R",
        leader: &['r'],
        action: CommandAction::ReloadClient,
        palette: true,
    },
    CommandSpec {
        id: "voice.toggle",
        title: "Start or stop voice clip",
        description: "Record a voice clip into the composer",
        group: "Voice",
        keys: "Space V",
        leader: &['v'],
        action: CommandAction::ToggleVoice,
        palette: true,
    },
    CommandSpec {
        id: "voice.read",
        title: "Read aloud",
        description: "Speak the latest assistant reply (or stop reading)",
        group: "Voice",
        keys: "Space S",
        leader: &['s'],
        action: CommandAction::ToggleSpeech,
        palette: true,
    },
    CommandSpec {
        id: "voice.choose",
        title: "Choose voice",
        description: "Pick the voice used to read replies aloud",
        group: "Voice",
        keys: "Space C V",
        leader: &['c', 'v'],
        action: CommandAction::ChooseVoice,
        palette: true,
    },
    CommandSpec {
        id: "composer.clear",
        title: "Clear composer",
        description: "Clear the draft and dismiss any voice clip",
        group: "Composer",
        keys: "",
        leader: &[],
        action: CommandAction::ClearComposer,
        palette: true,
    },
    CommandSpec {
        id: "composer.input",
        title: "Start input",
        description: "Focus the composer and enter input mode",
        group: "Composer",
        keys: "i",
        leader: &[],
        action: CommandAction::FocusComposer,
        palette: true,
    },
];

/// Feed one key to a pending leader prefix (`prefix` is the keys already typed
/// after Space; empty for the root leader).
///
/// Matching is ASCII case-insensitive. A complete binding is returned as
/// [`LeaderStep::Execute`]; otherwise a key that keeps at least one binding
/// reachable yields [`LeaderStep::Prefix`]; anything else yields
/// [`LeaderStep::None`] (the shell cancels the leader and lets the key fall
/// through as a plain Normal-mode key).
pub fn leader_step(prefix: &[char], key: char) -> LeaderStep {
    let matches_key = |bound: char| bound.eq_ignore_ascii_case(&key);
    let matches_prefix = |binding: &[char]| {
        binding.len() > prefix.len()
            && binding
                .iter()
                .zip(prefix.iter())
                .all(|(bound, typed)| bound.eq_ignore_ascii_case(typed))
    };

    let mut is_prefix = false;
    for spec in COMMANDS {
        if spec.leader.is_empty() {
            continue;
        }
        if spec.leader.len() == prefix.len() + 1
            && matches_prefix(spec.leader)
            && spec.leader.last().is_some_and(|bound| matches_key(*bound))
        {
            return LeaderStep::Execute(spec);
        }
        if matches_prefix(spec.leader) {
            let next = spec.leader.get(prefix.len());
            if next.is_some_and(|bound| matches_key(*bound)) {
                is_prefix = true;
            }
        }
    }
    if is_prefix {
        LeaderStep::Prefix
    } else {
        LeaderStep::None
    }
}

/// Filter and rank palette commands for a query.
///
/// The query is trimmed and matched case-insensitively. Only commands marked
/// `palette` are returned. Rank order is stable:
/// 0. title starts with the query,
/// 1. title contains the query,
/// 2. description, group, id, or keys contains the query,
/// 3. the query is a subsequence of the title only.
///
/// Catalog order is preserved within the same rank. An empty query returns
/// every palette command in catalog order.
pub fn filtered(query: &str) -> Vec<&'static CommandSpec> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return COMMANDS.iter().filter(|spec| spec.palette).collect();
    }

    let mut matches: Vec<(u8, &'static CommandSpec)> = COMMANDS
        .iter()
        .filter(|spec| spec.palette)
        .filter_map(|spec| match_rank(spec, &query).map(|rank| (rank, spec)))
        .collect();
    matches.sort_by_key(|(rank, _)| *rank);
    matches.into_iter().map(|(_, spec)| spec).collect()
}

/// Move a palette/voice selection by `delta`, clamping to `0..len` without
/// wrapping.
///
/// An empty list always yields 0. `current` is clamped before applying `delta`.
pub fn move_selection(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let clamped = current.min(len - 1) as i128;
    let max = (len - 1) as i128;
    (clamped + delta as i128).clamp(0, max) as usize
}

/// The command selected at a clamped palette index for `query`, if any.
pub fn selected(query: &str, selected: usize) -> Option<&'static CommandSpec> {
    let matches = filtered(query);
    if matches.is_empty() {
        return None;
    }
    let index = selected.min(matches.len() - 1);
    Some(matches[index])
}

fn match_rank(spec: &CommandSpec, query: &str) -> Option<u8> {
    let title = spec.title.to_lowercase();
    if title.starts_with(query) {
        return Some(0);
    }
    if title.contains(query) {
        return Some(1);
    }
    let other_fields = [spec.description, spec.group, spec.id, spec.keys];
    if other_fields
        .iter()
        .any(|field| field.to_lowercase().contains(query))
    {
        return Some(2);
    }
    if is_subsequence(query, &title) {
        return Some(3);
    }
    None
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut needle_chars = needle.chars();
    let mut next = needle_chars.next();
    if next.is_none() {
        return true;
    }
    for ch in haystack.chars() {
        if next == Some(ch) {
            next = needle_chars.next();
            if next.is_none() {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn ids(specs: &[&CommandSpec]) -> Vec<&'static str> {
        specs.iter().map(|spec| spec.id).collect()
    }

    fn spec(id: &str) -> &'static CommandSpec {
        COMMANDS
            .iter()
            .find(|spec| spec.id == id)
            .unwrap_or_else(|| panic!("missing command {id}"))
    }

    #[test]
    fn catalog_order_places_choose_voice_right_after_read_aloud() {
        let catalog_ids: Vec<&str> = COMMANDS.iter().map(|spec| spec.id).collect();
        assert_eq!(
            catalog_ids,
            vec![
                "command.palette",
                "client.reload",
                "voice.toggle",
                "voice.read",
                "voice.choose",
                "composer.clear",
                "composer.input",
            ]
        );
    }

    #[test]
    fn leader_bindings_are_unique_and_no_complete_binding_is_a_prefix_of_another() {
        let bindings: Vec<Vec<char>> = COMMANDS
            .iter()
            .filter(|spec| !spec.leader.is_empty())
            .map(|spec| spec.leader.iter().map(|c| c.to_ascii_lowercase()).collect())
            .collect();
        let unique: HashSet<Vec<char>> = bindings.iter().cloned().collect();
        assert_eq!(bindings.len(), unique.len(), "duplicate leader binding");
        for (index, a) in bindings.iter().enumerate() {
            for (other, b) in bindings.iter().enumerate() {
                if index == other {
                    continue;
                }
                assert!(
                    !(b.len() > a.len() && b.starts_with(a)),
                    "complete binding {a:?} is a prefix of {b:?}"
                );
            }
        }
        // Shared prefixes are allowed: `c` leads to `c v`, but is not itself
        // a complete binding.
        assert!(bindings.contains(&vec!['c', 'v']));
        assert!(!bindings.contains(&vec!['c']));
        assert!(
            !COMMANDS
                .iter()
                .any(|spec| spec.id == "composer.clear" && !spec.leader.is_empty())
        );
    }

    #[test]
    fn single_key_leaders_execute_and_are_case_insensitive() {
        for (key, expected) in [
            ('r', "client.reload"),
            ('R', "client.reload"),
            ('p', "command.palette"),
            ('P', "command.palette"),
            ('v', "voice.toggle"),
            ('V', "voice.toggle"),
            ('s', "voice.read"),
            ('S', "voice.read"),
        ] {
            let step = leader_step(&[], key);
            match step {
                LeaderStep::Execute(spec) => assert_eq!(spec.id, expected, "key {key:?}"),
                other => panic!("key {key:?} expected Execute, got {other:?}"),
            }
        }
        // `c` is a prefix (not a command any more); the old Clear composer
        // leader binding is gone.
        assert_eq!(leader_step(&[], 'c'), LeaderStep::Prefix);
        assert_eq!(leader_step(&[], 'C'), LeaderStep::Prefix);
        assert_eq!(leader_step(&['c'], 'v').execute_id(), Some("voice.choose"));
        assert_eq!(leader_step(&['c'], 'V').execute_id(), Some("voice.choose"));
        assert_eq!(leader_step(&['C'], 'v').execute_id(), Some("voice.choose"));
        // No single-key binding remains for 'c'.
        assert!(
            COMMANDS
                .iter()
                .all(|spec| spec.leader != ['c'] && spec.leader != ['C'])
        );
    }

    trait StepExt {
        fn execute_id(self) -> Option<&'static str>;
    }

    impl StepExt for LeaderStep {
        fn execute_id(self) -> Option<&'static str> {
            match self {
                LeaderStep::Execute(spec) => Some(spec.id),
                _ => None,
            }
        }
    }

    #[test]
    fn leader_step_distinguishes_prefix_execute_and_none() {
        // Root -> prefix -> execute.
        assert_eq!(leader_step(&[], 'c'), LeaderStep::Prefix);
        assert_eq!(leader_step(&['c'], 'v').execute_id(), Some("voice.choose"));
        // Unknown continuation after prefix falls through.
        assert_eq!(leader_step(&['c'], 'x'), LeaderStep::None);
        assert_eq!(leader_step(&['c'], 'c'), LeaderStep::None);
        assert_eq!(leader_step(&['c'], 'r'), LeaderStep::None);
        assert_eq!(leader_step(&['c'], ' '), LeaderStep::None);
        assert_eq!(leader_step(&['c'], 'é'), LeaderStep::None);
        // Unknown root keys and non-letters.
        for key in ['i', 'x', ':', ' ', 'é', '1'] {
            assert_eq!(leader_step(&[], key), LeaderStep::None, "key {key:?}");
        }
        // A complete prefix is not extended by more keys.
        assert_eq!(leader_step(&['c', 'v'], 'x'), LeaderStep::None);
        assert_eq!(leader_step(&['c', 'v'], 'v'), LeaderStep::None);
        assert_eq!(leader_step(&['p'], 'p'), LeaderStep::None);
    }

    #[test]
    fn choose_voice_command_matches_contract() {
        let choose = spec("voice.choose");
        assert_eq!(choose.title, "Choose voice");
        assert_eq!(
            choose.description,
            "Pick the voice used to read replies aloud"
        );
        assert_eq!(choose.group, "Voice");
        assert_eq!(choose.keys, "Space C V");
        assert_eq!(choose.leader, &['c', 'v']);
        assert_eq!(choose.action, CommandAction::ChooseVoice);
        assert!(choose.palette);
        assert_eq!(
            leader_step(&[], 'c').execute_id(),
            None,
            "prefix is not executable"
        );
        assert_eq!(leader_step(&['c'], 'v').execute_id(), Some("voice.choose"));
    }

    #[test]
    fn reload_read_aloud_and_clear_composer_contracts() {
        let reload = spec("client.reload");
        assert_eq!(reload.action, CommandAction::ReloadClient);
        assert_eq!(reload.leader, &['r']);
        assert!(reload.palette);

        let read = spec("voice.read");
        assert_eq!(read.title, "Read aloud");
        assert_eq!(
            read.description,
            "Speak the latest assistant reply (or stop reading)"
        );
        assert_eq!(read.group, "Voice");
        assert_eq!(read.keys, "Space S");
        assert_eq!(read.leader, &['s']);
        assert_eq!(read.action, CommandAction::ToggleSpeech);
        assert!(read.palette);

        // Clear composer keeps its palette command but loses its leader
        // binding entirely (resolving the Space C conflict).
        let clear = spec("composer.clear");
        assert_eq!(clear.title, "Clear composer");
        assert_eq!(clear.action, CommandAction::ClearComposer);
        assert!(clear.palette);
        assert_eq!(clear.leader, &[] as &[char]);
        assert_eq!(clear.keys, "");
        assert_eq!(leader_step(&[], 'c'), LeaderStep::Prefix);
        assert!(!matches!(leader_step(&['c'], 'c'), LeaderStep::Execute(_)));

        let input = spec("composer.input");
        assert_eq!(input.leader, &[] as &[char]);
        assert_eq!(input.keys, "i");
    }

    #[test]
    fn palette_excludes_the_palette_command_itself() {
        let palette_entry = spec("command.palette");
        assert!(!palette_entry.palette);
        assert_eq!(palette_entry.action, CommandAction::ShowPalette);
        assert_eq!(palette_entry.leader, &['p']);

        let results = filtered("");
        assert!(results.iter().all(|spec| spec.palette));
        assert!(results.iter().all(|spec| spec.id != "command.palette"));
        let expected: Vec<&str> = COMMANDS
            .iter()
            .filter(|spec| spec.palette)
            .map(|spec| spec.id)
            .collect();
        assert_eq!(ids(&results), expected);
    }

    #[test]
    fn filtered_with_blank_query_lists_all_palette_commands_in_catalog_order() {
        let expected = vec![
            "client.reload",
            "voice.toggle",
            "voice.read",
            "voice.choose",
            "composer.clear",
            "composer.input",
        ];
        assert_eq!(ids(&filtered("")), expected);
        assert_eq!(ids(&filtered("   \t\n")), expected);
    }

    #[test]
    fn filtered_matches_title_description_group_id_and_keys() {
        // Title starts with "reload".
        assert_eq!(ids(&filtered("reload")), vec!["client.reload"]);
        assert_eq!(ids(&filtered("  RELOAD  ")), vec!["client.reload"]);
        // Read aloud title: "read" starts title; voice.choose's description
        // contains "read" (rank 2); reload is a fuzzy title subsequence at
        // rank 3. "Aloud" is contained in both voice.read's title and
        // voice.choose's description, with the title match first.
        assert_eq!(
            ids(&filtered("read")),
            vec!["voice.read", "voice.choose", "client.reload"]
        );
        assert_eq!(ids(&filtered("ALOUD")), vec!["voice.read", "voice.choose"]);
        // Choose voice title starts with "choose".
        assert_eq!(ids(&filtered("choose")), vec!["voice.choose"]);
        // Description: "Clear the draft and dismiss any voice clip".
        assert_eq!(ids(&filtered("draft")), vec!["composer.clear"]);
        // Description: "Speak the latest assistant reply (or stop reading)".
        assert_eq!(ids(&filtered("assistant")), vec!["voice.read"]);
        assert_eq!(ids(&filtered("reading")), vec!["voice.read"]);
        // Description: "Pick the voice used to read replies aloud".
        assert_eq!(ids(&filtered("pick the voice")), vec!["voice.choose"]);
        // Group: "System" covers the reload command; "Voice" covers the voice
        // commands in catalog order, followed by composer.clear's description
        // ("…any voice clip").
        assert_eq!(ids(&filtered("system")), vec!["client.reload"]);
        // Titles containing "voice" (voice.toggle, voice.choose) rank above
        // group/id matches (voice.read, composer.clear's description), in
        // catalog order within each rank.
        assert_eq!(
            ids(&filtered("voice")),
            vec![
                "voice.toggle",
                "voice.choose",
                "voice.read",
                "composer.clear"
            ]
        );
        // Id: "composer.input" and "voice.read" / "voice.choose".
        assert_eq!(ids(&filtered("composer.input")), vec!["composer.input"]);
        assert_eq!(ids(&filtered("voice.read")), vec!["voice.read"]);
        assert_eq!(ids(&filtered("voice.choose")), vec!["voice.choose"]);
        // Keys: "Space R" / "Space S" / "Space C V"; the empty keys hint on
        // composer.clear matches nothing.
        assert_eq!(ids(&filtered("space r")), vec!["client.reload"]);
        assert_eq!(ids(&filtered("space s")), vec!["voice.read"]);
        assert_eq!(ids(&filtered("space c v")), vec!["voice.choose"]);
        assert_eq!(ids(&filtered("space c")), vec!["voice.choose"]);
        assert_eq!(ids(&filtered("composer.clear")), vec!["composer.clear"]);
    }

    #[test]
    fn filtered_matches_title_subsequence_fuzzily_and_case_insensitively() {
        // "rld" is a subsequence of both "Reload client" and "Read aloud" but
        // appears in no field; catalog order breaks the rank tie.
        assert_eq!(ids(&filtered("rld")), vec!["client.reload", "voice.read"]);
        assert_eq!(ids(&filtered("RLD")), vec!["client.reload", "voice.read"]);
        // "sc" is a subsequence of both "Start or stop voice clip" and
        // "Choose voice" (s in Choose, c in voice); catalog order breaks the
        // rank tie.
        assert_eq!(ids(&filtered("sc")), vec!["voice.toggle", "voice.choose"]);
        assert_eq!(ids(&filtered("SC")), vec!["voice.toggle", "voice.choose"]);
        // "cv" is a subsequence of "Choose voice".
        assert_eq!(ids(&filtered("cv")), vec!["voice.choose"]);

        assert!(filtered("zzzz").is_empty());
        assert!(filtered("xyz").is_empty());
    }

    #[test]
    fn filtered_is_case_insensitive() {
        assert_eq!(ids(&filtered("COMPOSER")), ids(&filtered("composer")));
        assert_eq!(ids(&filtered("CoMpOsEr")), ids(&filtered("composer")));
        assert_eq!(ids(&filtered("READ")), ids(&filtered("read")));
        assert_eq!(ids(&filtered("AlOuD")), ids(&filtered("aloud")));
        assert_eq!(
            ids(&filtered("CHOOSE VOICE")),
            ids(&filtered("choose voice"))
        );
    }

    #[test]
    fn filtered_ranks_title_matches_before_other_fields_and_stays_stable() {
        // composer.clear: title contains "composer" (rank 1).
        // voice.toggle: description contains "composer" (rank 2, catalog 2).
        // composer.input: description/group/id contain "composer" (rank 2,
        // catalog 6). Catalog order is kept within rank 2.
        assert_eq!(
            ids(&filtered("composer")),
            vec!["composer.clear", "voice.toggle", "composer.input"]
        );
        // "read": voice.read title starts with "read" (rank 0); voice.choose
        // matches via description (rank 2); client.reload matches via title
        // subsequence (rank 3).
        assert_eq!(
            ids(&filtered("read")),
            vec!["voice.read", "voice.choose", "client.reload"]
        );
        // "voice": voice.toggle and voice.choose match their titles
        // (rank 1, catalog order); voice.read and composer.clear match via
        // group/id/description (rank 2, catalog order).
        assert_eq!(
            ids(&filtered("voice")),
            vec![
                "voice.toggle",
                "voice.choose",
                "voice.read",
                "composer.clear"
            ]
        );
    }

    #[test]
    fn move_selection_clamps_without_wrapping() {
        assert_eq!(move_selection(5, 0, 1), 0);
        assert_eq!(move_selection(5, 0, -1), 0);

        assert_eq!(move_selection(0, 4, 1), 1);
        assert_eq!(move_selection(0, 4, -1), 0);
        assert_eq!(move_selection(1, 4, 1), 2);
        assert_eq!(move_selection(1, 4, -1), 0);
        assert_eq!(move_selection(2, 4, 0), 2);
        assert_eq!(move_selection(3, 4, 1), 3);
        assert_eq!(move_selection(3, 4, -1), 2);

        assert_eq!(move_selection(99, 4, 1), 3);
        assert_eq!(move_selection(99, 4, -5), 0);
        assert_eq!(move_selection(0, 4, isize::MAX), 3);
        assert_eq!(move_selection(3, 4, isize::MIN), 0);
    }

    #[test]
    fn selected_clamps_the_index_for_the_filtered_list() {
        assert_eq!(selected("", 0).map(|spec| spec.id), Some("client.reload"));
        assert_eq!(selected("", 1).map(|spec| spec.id), Some("voice.toggle"));
        assert_eq!(selected("", 2).map(|spec| spec.id), Some("voice.read"));
        assert_eq!(selected("", 3).map(|spec| spec.id), Some("voice.choose"));
        assert_eq!(selected("", 4).map(|spec| spec.id), Some("composer.clear"));
        assert_eq!(selected("", 5).map(|spec| spec.id), Some("composer.input"));
        assert_eq!(selected("", 99).map(|spec| spec.id), Some("composer.input"));
        assert_eq!(
            selected("reload", 5).map(|spec| spec.id),
            Some("client.reload")
        );
        assert_eq!(selected("read", 0).map(|spec| spec.id), Some("voice.read"));
        assert_eq!(selected("aloud", 0).map(|spec| spec.id), Some("voice.read"));
        // "aloud" also matches voice.choose's description, so a clamped
        // out-of-range index lands on the last match.
        assert_eq!(
            selected("aloud", 99).map(|spec| spec.id),
            Some("voice.choose")
        );
        assert_eq!(
            selected("choose", 0).map(|spec| spec.id),
            Some("voice.choose")
        );
        assert_eq!(
            selected("composer", 0).map(|spec| spec.id),
            Some("composer.clear")
        );
        assert_eq!(
            selected("composer", 1).map(|spec| spec.id),
            Some("voice.toggle")
        );
        assert_eq!(
            selected("composer", 99).map(|spec| spec.id),
            Some("composer.input")
        );
        assert_eq!(selected("zzzz", 0), None);
    }
}
