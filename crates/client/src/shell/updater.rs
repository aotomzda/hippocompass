//! Imperative updater shell.
//!
//! Mirrors OpenCode Desktop's self-update path: the client runs Rune's
//! `rune-update` background service (the same updater crate OpenCode ships),
//! which checks a signed-manifest-style release feed, downloads a verified
//! `.tar.zst`, stages it beside the install, and hands off to an out-of-process
//! `--apply-update` helper that atomically swaps the install and relaunches.
//!
//! All pure presentation rules live in [`crate::core::update`]; this module
//! owns configuration, feed/transport/store wiring, platform selection, and
//! the early CLI hooks (`--version`, `--install-linux`, `--uninstall-linux`,
//! `--apply-update`) installed by `main`.

use std::path::PathBuf;

#[cfg(not(target_os = "linux"))]
use crate::core::update::UpdateState;

/// Build version injected at release build time; defaults to the crate version.
pub fn version() -> &'static str {
    match option_env!("HIPPOCOMPASS_VERSION") {
        Some(v) if !v.is_empty() => v,
        _ => env!("CARGO_PKG_VERSION"),
    }
}

/// Build channel: official release builds get `HIPPOCOMPASS_BUILD_CHANNEL=stable`
/// from `packaging/build-client-release.sh`; every local build defaults to `dev`
/// and is not eligible for stable GitHub auto-updates.
pub fn build_channel() -> &'static str {
    match option_env!("HIPPOCOMPASS_BUILD_CHANNEL") {
        Some(channel) if !channel.is_empty() => channel,
        _ => "dev",
    }
}

pub fn version_banner() -> String {
    format!("hippocompass {} ({})", version(), build_channel())
}

fn autoupdate_disabled() -> bool {
    std::env::var("HIPPOCOMPASS_DISABLE_AUTOUPDATE")
        .ok()
        .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

/// Data directory shared with the rest of the client (`HIPPOCOMPASS_DATA_DIR`,
/// `$XDG_DATA_HOME/hippocompass`, or `~/.local/share/hippocompass`).
pub(crate) fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("HIPPOCOMPASS_DATA_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }
    if let Ok(dir) = std::env::var("XDG_DATA_HOME")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir).join("hippocompass");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_owned());
    PathBuf::from(home).join(".local/share/hippocompass")
}

fn updates_dir() -> PathBuf {
    data_dir().join("updates")
}

fn store_path() -> PathBuf {
    updates_dir().join("store.json")
}

fn initial_delay() -> std::time::Duration {
    std::env::var("HIPPOCOMPASS_UPDATE_INITIAL_DELAY_MS")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(std::time::Duration::from_millis)
        .unwrap_or(std::time::Duration::from_secs(10))
}

/// Early CLI hook for build identity and the updater's helper/installer modes.
/// Returns `true` when `main` should exit without starting the Rune app.
pub fn handle_cli() -> bool {
    let first = std::env::args().nth(1);
    match first.as_deref() {
        Some("--version") => {
            println!("{}", version_banner());
            true
        }
        Some("--apply-update") | Some("--install-linux") | Some("--uninstall-linux") => {
            #[cfg(target_os = "linux")]
            {
                use rune_update::apply::{ApplyHostConfig, run_if_asked_with};
                run_if_asked_with(
                    ApplyHostConfig::new(|| Some(data_dir()))
                        .with_linux(|| imp::build_linux_config(&imp::build_config())),
                );
            }
            // `apply::run_if_asked_with` exits for helper/installer modes.
            true
        }
        _ => false,
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::sync::Arc;
    use std::time::Duration;

    use rune::{Tx, Waker};
    use rune_update::config::UpdaterConfig;
    use rune_update::engine::UpdateEngine;
    use rune_update::feed::{Feed, StaticJsonFeed};
    use rune_update::hooks::UpdateHooks;
    use rune_update::linux::{Linux, LinuxUpdateConfig};
    use rune_update::machine::View;
    use rune_update::model::BuildChannel;
    use rune_update::platform::Platform;
    use rune_update::service::{QuitDecision, QuitRequester, Snapshot, Ticket, UpdaterService};
    use rune_update::store::{FileUpdateStore, UpdateStore};
    use rune_update::transport::{Transport, UreqTransport};
    use rune_update::trust::{SignatureMode, TrustPolicy};

    use super::{
        autoupdate_disabled, build_channel, initial_delay, store_path, updates_dir, version,
    };
    use crate::core::update::{UpdatePhase, UpdateState};

    /// GitHub repository whose `latest` release publishes `latest.json` and the
    /// platform `.tar.zst`.
    const RELEASE_OWNER: &str = "aotomzda";
    const RELEASE_REPO: &str = "hippocompass";
    const FEED_ENV: &str = "HIPPOCOMPASS_UPDATE_FEED";
    const PACKAGE_NAME: &str = "hippocompass";
    const APP_SLUG: &str = "hippocompass";
    const BUNDLE_ID: &str = "com.hippocompass.desktop";
    const BANNER_PREFIX: &str = "hippocompass";
    const MANAGED_MARKER: &str = "X-Hippocompass-Managed=true";

    struct HippoUpdateHooks;

    impl UpdateHooks for HippoUpdateHooks {
        fn on_log(&self, is_error: bool, msg: &str) {
            if is_error {
                eprintln!("hippocompass updater: {msg}");
            } else {
                eprintln!("hippocompass updater: {msg}");
            }
        }
    }

    pub(super) fn build_config() -> UpdaterConfig {
        let version = version();
        let channel = BuildChannel::parse(build_channel());
        let mut cfg = UpdaterConfig::new("Hippocompass", version)
            .with_channels(channel, channel.default_feed_channel())
            .with_helper_prefix("hippocompass-update-helper-")
            .with_user_agent(format!("hippocompass/{version}/client"))
            .with_manifest_timeout(Duration::from_secs(30))
            .with_trust(TrustPolicy {
                signature_mode: SignatureMode::Disabled,
                ..TrustPolicy::default()
            });
        cfg.app_slug = APP_SLUG.to_owned();
        cfg.bundle_id = BUNDLE_ID.to_owned();
        cfg.updates_dir = Some(updates_dir());
        cfg.initial_delay = initial_delay();
        cfg.check_interval = Duration::from_secs(600);
        cfg.auto_check = true;
        cfg.auto_install_on_ready = std::env::var("HIPPOCOMPASS_UPDATE_AUTO_INSTALL_ON_READY")
            .ok()
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        cfg.install_on_quit = false;
        cfg.gui_exe_names = vec![PACKAGE_NAME.to_owned()];
        cfg.excluded_sibling_binaries = vec!["hippocompass-server".to_owned()];
        cfg
    }

    pub(super) fn build_linux_config(cfg: &UpdaterConfig) -> LinuxUpdateConfig {
        let mut linux = LinuxUpdateConfig::from_updater(cfg)
            .with_package_name(PACKAGE_NAME)
            .with_wm_class(PACKAGE_NAME)
            .with_url_scheme(PACKAGE_NAME)
            .with_stage_root_prefix(PACKAGE_NAME)
            .with_version_banner_prefix(BANNER_PREFIX)
            .with_managed_desktop_marker(MANAGED_MARKER)
            .with_forbidden_data_dir(PACKAGE_NAME)
            .with_allow_local_channel(true);
        if cfg.build_channel != BuildChannel::Local {
            linux = linux.with_build_channel_name(cfg.build_channel.as_str());
        }
        linux
    }

    fn feed_override() -> Option<String> {
        std::env::var(FEED_ENV)
            .ok()
            .map(|url| url.trim().to_owned())
            .filter(|url| !url.is_empty())
    }

    fn build_feed() -> Arc<dyn Feed> {
        let channel = build_channel();
        let (url, id) = match feed_override() {
            Some(url) => (url, "hippocompass-manifest"),
            None => (
                format!(
                    "https://github.com/{RELEASE_OWNER}/{RELEASE_REPO}/releases/latest/download/latest.json"
                ),
                "github-releases",
            ),
        };
        // Reject cross-channel manifests (for example a stable release offered
        // to a local dev build).
        Arc::new(
            StaticJsonFeed::new(url)
                .with_id(id)
                .with_expected_identity(APP_SLUG, "client", channel),
        )
    }

    fn make_platform() -> Option<Arc<dyn Platform>> {
        let exe = std::env::current_exe().ok()?;
        let cfg = build_config();
        let feed = build_feed();
        let transport: Arc<dyn Transport> = Arc::new(UreqTransport::new());
        let store: Arc<dyn UpdateStore> = Arc::new(FileUpdateStore::new(store_path()));
        let hooks: Arc<dyn UpdateHooks> = Arc::new(HippoUpdateHooks);
        let engine = Arc::new(UpdateEngine::new(cfg.clone(), feed, transport, store));
        let linux = build_linux_config(&cfg);
        Linux::with_engine(&exe, linux, engine, hooks)
            .map(|platform| Arc::new(platform) as Arc<dyn Platform>)
    }

    fn map_snapshot(snapshot: &Snapshot) -> UpdateState {
        let (phase, target_version, error) = match &snapshot.state {
            View::Starting | View::Idle => (UpdatePhase::Idle, None, None),
            View::Disabled => (UpdatePhase::Disabled, None, None),
            View::Checking => (UpdatePhase::Checking, None, None),
            View::Downloading(version) => (UpdatePhase::Downloading, Some(version.clone()), None),
            View::UpToDate => (UpdatePhase::UpToDate, None, None),
            View::Installed(version) => (
                UpdatePhase::Installed(version.clone()),
                Some(version.clone()),
                None,
            ),
            View::Ready(version) => (
                UpdatePhase::Ready(version.clone()),
                Some(version.clone()),
                None,
            ),
            View::DownloadRequired(version) => (
                UpdatePhase::DownloadRequired(version.clone()),
                Some(version.clone()),
                None,
            ),
            View::Installing(version) => (
                UpdatePhase::Installing(version.clone()),
                Some(version.clone()),
                None,
            ),
            View::Error(message) => (
                UpdatePhase::Error(message.clone()),
                None,
                Some(message.clone()),
            ),
        };
        let progress_percent = snapshot
            .progress
            .and_then(|progress| progress.fraction())
            .map(|fraction| (fraction * 100.0).floor().clamp(0.0, 100.0) as u8);
        UpdateState {
            phase,
            current_version: snapshot.version.clone(),
            target_version,
            progress_percent,
            error,
        }
    }

    pub struct UpdaterHandle {
        service: UpdaterService,
        pending_check: Option<Ticket>,
        pending_install: Option<Ticket>,
        last_state: UpdateState,
    }

    impl UpdaterHandle {
        pub fn start(waker: Waker) -> Option<Self> {
            if rune::is_headless()
                || autoupdate_disabled()
                || (build_channel() != "stable" && feed_override().is_none())
            {
                return None;
            }
            let cfg = build_config();
            let store: Arc<dyn UpdateStore> = Arc::new(FileUpdateStore::new(store_path()));
            // The Rune client has no multi-window unsaved state, so quit consent is
            // immediate (OpenCode's equivalent of its no-window-handle path). The
            // actual process quit still goes through `poll` -> `tx.quit()` after
            // the platform hands off to the detached `--apply-update` helper.
            let quit_requester: QuitRequester =
                Arc::new(|_attempt, reply| reply(QuitDecision::Approved));
            let service = UpdaterService::start(
                &cfg,
                Box::new(make_platform),
                Some(store),
                Some(Arc::new(HippoUpdateHooks)),
                Some(quit_requester),
                Some(waker),
            );
            // Start from our default (`Disabled`) so the first poll publishes
            // the service's initial `Idle`/`Disabled` snapshot to the UI.
            Some(Self {
                service,
                pending_check: None,
                pending_install: None,
                last_state: UpdateState::default(),
            })
        }

        pub fn check(&mut self) {
            if self.pending_check.is_none() {
                self.pending_check = Some(self.service.check());
            }
        }

        pub fn install(&mut self) {
            if self.pending_install.is_none() {
                self.pending_install = Some(self.service.install());
            }
        }

        pub fn poll(&mut self, tx: &mut Tx) -> UpdaterPoll {
            self.service.set_app_focused(true);
            let _changed = self.service.poll();
            let quit = self.service.take_handoff_quit();
            let relaunch = self.service.relaunches();
            let apply_error = self.service.take_apply_error();

            if let Some(ticket) = self.pending_check
                && self.service.take_answer(ticket).is_some()
            {
                self.pending_check = None;
            }
            if let Some(ticket) = self.pending_install
                && self.service.take_answer(ticket).is_some()
            {
                self.pending_install = None;
            }

            if quit {
                if relaunch {
                    tx.relaunch();
                } else {
                    tx.quit();
                }
            }

            let state = map_snapshot(self.service.snapshot());
            let changed = state != self.last_state;
            if changed {
                self.last_state = state.clone();
            }
            UpdaterPoll {
                state: changed.then_some(state),
                apply_error,
                handoff_quit: quit,
            }
        }
    }

    pub struct UpdaterPoll {
        pub state: Option<UpdateState>,
        pub apply_error: Option<String>,
        pub handoff_quit: bool,
    }
}

#[cfg(target_os = "linux")]
pub use imp::UpdaterHandle;

#[cfg(not(target_os = "linux"))]
pub struct UpdaterPoll {
    pub state: Option<UpdateState>,
    pub apply_error: Option<String>,
    pub handoff_quit: bool,
}

#[cfg(not(target_os = "linux"))]
pub struct UpdaterHandle;

#[cfg(not(target_os = "linux"))]
impl UpdaterHandle {
    pub fn start(_waker: rune::Waker) -> Option<Self> {
        None
    }

    pub fn check(&mut self) {}

    pub fn install(&mut self) {}

    pub fn poll(&mut self, _tx: &mut rune::Tx) -> UpdaterPoll {
        UpdaterPoll {
            state: None,
            apply_error: None,
            handoff_quit: false,
        }
    }
}
