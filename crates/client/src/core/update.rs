//! Pure updater presentation state and decisions.
//!
//! The imperative shell runs the updater service (feed checks, verified download,
//! staged replacement) and feeds snapshots in as [`crate::core::state::ServerMsg`].
//! Everything here decides what the UI shows and which effect a click requests.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdatePhase {
    /// No updater runs in this build or install (source checkout, headless, package-managed).
    Disabled,
    Idle,
    Checking,
    Downloading,
    UpToDate,
    /// Another process already placed this version on disk.
    Installed(String),
    /// A verified update is staged and ready to install on restart.
    Ready(String),
    /// This install cannot self-replace; offer the download instead.
    DownloadRequired(String),
    Installing(String),
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateState {
    pub phase: UpdatePhase,
    pub current_version: String,
    pub target_version: Option<String>,
    pub progress_percent: Option<u8>,
    pub error: Option<String>,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            phase: UpdatePhase::Disabled,
            current_version: String::new(),
            target_version: None,
            progress_percent: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateTone {
    Faint,
    Accent,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateProblem {
    #[default]
    None,
    CheckFailed,
    ApplyFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateAction {
    None,
    Check,
    Install,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateChip {
    pub label: String,
    pub tone: UpdateTone,
    pub action: UpdateAction,
}

fn version_chip(current: &str) -> UpdateChip {
    let label = if current.is_empty() {
        "Check updates".to_owned()
    } else {
        format!("v{current}")
    };
    UpdateChip {
        label,
        tone: UpdateTone::Faint,
        action: UpdateAction::Check,
    }
}

/// What the top bar shows for updates, and what clicking it does.
///
/// Mirrors OpenCode Desktop's titlebar update pill: only actionable states
/// (ready / download required / in progress) are prominent; the resting state is
/// the running version, which acts as a manual "check for updates" control.
pub fn update_chip(
    state: &UpdateState,
    manual_check_pending: bool,
    problem: UpdateProblem,
) -> Option<UpdateChip> {
    use UpdatePhase::*;
    if matches!(state.phase, Disabled) {
        return None;
    }
    match problem {
        UpdateProblem::CheckFailed => {
            return Some(UpdateChip {
                label: "Update check failed · Retry".to_owned(),
                tone: UpdateTone::Error,
                action: UpdateAction::Check,
            });
        }
        UpdateProblem::ApplyFailed => {
            return Some(UpdateChip {
                label: "Update failed · Retry".to_owned(),
                tone: UpdateTone::Error,
                action: UpdateAction::Check,
            });
        }
        UpdateProblem::None => {}
    }
    match &state.phase {
        Disabled => None,
        Idle => Some(version_chip(&state.current_version)),
        Checking if manual_check_pending => Some(UpdateChip {
            label: "Checking for updates…".to_owned(),
            tone: UpdateTone::Faint,
            action: UpdateAction::None,
        }),
        Checking => Some(version_chip(&state.current_version)),
        Downloading => {
            let percent = state.progress_percent.unwrap_or(0);
            let label = match &state.target_version {
                Some(version) if !version.is_empty() => {
                    format!("Updating {version} · {percent}%")
                }
                _ => format!("Updating… · {percent}%"),
            };
            Some(UpdateChip {
                label,
                tone: UpdateTone::Accent,
                action: UpdateAction::None,
            })
        }
        UpToDate => Some(UpdateChip {
            label: "Up to date".to_owned(),
            tone: UpdateTone::Faint,
            action: UpdateAction::Check,
        }),
        Installed(version) => Some(UpdateChip {
            label: format!("Update {version} installed · Restart"),
            tone: UpdateTone::Accent,
            action: UpdateAction::None,
        }),
        Ready(version) => Some(UpdateChip {
            label: format!("Update {version} · Restart"),
            tone: UpdateTone::Accent,
            action: UpdateAction::Install,
        }),
        DownloadRequired(version) => Some(UpdateChip {
            label: format!("Download {version}"),
            tone: UpdateTone::Accent,
            action: UpdateAction::Install,
        }),
        Installing(version) => Some(UpdateChip {
            label: format!("Installing {version}…"),
            tone: UpdateTone::Accent,
            action: UpdateAction::None,
        }),
        Error(_) => Some(version_chip(&state.current_version)),
    }
}

/// Small non-clickable build badge for local non-stable builds when the updater
/// is intentionally disabled (`v0.1.0 · dev`), so dev and release builds are
/// visibly distinguishable.
pub fn build_badge(channel: &str, version: &str) -> Option<UpdateChip> {
    if version.is_empty() || channel.is_empty() || channel == "stable" {
        return None;
    }
    Some(UpdateChip {
        label: format!("v{version} · {channel}"),
        tone: UpdateTone::Faint,
        action: UpdateAction::None,
    })
}

/// Prominent floating update button shown in the corner only after the
/// updater actually detects/stages a newer version (or is downloading/installing
/// it). Idle/checking/error states stay out of the way in the top bar.
pub fn corner_update_button(state: &UpdateState) -> Option<UpdateChip> {
    use UpdatePhase::*;
    match &state.phase {
        Ready(version) => Some(UpdateChip {
            label: format!("Update to {version} · Restart"),
            tone: UpdateTone::Accent,
            action: UpdateAction::Install,
        }),
        DownloadRequired(version) => Some(UpdateChip {
            label: format!("Download update {version}"),
            tone: UpdateTone::Accent,
            action: UpdateAction::Install,
        }),
        Downloading => {
            let percent = state.progress_percent.unwrap_or(0);
            Some(UpdateChip {
                label: format!("Downloading update · {percent}%"),
                tone: UpdateTone::Accent,
                action: UpdateAction::None,
            })
        }
        Installing(version) => Some(UpdateChip {
            label: format!("Installing {version}…"),
            tone: UpdateTone::Accent,
            action: UpdateAction::None,
        }),
        Disabled | Idle | Checking | UpToDate | Installed(_) | Error(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use UpdatePhase::*;

    fn state(phase: UpdatePhase) -> UpdateState {
        UpdateState {
            phase,
            current_version: "0.1.0".to_owned(),
            target_version: None,
            progress_percent: None,
            error: None,
        }
    }

    #[test]
    fn disabled_shows_nothing_and_idle_offers_version_check() {
        assert_eq!(
            update_chip(&state(Disabled), false, UpdateProblem::None),
            None
        );
        let chip = update_chip(&state(Idle), false, UpdateProblem::None).unwrap();
        assert_eq!(chip.label, "v0.1.0");
        assert_eq!(chip.tone, UpdateTone::Faint);
        assert_eq!(chip.action, UpdateAction::Check);
    }

    #[test]
    fn ready_and_download_required_are_prominent_install_actions() {
        let ready = update_chip(&state(Ready("0.2.0".into())), false, UpdateProblem::None).unwrap();
        assert_eq!(ready.label, "Update 0.2.0 · Restart");
        assert_eq!(ready.tone, UpdateTone::Accent);
        assert_eq!(ready.action, UpdateAction::Install);

        let download = update_chip(
            &state(DownloadRequired("0.2.0".into())),
            false,
            UpdateProblem::None,
        )
        .unwrap();
        assert_eq!(download.label, "Download 0.2.0");
        assert_eq!(download.action, UpdateAction::Install);
    }

    #[test]
    fn progress_is_visible_and_not_clickable() {
        let mut downloading = state(Downloading);
        downloading.target_version = Some("0.2.0".into());
        downloading.progress_percent = Some(42);
        let chip = update_chip(&downloading, false, UpdateProblem::None).unwrap();
        assert_eq!(chip.label, "Updating 0.2.0 · 42%");
        assert_eq!(chip.action, UpdateAction::None);

        let installing = update_chip(
            &state(Installing("0.2.0".into())),
            false,
            UpdateProblem::None,
        )
        .unwrap();
        assert_eq!(installing.label, "Installing 0.2.0…");
        assert_eq!(installing.action, UpdateAction::None);
    }

    #[test]
    fn manual_check_is_only_emphasized_while_pending() {
        let checking = state(Checking);
        assert_eq!(
            update_chip(&checking, false, UpdateProblem::None)
                .unwrap()
                .label,
            "v0.1.0"
        );
        let manual = update_chip(&checking, true, UpdateProblem::None).unwrap();
        assert_eq!(manual.label, "Checking for updates…");
        assert_eq!(manual.action, UpdateAction::None);
    }

    #[test]
    fn automatic_errors_fall_back_to_version_chip() {
        let chip =
            update_chip(&state(Error("offline".into())), false, UpdateProblem::None).unwrap();
        assert_eq!(chip.label, "v0.1.0");
        assert_eq!(chip.action, UpdateAction::Check);
    }

    #[test]
    fn manual_problems_stay_in_the_top_bar_as_retry() {
        let check = update_chip(
            &state(Error("404".into())),
            false,
            UpdateProblem::CheckFailed,
        )
        .unwrap();
        assert_eq!(check.label, "Update check failed · Retry");
        assert_eq!(check.tone, UpdateTone::Error);
        assert_eq!(check.action, UpdateAction::Check);

        let apply = update_chip(&state(Idle), false, UpdateProblem::ApplyFailed).unwrap();
        assert_eq!(apply.label, "Update failed · Retry");
        assert_eq!(apply.action, UpdateAction::Check);
    }

    #[test]
    fn local_dev_builds_get_a_non_clickable_badge() {
        let badge = build_badge("dev", "0.1.0").unwrap();
        assert_eq!(badge.label, "v0.1.0 · dev");
        assert_eq!(badge.action, UpdateAction::None);
        assert_eq!(build_badge("stable", "0.1.1"), None);
        assert_eq!(build_badge("", "0.1.0"), None);
    }

    #[test]
    fn corner_button_appears_only_when_an_update_is_detected() {
        for phase in [Disabled, Idle, Checking, UpToDate, Error("x".into())] {
            assert_eq!(corner_update_button(&state(phase)), None);
        }
        let ready = corner_update_button(&state(Ready("0.2.0".into()))).unwrap();
        assert_eq!(ready.label, "Update to 0.2.0 · Restart");
        assert_eq!(ready.action, UpdateAction::Install);

        let download = corner_update_button(&state(DownloadRequired("0.2.0".into()))).unwrap();
        assert_eq!(download.action, UpdateAction::Install);

        let mut downloading = state(Downloading);
        downloading.progress_percent = Some(37);
        let progress = corner_update_button(&downloading).unwrap();
        assert_eq!(progress.label, "Downloading update · 37%");
        assert_eq!(progress.action, UpdateAction::None);

        let installing = corner_update_button(&state(Installing("0.2.0".into()))).unwrap();
        assert_eq!(installing.label, "Installing 0.2.0…");
        assert_eq!(installing.action, UpdateAction::None);
    }
}
