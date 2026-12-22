//! Optional mounted content unit: one host-owned PsychoScript VM plus hot reload,
//! config signal delivery, and the M1 lifecycle subset (driven by its host Content node).
//!
//! Lifecycle (deliberately small; the host does not use `ScriptOptions::start`):
//!
//! 1. `Script::with_options("content", sources, options)` compiles/starts the entry module.
//!    `ScriptOptions::setup` runs on every VM boot (initial load and every reload) and only
//!    registers host capabilities/signals/functions; it never runs user lifecycle code or
//!    timers.
//! 2. `ContentUnit::load` constructs the VM without auto-running `enter`/`ready`. The owning
//!    `Content` node in `RootScene` drives lifecycle: node enter invokes optional script
//!    `enter`, node ready invokes optional script `ready`, and node exit/detach/unmount
//!    invokes optional script `exit` once. `ErrorKind::Missing` is a no-op; other errors are
//!    logged without panicking.
//! 3. File changes are detected by the host (`Script::watch` is not enabled): each poll
//!    reads `Sources::from_dir` and compares it with the last attempted snapshot. On a
//!    change `Script::reload` swaps the VM; `Script::reload` itself carries
//!    `saveHotState()` into `loadHotState(saved)` and disposes the old VM. A successful
//!    reload removes controller nodes owned by this content node (bottom-up exit) before
//!    rerunning `enter` then `ready`. A failed reload logs the error and leaves the old VM,
//!    sources, and owned controllers alive; the bad snapshot is not retried until the
//!    directory contents change again.
//! 4. On explicit unmount/shutdown (and content node detach, never on reload), owned
//!    controller nodes across the tree are removed before the host invokes optional `exit`
//!    once.
//! 5. The RootScene per-frame node poll advances due script tasks and timers through
//!    `Script::poll` each frame (no separate user tick export in M1); an idle script never
//!    enters its VM.
//!
//! Deferred from M1 (not implemented here): pause/resume, fixed-step ticking, children
//! worlds, and `Script::watch` watchers. Native content UI is rendered under the host
//! camera transform; the host view renders via `Script::render_fn` so camera-only changes
//! hit the script surface memo without entering the VM.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use rune::{Cx, El, Tx, Waker};
use rune_psychoscript::{
    Data, ErrorKind, JsFn, LogLevel, LogLine, Metrics, Script, ScriptError, ScriptOptions, Sources,
};

use crate::camera::CameraHandle;
use crate::capabilities::{self, CONFIG_CHANGED_SIGNAL};
use crate::config::{ConfigStore, LogBuffer};
use crate::scene::{NodeId, RootScene, SceneHandle};

/// Script name used for the mounted content VM.
pub const CONTENT_NAME: &str = "content";

/// Host-side source polling interval requested through `Tx::wake_after` while content is
/// mounted, so a real window notices file edits while idle. Headless tests drive frames/poll
/// directly and the poll never enters the VM when nothing changed.
pub const WATCH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(200);

/// One mounted content unit held by a `Content` node in `RootScene`.
pub struct ContentUnit {
    source_dir: PathBuf,
    /// Owner `Content` node id in `RootScene` (preassigned before load).
    owner_node: NodeId,
    /// Weak scene handle for controller cleanup on successful reload/unmount.
    weak_scene: Weak<RefCell<RootScene>>,
    script: Script,
    last_sources: RefCell<Sources>,
    last_scan_error: RefCell<Option<String>>,
    reloads: Cell<u64>,
    /// Last `Script::metrics().reloads` value accounted for by the host (host-triggered or
    /// framework error-card reloads).
    observed_script_reloads: Cell<u64>,
    /// Whether the script currently has a running VM whose lifecycle exports are active.
    script_live: Cell<bool>,
    exited: Cell<bool>,
    /// Whether the last rendered surface is Rune's built-in error card.
    surface_error: Cell<bool>,
    /// Cached entry-module `render` function for the current VM id (avoids pinning a new
    /// root on every memo-hit camera frame while still refreshing after a reload).
    render_fn: RefCell<Option<(u64, JsFn)>>,
    logs: LogBuffer,
    suppress_log: Rc<RefCell<Option<String>>>,
}

impl ContentUnit {
    /// Construct and start a content unit from `source_dir` without auto-running `enter`/
    /// `ready` (the owning Content node lifecycle drives those). `owner_node` is the
    /// preassigned Content node id and `weak_scene` lets successful reloads/unmount remove
    /// controller nodes owned by this content. On compile failure the unit still exists and
    /// renders the script error card; a later fixed source reloads it.
    pub fn load(
        source_dir: impl Into<PathBuf>,
        owner_node: NodeId,
        weak_scene: Weak<RefCell<RootScene>>,
        camera: Rc<CameraHandle>,
        config: Rc<ConfigStore>,
        logs: LogBuffer,
    ) -> Self {
        let source_dir = source_dir.into();
        let suppress_log = Rc::new(RefCell::new(None::<String>));
        let on_log_suppress = Rc::clone(&suppress_log);
        let on_log_logs = Rc::clone(&logs);
        let setup_camera = Rc::clone(&camera);
        let setup_config = Rc::clone(&config);
        let options = ScriptOptions::new()
            .setup(move |host| capabilities::register(host, &setup_camera, &setup_config))
            .on_log(move |_level: LogLevel, message: &str| {
                if on_log_suppress.borrow().as_deref() == Some(message) {
                    return;
                }
                on_log_logs.borrow_mut().push(message.to_owned());
            });

        let (sources, scan_error) = match Sources::from_dir(&source_dir) {
            Ok(sources) => (sources, None),
            Err(error) => {
                let message = format!(
                    "hippocompass-host: could not read content directory {}: {error}",
                    source_dir.display()
                );
                logs.borrow_mut().push(message.clone());
                (Sources::new(), Some(message))
            }
        };
        let script = Script::with_options(CONTENT_NAME, sources.clone(), options);
        let observed_script_reloads = script.metrics().reloads;
        let start_error = script.error();
        let surface_error = start_error.is_some();
        if let Some(error) = &start_error {
            logs.borrow_mut().push(format!(
                "hippocompass-host: content failed to start from {}: {}",
                source_dir.display(),
                error.summary()
            ));
        }
        Self {
            source_dir,
            owner_node,
            weak_scene,
            script,
            last_sources: RefCell::new(sources),
            last_scan_error: RefCell::new(scan_error),
            reloads: Cell::new(0),
            observed_script_reloads: Cell::new(observed_script_reloads),
            script_live: Cell::new(start_error.is_none()),
            exited: Cell::new(false),
            surface_error: Cell::new(surface_error),
            render_fn: RefCell::new(None),
            logs,
            suppress_log,
        }
    }

    /// Owner `Content` node id in `RootScene`.
    pub fn owner_node_id(&self) -> NodeId {
        self.owner_node
    }

    /// Node enter lifecycle: run script `enter` if the VM is live.
    pub(crate) fn enter_node(&self) {
        self.exited.set(false);
        if self.script_live.get() {
            self.call_optional("enter");
        }
    }

    /// Node ready lifecycle: run script `ready` if the VM is live.
    pub(crate) fn ready_node(&self) {
        if self.script_live.get() {
            self.call_optional("ready");
        }
    }

    /// Node exit lifecycle: run script `exit` once per mount if the VM is live.
    pub(crate) fn exit_node(&self) {
        if self.exited.replace(true) {
            return;
        }
        if self.script_live.get() {
            self.call_optional("exit");
        }
    }

    /// Source directory watched for hot reload.
    pub fn source_dir(&self) -> &Path {
        &self.source_dir
    }

    /// Current compile/start error, if the VM is in the error-card state.
    pub fn error(&self) -> Option<ScriptError> {
        self.script.error()
    }

    /// Script execution metrics (VM entries, renders, reloads, last reload timing).
    pub fn metrics(&self) -> Metrics {
        self.script.metrics()
    }

    /// Number of VM entries made by this content script.
    pub fn vm_calls(&self) -> u64 {
        self.script.metrics().vm_calls
    }

    /// Number of successful reloads since mount (host-triggered or framework error-card
    /// reloads; initial load excluded).
    pub fn reload_count(&self) -> u64 {
        self.reloads.get()
    }

    /// The script's own retained log lines, excluding internal no-op diagnostics for absent
    /// optional lifecycle exports (`enter`/`ready`/`exit`).
    pub fn log(&self) -> Vec<LogLine> {
        self.script
            .log()
            .into_iter()
            .filter(|line| {
                !(line.level == LogLevel::Error && is_missing_optional_export(&line.message))
            })
            .collect()
    }

    /// Host-side log lines collected for this content (shared with `State::logs`).
    pub fn logs(&self) -> Vec<String> {
        self.logs.borrow().clone()
    }

    /// Last-attempted/current source snapshot.
    pub fn sources(&self) -> Sources {
        self.script.sources()
    }

    /// Invoke a script export synchronously (test/helper access).
    pub fn query(
        &self,
        name: &str,
        args: impl IntoIterator<Item = Data>,
    ) -> Result<Data, ScriptError> {
        self.script.query(name, args)
    }

    /// Render the entry module's `render(view)` surface, returning Rune's built-in error
    /// card and recording that status from the actual `Script::render_fn` result. Healthy
    /// renders that merely log errors (for example `console.error`, or a `virtualList` row
    /// that renders an inline row error) still return `Ok(Some(el))` and remain world-space
    /// content; no log-delta heuristics are used, and memo-hit frames always refresh the
    /// recorded status.
    pub fn view<S: 'static>(&self, cx: &Cx<S>) -> El {
        let dark = cx.system_dark();
        let reduced = cx.is_reduced_motion();
        self.script.set_reduced_motion(reduced);
        let root_key = format!("{}render", self.script.memo_prefix());

        if let Some(error) = self.script.error() {
            self.surface_error.set(true);
            return self
                .script
                .error_card::<S>(&error, dark)
                .key(root_key.as_str());
        }
        let Some(vm_id) = self.script.vm_id() else {
            let error = ScriptError::new(ErrorKind::Missing, "the script isn't running");
            self.surface_error.set(true);
            return self
                .script
                .error_card::<S>(&error, dark)
                .key(root_key.as_str());
        };
        let cached = {
            let slot = self.render_fn.borrow();
            match slot.as_ref() {
                Some((id, function)) if *id == vm_id => Some(function.clone()),
                _ => None,
            }
        };
        let render_fn = if let Some(function) = cached {
            function
        } else {
            let fetched = self.script.module().and_then(|module| {
                self.script
                    .with_ctx(|ctx| module.get_fn(ctx, "render"))
                    .flatten()
            });
            let Some(function) = fetched else {
                let entry = self.script.sources().entry_path().to_owned();
                let error = ScriptError::new(
                    ErrorKind::Missing,
                    format!("{entry} exports no render function"),
                );
                self.surface_error.set(true);
                return self
                    .script
                    .error_card::<S>(&error, dark)
                    .key(root_key.as_str());
            };
            *self.render_fn.borrow_mut() = Some((vm_id, function.clone()));
            function
        };
        match self
            .script
            .render_fn::<S>("render", self.script.version(), dark, &render_fn, &[])
        {
            Ok(Some(el)) => {
                self.surface_error.set(false);
                el
            }
            Ok(None) => {
                self.surface_error.set(false);
                rune::el().key(root_key.as_str())
            }
            Err(error) => {
                self.surface_error.set(true);
                self.script
                    .error_card::<S>(&error, dark)
                    .key(root_key.as_str())
            }
        }
    }

    /// Whether the most recently rendered surface is Rune's built-in error card.
    pub fn surface_is_error(&self) -> bool {
        self.surface_error.get()
    }

    /// Attach the app waker used by async tasks / reload wakeups.
    pub fn set_waker(&self, waker: Waker) {
        self.script.set_waker(waker);
    }

    /// Advance due script tasks/timers for this frame and reconcile any framework-initiated
    /// reload (for example the built-in error card's Reload button) so lifecycle state and
    /// counters stay in sync.
    pub fn poll_script(&self, now: f64, tx: &mut Tx) -> bool {
        // Reconcile framework error-card reloads before advancing timers/tasks so a reloaded
        // module's enter/ready run before timers or microtasks scheduled during its top-level
        // evaluation are polled.
        let reconciled = self.reconcile_script_reloads();
        let changed = self.script.poll(now, tx);
        reconciled || changed
    }

    /// Deliver a valid config snapshot to the mounted script's `config-changed` signal.
    pub fn fire_config_changed(&self, value: &serde_json::Value) -> bool {
        self.script
            .fire(CONFIG_CHANGED_SIGNAL, [Data::from_json(value)])
    }

    /// Re-read the script directory once. When its files differ from the last attempted
    /// snapshot, attempt a hot reload (which carries hot state and disposes the old VM).
    /// Returns true only when a reload succeeded and the rendered content may change.
    pub fn poll_sources(&self) -> bool {
        let changed = self.reconcile_script_reloads();
        let Some(sources) = self.scan_sources() else {
            return changed;
        };
        // Record the attempted snapshot before reloading so a failing snapshot is not
        // retried every poll; the next distinct file change can recover.
        *self.last_sources.borrow_mut() = sources.clone();
        match self.script.reload(sources) {
            Ok(_) => {
                let after = self.script.metrics().reloads;
                self.observed_script_reloads.set(after);
                self.reloads.set(self.reloads.get().saturating_add(1));
                self.script_live.set(true);
                self.exited.set(false);
                self.cleanup_owned_controllers();
                self.call_optional("enter");
                self.call_optional("ready");
                true
            }
            Err(error) => {
                let message = format!(
                    "hippocompass-host: content reload failed for {}: {}",
                    self.source_dir.display(),
                    error.summary()
                );
                self.push_error(message);
                changed
            }
        }
    }

    /// Explicit unmount/shutdown: invoke optional `exit` once. Never called on reload.
    pub fn unmount(&self) {
        self.exit_node();
    }

    /// Remove controller nodes owned by this content across the scene and controller
    /// descendants under its Content node (bottom-up exit).
    fn cleanup_owned_controllers(&self) {
        if let Some(scene) = SceneHandle::from_weak(&self.weak_scene) {
            scene.remove_controllers_for_content(self.owner_node);
        }
    }

    /// Account for successful reloads initiated outside the host source watcher (the framework
    /// error card's Reload button calls `Script::reload_from_card` directly). Runs the same
    /// VM-live/cleanup/enter/ready transition as a host reload and keeps host reload count in
    /// sync.
    fn reconcile_script_reloads(&self) -> bool {
        let current = self.script.metrics().reloads;
        let observed = self.observed_script_reloads.get();
        if current <= observed {
            return false;
        }
        self.observed_script_reloads.set(current);
        self.reloads
            .set(self.reloads.get().saturating_add(current - observed));
        self.script_live.set(true);
        self.exited.set(false);
        self.cleanup_owned_controllers();
        self.call_optional("enter");
        self.call_optional("ready");
        true
    }

    fn scan_sources(&self) -> Option<Sources> {
        match Sources::from_dir(&self.source_dir) {
            Ok(sources) => {
                *self.last_scan_error.borrow_mut() = None;
                if *self.last_sources.borrow() != sources {
                    Some(sources)
                } else {
                    None
                }
            }
            Err(error) => {
                let message = format!(
                    "hippocompass-host: could not read content directory {}: {error}",
                    self.source_dir.display()
                );
                let mut last = self.last_scan_error.borrow_mut();
                if last.as_deref() != Some(message.as_str()) {
                    *last = Some(message.clone());
                    drop(last);
                    self.logs.borrow_mut().push(message);
                }
                None
            }
        }
    }

    fn call_optional(&self, export: &str) -> bool {
        let expected_missing = format!("no function {export}");
        *self.suppress_log.borrow_mut() = Some(expected_missing);
        let result = self.script.query(export, []);
        *self.suppress_log.borrow_mut() = None;
        match result {
            Ok(_) => true,
            Err(error) if error.kind == ErrorKind::Missing => false,
            Err(error) => {
                let message = format!(
                    "hippocompass-host: content {export} failed: {}",
                    error.summary()
                );
                self.push_error(message);
                false
            }
        }
    }

    fn push_error(&self, message: String) {
        let mut logs = self.logs.borrow_mut();
        if logs.last().map(String::as_str) != Some(message.as_str()) {
            logs.push(message);
        }
    }
}

fn is_missing_optional_export(message: &str) -> bool {
    matches!(
        message,
        "no function enter" | "no function ready" | "no function exit"
    )
}

impl Drop for ContentUnit {
    fn drop(&mut self) {
        self.unmount();
    }
}
