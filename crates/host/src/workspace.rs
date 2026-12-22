//! Default workspace controller: one invisible, non-rendering PsychoScript VM separate from
//! `World` content units.
//!
//! The host always loads the embedded default controller source (`scripts/workspace/init.js`)
//! at build time (`include_str!`); it is not hot-reloaded and changing it requires a rebuild.
//! The controller owns default workspace wheel input policy through the narrow `@app/camera`
//! capability and receives raw viewport input through `@app/input`. It has no `render` export,
//! no lifecycle exports, no UI registration (`ScriptOptions::with_ui(false)`), and never adds a
//! layer or element to the view.
//!
//! Startup compile/runtime errors never panic: a compile failure is logged as
//! `hippocompass-host: workspace controller failed to start: ...`, the controller reports not
//! live, and the native view falls back to a minimal wheel policy using direct camera commands.
//! Script logs/runtime errors are forwarded to the shared host log buffer via `on_log`.

use std::cell::Cell;
use std::rc::Rc;

use rune::{Tx, Waker};
use rune_psychoscript::{
    Data, LogLevel, LogLine, Metrics, Script, ScriptError, ScriptOptions, Sources,
};

use crate::camera::CameraHandle;
use crate::capabilities::{self, CONFIG_CHANGED_SIGNAL, INPUT_SIGNAL};
use crate::config::{ConfigStore, LogBuffer};

/// Script name used for the default workspace-controller VM.
pub const WORKSPACE_NAME: &str = "workspace";

/// Embedded default workspace-controller source (build-time include; no hot reload).
pub const EMBEDDED_SOURCE: &str = include_str!("../../../scripts/workspace/init.js");

/// Default invisible workspace controller owned by `State` (never by `World`).
pub struct WorkspaceController {
    script: Script,
    logs: LogBuffer,
    /// Count of error-level lines forwarded through `on_log`; used to treat a listener error
    /// during input dispatch as unhandled so the native fallback keeps input usable.
    error_logs: Rc<Cell<u64>>,
}

impl WorkspaceController {
    /// Load the embedded default workspace controller.
    pub fn load(camera: Rc<CameraHandle>, config: Rc<ConfigStore>, logs: LogBuffer) -> Self {
        Self::from_sources(camera, config, logs, Sources::single(EMBEDDED_SOURCE))
    }

    /// Construct the controller from an explicit source snapshot (used by tests to exercise
    /// compile/runtime failure fallback). Setup registers `@app/camera`, `@app/config`, and
    /// the controller-only `@app/input` capability; UI nodes are disabled.
    pub fn from_sources(
        camera: Rc<CameraHandle>,
        config: Rc<ConfigStore>,
        logs: LogBuffer,
        sources: Sources,
    ) -> Self {
        let error_logs = Rc::new(Cell::new(0u64));
        let setup_camera = Rc::clone(&camera);
        let setup_config = Rc::clone(&config);
        let on_log_logs = Rc::clone(&logs);
        let on_log_errors = Rc::clone(&error_logs);
        let options = ScriptOptions::new()
            .with_ui(false)
            .setup(move |host| capabilities::register_workspace(host, &setup_camera, &setup_config))
            .on_log(move |level: LogLevel, message: &str| {
                if level == LogLevel::Error {
                    on_log_errors.set(on_log_errors.get().saturating_add(1));
                }
                on_log_logs.borrow_mut().push(message.to_owned());
            });
        let script = Script::with_options(WORKSPACE_NAME, sources, options);
        if let Some(error) = script.error() {
            logs.borrow_mut().push(format!(
                "hippocompass-host: workspace controller failed to start: {}",
                error.summary()
            ));
        }
        Self {
            script,
            logs,
            error_logs,
        }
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
    /// true when the controller fired a listener and handled the event without a listener
    /// error; false when not live, unlistened, or a listener failed (errors are logged via
    /// `on_log`), so the view can run its minimal native fallback.
    pub fn dispatch_input(&self, payload: &serde_json::Value) -> bool {
        if !self.is_live() {
            return false;
        }
        let errors_before = self.error_logs.get();
        let fired = self.script.fire(INPUT_SIGNAL, [Data::from_json(payload)]);
        fired && self.error_logs.get() == errors_before
    }

    /// Deliver a valid config snapshot to the controller's `config-changed` signal if the
    /// controller registered a listener; otherwise this does not enter the VM.
    pub fn fire_config_changed(&self, value: &serde_json::Value) -> bool {
        self.script
            .fire(CONFIG_CHANGED_SIGNAL, [Data::from_json(value)])
    }
}
