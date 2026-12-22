//! Default workspace controller: one invisible, non-rendering PsychoScript VM separate from
//! `World` content units.
//!
//! The host loads the default controller from a source directory (`paths.workspace`, default
//! `scripts/workspace/init.js`) at startup and watches it for live source changes. A distinct
//! source snapshot is recompiled and swapped through `Script::reload` (disposing the old VM and
//! listener); the controller has no render/lifecycle/hot-state hooks. The controller owns
//! default workspace wheel input policy through the narrow `@app/camera` capability and
//! receives raw viewport input through `@app/input`. It has no `render` export, no lifecycle
//! exports, no UI registration (`ScriptOptions::with_ui(false)`), and never adds a layer or
//! element to the view.
//!
//! Startup compile/runtime errors never panic: a compile failure is logged as
//! `hippocompass-host: workspace controller failed to start: ...`, the controller reports not
//! live, and the native view falls back to a minimal wheel policy using direct camera commands.
//! An unreadable/missing source directory logs
//! `hippocompass-host: could not read workspace controller directory ...` once and follows the
//! same startup failure path; a later readable directory can recover live during source polling.
//! A reload compile/swap failure logs
//! `hippocompass-host: workspace controller reload failed for ...` and keeps the last-good VM,
//! listener, and wheel policy live; the failed snapshot is not retried until the files change
//! again. Script logs/runtime errors are forwarded to the shared host log buffer via `on_log`.
//! `dispatch_input` returns true when a listener ran and returned normally (even after logging
//! an error), false when not live/unlistened or when a listener threw. The `@app/input`
//! `Connect`/`Once` wrappers observe synchronous callback exceptions while Rune still logs
//! them via `on_log`; `Script::fire` itself reports whether a listener ran. The view runs its
//! fallback only when dispatch failed and the camera pose is still unchanged.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rune::{Tx, Waker};
use rune_psychoscript::{Data, LogLine, Metrics, Script, ScriptError, ScriptOptions, Sources};

use crate::camera::CameraHandle;
use crate::capabilities::{self, CONFIG_CHANGED_SIGNAL, INPUT_SIGNAL};
use crate::config::{ConfigStore, LogBuffer};

/// Script name used for the default workspace-controller VM.
pub const WORKSPACE_NAME: &str = "workspace";

/// Default invisible workspace controller owned by `State` (never by `World`).
pub struct WorkspaceController {
    /// Watched source directory; `None` for an explicit in-memory source snapshot.
    source_dir: Option<PathBuf>,
    script: Script,
    logs: LogBuffer,
    /// Last attempted source snapshot (successful or failed) used to avoid retrying an
    /// unchanged snapshot every poll.
    last_sources: RefCell<Sources>,
    /// Last reported directory read error, to log unreadable directories once per distinct
    /// message until the directory becomes readable again.
    last_scan_error: RefCell<Option<String>>,
    /// Set by the `@app/input` listener wrapper when a callback throws synchronously; reset
    /// before each input dispatch so only actual listener failures suppress handled status.
    input_failure: Rc<Cell<bool>>,
}

impl WorkspaceController {
    /// Load the workspace controller from `source_dir` (recursive `.js`/`.jsx`/`.ts`/
    /// `.tsx` excluding `.d.ts`, plus `.json`) and watch it for live source changes. On an
    /// unreadable/missing directory the directory error is logged once and the startup failure
    /// path leaves the controller not live so the native fallback stays usable; a later
    /// readable directory can recover live during source polling.
    pub fn load(
        source_dir: impl Into<PathBuf>,
        camera: Rc<CameraHandle>,
        config: Rc<ConfigStore>,
        logs: LogBuffer,
    ) -> Self {
        let source_dir = source_dir.into();
        let (sources, scan_error) = match Sources::from_dir(&source_dir) {
            Ok(sources) => (sources, None),
            Err(error) => {
                let message = format!(
                    "hippocompass-host: could not read workspace controller directory {}: {error}",
                    source_dir.display()
                );
                logs.borrow_mut().push(message.clone());
                (Sources::new(), Some(message))
            }
        };
        Self::create(camera, config, logs, sources, Some(source_dir), scan_error)
    }

    /// Construct the controller from an explicit source snapshot (used by tests/helpers to
    /// exercise compile/runtime failure fallback without scanning a directory). Setup registers
    /// `@app/camera`, `@app/config`, and the controller-only `@app/input` capability; UI nodes
    /// are disabled. In-memory controllers do not poll or reload from disk.
    pub fn from_sources(
        camera: Rc<CameraHandle>,
        config: Rc<ConfigStore>,
        logs: LogBuffer,
        sources: Sources,
    ) -> Self {
        Self::create(camera, config, logs, sources, None, None)
    }

    fn create(
        camera: Rc<CameraHandle>,
        config: Rc<ConfigStore>,
        logs: LogBuffer,
        sources: Sources,
        source_dir: Option<PathBuf>,
        scan_error: Option<String>,
    ) -> Self {
        let input_failure = Rc::new(Cell::new(false));
        let setup_camera = Rc::clone(&camera);
        let setup_config = Rc::clone(&config);
        let setup_failure = Rc::clone(&input_failure);
        let on_log_logs = Rc::clone(&logs);
        let options = ScriptOptions::new()
            .with_ui(false)
            .setup(move |host| {
                capabilities::register_workspace(
                    host,
                    &setup_camera,
                    &setup_config,
                    Rc::clone(&setup_failure),
                )
            })
            .on_log(move |_level, message: &str| {
                on_log_logs.borrow_mut().push(message.to_owned());
            });
        let script = Script::with_options(WORKSPACE_NAME, sources.clone(), options);
        if let Some(error) = script.error() {
            logs.borrow_mut().push(format!(
                "hippocompass-host: workspace controller failed to start: {}",
                error.summary()
            ));
        }
        Self {
            source_dir,
            script,
            logs,
            last_sources: RefCell::new(sources),
            last_scan_error: RefCell::new(scan_error),
            input_failure,
        }
    }

    /// Source directory watched for live source reload, or `None` for an in-memory controller.
    pub fn source_dir(&self) -> Option<&Path> {
        self.source_dir.as_deref()
    }

    /// Current loaded source snapshot.
    pub fn sources(&self) -> Sources {
        self.script.sources()
    }

    /// Number of successful live reloads since startup (initial load excluded).
    pub fn reload_count(&self) -> u64 {
        self.script.metrics().reloads
    }

    /// Whether the controller VM is running and has no startup failure.
    pub fn is_live(&self) -> bool {
        self.script.error().is_none() && self.script.vm_id().is_some()
    }

    /// Whether the controller is in the startup failure state.
    pub fn is_error(&self) -> bool {
        self.script.error().is_some()
    }

    /// Current startup/compile error, if any.
    pub fn error(&self) -> Option<ScriptError> {
        self.script.error()
    }

    /// Script execution metrics (VM entries, renders, reloads, last reload timing).
    pub fn metrics(&self) -> Metrics {
        self.script.metrics()
    }

    /// Number of VM entries made by the workspace controller.
    pub fn vm_calls(&self) -> u64 {
        self.script.metrics().vm_calls
    }

    /// The controller's own retained script log lines.
    pub fn log(&self) -> Vec<LogLine> {
        self.script.log()
    }

    /// Shared host-side log lines collected so far.
    pub fn logs(&self) -> Vec<String> {
        self.logs.borrow().clone()
    }

    /// Attach the app waker used by script tasks/timers.
    pub fn set_waker(&self, waker: Waker) {
        self.script.set_waker(waker);
    }

    /// Advance due controller tasks/timers. Does not enter the VM when nothing is due.
    pub fn poll(&self, now: f64, tx: &mut Tx) -> bool {
        self.script.poll(now, tx)
    }

    /// Deliver one raw viewport input event to the controller's `@app/input` signal. Returns
    /// true when `Script::fire` ran a listener and it returned normally; false when not live,
    /// unlistened, or a listener threw synchronously (the listener error is logged via
    /// `on_log`). The view runs its minimal native fallback only when this is false and
    /// dispatch left the camera pose unchanged, so a normal listener that merely logs an error
    /// never triggers a duplicate wheel action.
    pub fn dispatch_input(&self, payload: &serde_json::Value) -> bool {
        if !self.is_live() {
            return false;
        }
        self.input_failure.set(false);
        let fired = self.script.fire(INPUT_SIGNAL, [Data::from_json(payload)]);
        fired && !self.input_failure.get()
    }

    /// Deliver a valid config snapshot to the controller's `config-changed` signal if the
    /// controller registered a listener; otherwise this does not enter the VM.
    pub fn fire_config_changed(&self, value: &serde_json::Value) -> bool {
        self.script
            .fire(CONFIG_CHANGED_SIGNAL, [Data::from_json(value)])
    }

    /// Re-read the source directory once. When its files differ from the last attempted
    /// snapshot, attempt a live reload that swaps the VM and installs the new top-level
    /// listener (disposing the old VM/listener). Returns true only when a reload succeeded and
    /// the controller may behave differently. A failed snapshot is recorded as attempted and
    /// not retried on later polls, so the last-good VM and policy stay live until a distinct
    /// source change can recover. In-memory controllers (`from_sources`) are a no-op.
    pub fn poll_sources(&self) -> bool {
        if self.source_dir.is_none() {
            return false;
        }
        let Some(sources) = self.scan_sources() else {
            return false;
        };
        // Record the attempted snapshot before reloading so a failing snapshot is not
        // retried every poll; the next distinct file change can recover.
        *self.last_sources.borrow_mut() = sources.clone();
        match self.script.reload(sources) {
            Ok(_) => true,
            Err(error) => {
                let source_dir = self
                    .source_dir
                    .as_ref()
                    .expect("source directory checked above");
                let message = format!(
                    "hippocompass-host: workspace controller reload failed for {}: {}",
                    source_dir.display(),
                    error.summary()
                );
                let mut logs = self.logs.borrow_mut();
                if logs.last().map(String::as_str) != Some(message.as_str()) {
                    logs.push(message);
                }
                false
            }
        }
    }

    /// Scan the source directory. Returns a distinct snapshot, or None when unchanged or
    /// unreadable. An unreadable directory logs once per distinct message; becoming readable
    /// again clears the recorded error.
    fn scan_sources(&self) -> Option<Sources> {
        let source_dir = self.source_dir.as_ref()?;
        match Sources::from_dir(source_dir) {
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
                    "hippocompass-host: could not read workspace controller directory {}: {error}",
                    source_dir.display()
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
}
