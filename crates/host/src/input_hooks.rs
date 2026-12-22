//! Direct input hooks: optional mounted hook units (one invisible PsychoScript VM per unit)
//! that intercept raw input points before the native default policy.
//!
//! `Paths::hooks` is an explicit hooks root (default `None`: no hook units, no hook VMs, no
//! hook directory scanning). When set, each immediate subdirectory of the root is one hook unit:
//!
//! - `hook.json`: the unit manifest
//!   `{"schema_version":1,"id":"wheel-shake","priority":100,"points":["wheel"]}`
//! - script/source files loaded through `Sources::from_dir` (recursive `.js`/`.jsx`/`.ts`/
//!   `.tsx` excluding `.d.ts`, plus `.json`; including `hook.json` in the source snapshot is
//!   intentional and acceptable).
//!
//! Only the `wheel` input point is currently implemented (`SUPPORTED_INPUT_POINTS`); the
//! pipeline keeps the event stamp, envelope schema/context, priority/id ordering, and native
//! default fallback generic so future points can extend cleanly. Manifest validation is strict:
//! `schema_version` must be numeric `1`, `id` a non-empty string, `priority` a signed integer
//! (booleans/floats/non-numbers rejected), and `points` a non-empty array of unique strings
//! currently limited to supported points (`"wheel"`). Invalid or missing manifests are logged
//! once per distinct path/error; new invalid units are skipped, while an already-mounted unit
//! keeps its last-good manifest and remains untouched until its manifest becomes valid again.
//! Duplicate ids across mount directories are invalid and handled deterministically: an
//! already-mounted unit keeps its current id against newly appearing duplicates, new
//! directories claim free ids in lexicographic directory-name order, and later duplicates are
//! skipped and logged once. An existing unit whose updated manifest collides keeps its
//! last-good manifest instead of taking the duplicate id.
//!
//! Active wheel hooks run synchronously in ascending numeric `priority` then lexicographic
//! `id` order. The first truthy result consumes the event and skips the native default; all
//! falsy/undefined results let the native default run once. A query error, timeout, or invalid
//! return consumes the event without running the native default and stops the chain: camera
//! mutations made before the failure remain (direct model, no rollback), later hooks are not
//! called, and a rate-limited diagnostic (at most once per hook per 1000 ms of event time,
//! including the hook id, event sequence, reason, `event consumed`, and any suppressed count)
//! is logged. The duplicate Rune per-query error line is suppressed so repeated failures do not
//! flood logs.
//!
//! Hook units are not in `World` and never render a layer or element; their scripts run with
//! `ScriptOptions::with_ui(false)`, get only `@app/camera` + `@app/config` (never
//! `@app/input`), have no render/lifecycle/hot-state exports, and are polled for due tasks/timers
//! without entering the VM when idle. Source polling records the attempted snapshot before
//! `Script::reload` so a failed reload keeps the last-good VM/manifest/state live without
//! retrying the unchanged bad snapshot until a distinct edit; a successful reload swaps the VM
//! and updates the manifest, and a missing `handleInput` export marks the unit non-dispatchable
//! until the next distinct source change.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rune::{Tx, Waker, WheelEvent};
use rune_psychoscript::{
    Data, LogLevel, LogLine, Metrics, Script, ScriptError, ScriptOptions, Sources,
};
use serde_json::{Value, json};

use crate::camera::CameraHandle;
use crate::capabilities::{self, CONFIG_CHANGED_SIGNAL};
use crate::config::{ConfigStore, LogBuffer};
use crate::input::apply_wheel_default;

/// Hook unit manifest file name inside each immediate hook subdirectory.
pub const HOOK_MANIFEST_FILE: &str = "hook.json";
/// Input point name for raw wheel events.
pub const INPUT_POINT_WHEEL: &str = "wheel";
/// Input points accepted in hook manifests and implemented by the pipeline.
pub const SUPPORTED_INPUT_POINTS: &[&str] = &[INPUT_POINT_WHEEL];
/// Schema version of the JSON envelope passed to `handleInput`.
pub const INPUT_ENVELOPE_SCHEMA: u32 = 1;
/// Export invoked on a hook unit for each raw input event.
pub const HANDLE_INPUT_EXPORT: &str = "handleInput";
/// Minimum event-time interval between repeated runtime-error diagnostics for one hook.
pub const HOOK_ERROR_LOG_INTERVAL_MS: f64 = 1000.0;

/// Validated `hook.json` manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookManifest {
    pub schema_version: u32,
    pub id: String,
    pub priority: i64,
    pub points: Vec<String>,
}

impl HookManifest {
    /// Current manifest schema version.
    pub const SCHEMA_VERSION: u32 = INPUT_ENVELOPE_SCHEMA;

    /// Parse and validate manifest JSON text.
    pub fn parse(text: &str) -> Result<Self, String> {
        let value: Value =
            serde_json::from_str(text).map_err(|error| format!("invalid JSON: {error}"))?;
        let object = value
            .as_object()
            .ok_or_else(|| "manifest must be a JSON object".to_owned())?;

        let schema_version = match object.get("schema_version") {
            Some(Value::Number(number)) => match number.as_f64() {
                Some(value) if value.is_finite() && value == f64::from(Self::SCHEMA_VERSION) => {
                    Self::SCHEMA_VERSION
                }
                _ => {
                    return Err(format!(
                        "schema_version must be numeric {}",
                        Self::SCHEMA_VERSION
                    ));
                }
            },
            _ => {
                return Err(format!(
                    "schema_version must be numeric {}",
                    Self::SCHEMA_VERSION
                ));
            }
        };

        let id = match object.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ => return Err("id must be a non-empty string".to_owned()),
        };

        let priority = match object.get("priority").and_then(Value::as_i64) {
            Some(priority) => priority,
            None => return Err("priority must be an integer".to_owned()),
        };

        let points_value = object
            .get("points")
            .ok_or_else(|| "points must be a non-empty array of strings".to_owned())?;
        let points_array = points_value
            .as_array()
            .ok_or_else(|| "points must be a non-empty array of strings".to_owned())?;
        if points_array.is_empty() {
            return Err("points must be a non-empty array of strings".to_owned());
        }
        let mut points: Vec<String> = Vec::with_capacity(points_array.len());
        for (index, item) in points_array.iter().enumerate() {
            let point = item
                .as_str()
                .ok_or_else(|| format!("points[{index}] must be a string"))?;
            if !SUPPORTED_INPUT_POINTS.contains(&point) {
                return Err(format!("unsupported input point {point:?}"));
            }
            if points.iter().any(|existing| existing == point) {
                return Err(format!("duplicate input point {point:?}"));
            }
            points.push(point.to_owned());
        }

        Ok(Self {
            schema_version,
            id,
            priority,
            points,
        })
    }

    /// Whether this manifest opts into `point`.
    pub fn handles_point(&self, point: &str) -> bool {
        self.points.iter().any(|candidate| candidate == point)
    }
}

/// Interpret a hook's `handleInput` return value.
///
/// `Ok(true)` means handled (stop the chain and skip the native default); `Ok(false)` means
/// pass-through. `Err(reason)` is an invalid result and consumes the event without running the
/// native default.
pub fn interpret_hook_result(result: &Data) -> Result<bool, String> {
    match result {
        Data::Nil => Ok(false),
        Data::Bool(value) => Ok(*value),
        Data::Integer(value) => Ok(*value != 0),
        Data::Number(value) => {
            if value.is_finite() {
                Ok(*value != 0.0)
            } else {
                Err("non-finite number".to_owned())
            }
        }
        Data::String(value) => Ok(!value.is_empty()),
        Data::List(_) => Ok(true),
        Data::Map(fields) => match fields.get("handled") {
            Some(Data::Bool(value)) => Ok(*value),
            Some(_) => Err("object handled field must be a boolean".to_owned()),
            None => Ok(true),
        },
        Data::Bytes(_) => Err("binary data is not a valid result".to_owned()),
    }
}

/// Shared monotonic event stamp assigned once per raw input event across points/reloads.
#[derive(Clone, Copy, Debug, PartialEq)]
struct EventStamp {
    sequence: u64,
    time_ms: f64,
}

/// One mounted input hook unit: one invisible PsychoScript VM plus its last-good manifest and
/// source-reload bookkeeping. Never owned by `World` and never rendered.
pub struct HookUnit {
    dir: PathBuf,
    manifest: RefCell<HookManifest>,
    script: Script,
    /// Last attempted source snapshot (updated before every `Script::reload` attempt).
    last_sources: RefCell<Sources>,
    live: Cell<bool>,
    dispatchable: Cell<bool>,
    logs: LogBuffer,
    log_capture: Rc<RefCell<Option<Vec<(LogLevel, String)>>>>,
    last_error_log_ms: Cell<Option<f64>>,
    suppressed_errors: Cell<u64>,
}

impl HookUnit {
    fn start(
        dir: PathBuf,
        manifest: HookManifest,
        sources: Sources,
        camera: &Rc<CameraHandle>,
        config: &Rc<ConfigStore>,
        logs: &LogBuffer,
        waker: Option<&Waker>,
    ) -> Rc<Self> {
        let log_capture = Rc::new(RefCell::new(None::<Vec<(LogLevel, String)>>));
        let on_log_capture = Rc::clone(&log_capture);
        let on_log_logs = Rc::clone(logs);
        let setup_camera = Rc::clone(camera);
        let setup_config = Rc::clone(config);
        let options = ScriptOptions::new()
            .with_ui(false)
            .setup(move |host| capabilities::register(host, &setup_camera, &setup_config))
            .on_log(move |level: LogLevel, message: &str| {
                let mut capture = on_log_capture.borrow_mut();
                if let Some(buffer) = capture.as_mut() {
                    buffer.push((level, message.to_owned()));
                    return;
                }
                drop(capture);
                on_log_logs.borrow_mut().push(message.to_owned());
            });
        let name = format!("input-hook:{}", manifest.id);
        let script = Script::with_options(&name, sources.clone(), options);
        if let Some(waker) = waker {
            script.set_waker(waker.clone());
        }
        let start_error = script.error();
        let live = start_error.is_none() && script.vm_id().is_some();
        let handler_present = live && handler_export_present(&script);
        if let Some(error) = &start_error {
            logs.borrow_mut().push(format!(
                "hippocompass-host: input hook {} failed to start from {}: {}",
                manifest.id,
                dir.display(),
                error.summary()
            ));
        } else if !handler_present {
            logs.borrow_mut().push(format!(
                "hippocompass-host: input hook {} is missing {} export in {}",
                manifest.id,
                HANDLE_INPUT_EXPORT,
                dir.display()
            ));
        }
        Rc::new(Self {
            dir,
            manifest: RefCell::new(manifest),
            script,
            last_sources: RefCell::new(sources),
            live: Cell::new(live),
            dispatchable: Cell::new(handler_present),
            logs: Rc::clone(logs),
            log_capture,
            last_error_log_ms: Cell::new(None),
            suppressed_errors: Cell::new(0),
        })
    }

    /// Directory this hook unit was loaded from.
    pub fn source_dir(&self) -> &Path {
        &self.dir
    }

    /// Current (last-good) manifest.
    pub fn manifest(&self) -> HookManifest {
        self.manifest.borrow().clone()
    }

    /// Current hook id (from the last-good manifest).
    pub fn id(&self) -> String {
        self.manifest.borrow().id.clone()
    }

    /// Whether the VM is running and has no startup/compile error.
    pub fn is_live(&self) -> bool {
        self.live.get() && self.script.error().is_none() && self.script.vm_id().is_some()
    }

    /// Whether this unit is live and exports `handleInput`, so events are dispatched to it.
    pub fn is_dispatchable(&self) -> bool {
        self.dispatchable.get() && self.is_live()
    }

    /// Current compile/start error, if the VM is failed/disabled.
    pub fn error(&self) -> Option<ScriptError> {
        self.script.error()
    }

    /// Current loaded source snapshot.
    pub fn sources(&self) -> Sources {
        self.script.sources()
    }

    /// Script retained log lines.
    pub fn log(&self) -> Vec<LogLine> {
        self.script.log()
    }

    /// Script execution metrics.
    pub fn metrics(&self) -> Metrics {
        self.script.metrics()
    }

    /// Number of VM entries made by this hook script.
    pub fn vm_calls(&self) -> u64 {
        self.script.metrics().vm_calls
    }

    /// Number of successful live reloads since mount (initial load excluded).
    pub fn reload_count(&self) -> u64 {
        self.script.metrics().reloads
    }

    /// Invoke a script export synchronously (test/helper access).
    pub fn query(
        &self,
        name: &str,
        args: impl IntoIterator<Item = Data>,
    ) -> Result<Data, ScriptError> {
        self.script.query(name, args)
    }

    fn set_waker(&self, waker: Waker) {
        self.script.set_waker(waker);
    }

    fn poll(&self, now: f64, tx: &mut Tx) -> bool {
        self.script.poll(now, tx)
    }

    fn handles_point(&self, point: &str) -> bool {
        self.manifest.borrow().handles_point(point)
    }

    fn refresh_handler(&self) {
        let present = self.script.error().is_none()
            && self.script.vm_id().is_some()
            && handler_export_present(&self.script);
        self.dispatchable.set(present);
        if !present && self.script.error().is_none() {
            let id = self.id();
            self.logs.borrow_mut().push(format!(
                "hippocompass-host: input hook {id} is missing {} export in {}",
                HANDLE_INPUT_EXPORT,
                self.dir.display()
            ));
        }
    }

    fn call_handler(&self, envelope: &Data) -> Result<Data, ScriptError> {
        *self.log_capture.borrow_mut() = Some(Vec::new());
        let result = self.script.query(HANDLE_INPUT_EXPORT, [envelope.clone()]);
        let captured = self.log_capture.borrow_mut().take().unwrap_or_default();
        match &result {
            Ok(_) => {
                for (_, message) in captured {
                    self.logs.borrow_mut().push(message);
                }
            }
            Err(error) => {
                // Rune logs the query error line itself; suppress that duplicate while
                // forwarding any script console output so the host diagnostic is the clear,
                // rate-limited error record.
                let duplicate = captured.iter().rposition(|(level, message)| {
                    *level == LogLevel::Error && message == &error.message
                });
                for (index, (_, message)) in captured.into_iter().enumerate() {
                    if Some(index) == duplicate {
                        continue;
                    }
                    self.logs.borrow_mut().push(message);
                }
            }
        }
        result
    }

    fn report_runtime_error(&self, point: &str, sequence: u64, time_ms: f64, reason: &str) {
        let should_log = self
            .last_error_log_ms
            .get()
            .map_or(true, |last| time_ms - last >= HOOK_ERROR_LOG_INTERVAL_MS);
        if !should_log {
            self.suppressed_errors
                .set(self.suppressed_errors.get().saturating_add(1));
            return;
        }
        let suppressed = self.suppressed_errors.replace(0);
        self.last_error_log_ms.set(Some(time_ms));
        let id = self.id();
        let mut message = format!(
            "hippocompass-host: input hook {id} handleInput error on {point} event {sequence} (sequence {sequence}): {reason}; event consumed"
        );
        if suppressed > 0 {
            message.push_str(&format!(" (suppressed {suppressed} earlier errors)"));
        }
        self.logs.borrow_mut().push(message);
    }
}

fn handler_export_present(script: &Script) -> bool {
    let Some(module) = script.module() else {
        return false;
    };
    script
        .with_ctx(|ctx| module.get_fn(ctx, HANDLE_INPUT_EXPORT).is_some())
        .unwrap_or(false)
}

/// Direct input hook pipeline owned by `State`: source polling, config signal delivery, and
/// synchronous raw-input dispatch before the native default policy.
pub struct InputPipeline {
    hooks_root: Option<PathBuf>,
    camera: Rc<CameraHandle>,
    config: Rc<ConfigStore>,
    logs: LogBuffer,
    units: RefCell<Vec<Rc<HookUnit>>>,
    waker: RefCell<Option<Waker>>,
    /// Next raw event sequence number; 0 initially, first event emits 1.
    sequence: Cell<u64>,
    /// Host frame clock in milliseconds, updated by `poll(now, tx)`.
    frame_clock_ms: Cell<f64>,
    /// Last emitted event time in milliseconds (never decreases).
    last_time_ms: Cell<f64>,
    last_root_error: RefCell<Option<String>>,
    /// Per-hook-directory last logged manifest/source/duplicate diagnostic, for once-per-distinct-
    /// path/error logging until the directory scans cleanly or changes error.
    diagnostics: RefCell<HashMap<PathBuf, String>>,
}

impl InputPipeline {
    /// Construct the pipeline for `hooks_root` (`None` mounts nothing and never touches the
    /// filesystem). When a root is set, immediate hook subdirectories are scanned once here so
    /// initial units are live before the first frame; later polls reconcile live changes.
    pub fn new(
        hooks_root: Option<PathBuf>,
        camera: Rc<CameraHandle>,
        config: Rc<ConfigStore>,
        logs: LogBuffer,
    ) -> Self {
        let pipeline = Self {
            hooks_root,
            camera,
            config,
            logs,
            units: RefCell::new(Vec::new()),
            waker: RefCell::new(None),
            sequence: Cell::new(0),
            frame_clock_ms: Cell::new(0.0),
            last_time_ms: Cell::new(0.0),
            last_root_error: RefCell::new(None),
            diagnostics: RefCell::new(HashMap::new()),
        };
        if pipeline.hooks_root.is_some() {
            pipeline.poll_sources();
        }
        pipeline
    }

    /// Configured hooks root, if any.
    pub fn hooks_root(&self) -> Option<&Path> {
        self.hooks_root.as_deref()
    }

    /// Number of currently mounted hook units (including disabled/compile-failed units).
    pub fn hook_count(&self) -> usize {
        self.units.borrow().len()
    }

    /// Current hook ids in dispatch order (ascending priority, then lexicographic id).
    pub fn hook_ids(&self) -> Vec<String> {
        self.hooks().into_iter().map(|unit| unit.id()).collect()
    }

    /// All mounted hook units in dispatch order (ascending priority, then lexicographic id).
    pub fn hooks(&self) -> Vec<Rc<HookUnit>> {
        let mut units = self.units.borrow().clone();
        units.sort_by(|a, b| {
            let a_manifest = a.manifest.borrow();
            let b_manifest = b.manifest.borrow();
            a_manifest
                .priority
                .cmp(&b_manifest.priority)
                .then_with(|| a_manifest.id.cmp(&b_manifest.id))
        });
        units
    }

    /// Look up a mounted hook unit by id.
    pub fn hook(&self, id: &str) -> Option<Rc<HookUnit>> {
        self.units
            .borrow()
            .iter()
            .find(|unit| unit.manifest.borrow().id == id)
            .cloned()
    }

    /// Remember the app waker and attach it to every fixed and future hook script.
    pub fn set_waker(&self, waker: Waker) {
        *self.waker.borrow_mut() = Some(waker.clone());
        for unit in self.units.borrow().iter() {
            unit.set_waker(waker.clone());
        }
    }

    /// Update the host frame clock and advance due hook script tasks/timers. Idle unchanged
    /// polls never enter a hook VM.
    pub fn poll(&self, now: f64, tx: &mut Tx) -> bool {
        if now.is_finite() && now >= 0.0 {
            let ms = now * 1000.0;
            if ms.is_finite() {
                self.frame_clock_ms.set(ms);
            }
        }
        let units = self.units.borrow().clone();
        let mut changed = false;
        for unit in units {
            if unit.poll(now, tx) {
                changed = true;
            }
        }
        changed
    }

    /// Deliver a valid config snapshot to hook scripts that registered a `config.changed`
    /// listener. `Script::fire` returns false without entering a VM when nothing is listening.
    pub fn fire_config_changed(&self, value: &Value) -> bool {
        let units = self.units.borrow().clone();
        if units.is_empty() {
            return false;
        }
        let data = Data::from_json(value);
        let mut fired = false;
        for unit in units {
            if unit.script.fire(CONFIG_CHANGED_SIGNAL, [data.clone()]) {
                fired = true;
            }
        }
        fired
    }

    /// Dispatch one raw wheel event through active wheel hooks and, when no hook consumes it,
    /// the native default wheel policy. Always runs inside the camera continuous-input scope;
    /// returns whether the camera pose changed.
    pub fn dispatch_wheel(&self, camera: &Rc<CameraHandle>, event: &WheelEvent) -> bool {
        self.dispatch_point(
            camera,
            INPUT_POINT_WHEEL,
            event.time,
            |stamp, camera| build_wheel_envelope(stamp, event, camera),
            || {
                apply_wheel_default(camera, event);
            },
        )
    }

    /// Generic point dispatch: shared monotonic sequence/time stamp, active-hook filtering and
    /// priority/id ordering, optional envelope construction only when hooks are active, and a
    /// native-default fallback callback run once when no hook consumes the event. Every raw event
    /// stamps its sequence/time even when no hook is active.
    fn dispatch_point(
        &self,
        camera: &Rc<CameraHandle>,
        point: &str,
        time_seconds: Option<f64>,
        build_envelope: impl FnOnce(EventStamp, &CameraHandle) -> Value,
        native_default: impl FnOnce(),
    ) -> bool {
        let before = camera.view_state();
        camera.with_continuous_input(|| {
            let stamp = self.stamp_event(time_seconds);
            let hooks = self.active_hooks(point);
            if hooks.is_empty() {
                native_default();
                return;
            }
            let envelope = build_envelope(stamp, camera);
            let data = Data::from_json(&envelope);
            if !self.run_hooks(&hooks, &data, point, stamp) {
                native_default();
            }
        });
        camera.view_state() != before
    }

    /// Monotonic stamp for one raw input event (shared across points and reloads).
    fn stamp_event(&self, event_time_seconds: Option<f64>) -> EventStamp {
        let sequence = self.sequence.get().saturating_add(1);
        self.sequence.set(sequence);
        let candidate_ms = match event_time_seconds {
            Some(seconds) if seconds.is_finite() && seconds >= 0.0 => {
                let ms = seconds * 1000.0;
                if ms.is_finite() {
                    ms
                } else {
                    self.frame_clock_ms.get()
                }
            }
            _ => self.frame_clock_ms.get(),
        };
        let last = self.last_time_ms.get();
        let candidate_ms = if candidate_ms.is_finite() && candidate_ms >= 0.0 {
            candidate_ms
        } else {
            last
        };
        let time_ms = candidate_ms.max(last);
        self.last_time_ms.set(time_ms);
        EventStamp { sequence, time_ms }
    }

    fn active_hooks(&self, point: &str) -> Vec<Rc<HookUnit>> {
        let mut hooks: Vec<Rc<HookUnit>> = self
            .units
            .borrow()
            .iter()
            .filter(|unit| unit.is_dispatchable() && unit.handles_point(point))
            .cloned()
            .collect();
        hooks.sort_by(|a, b| {
            let a_manifest = a.manifest.borrow();
            let b_manifest = b.manifest.borrow();
            a_manifest
                .priority
                .cmp(&b_manifest.priority)
                .then_with(|| a_manifest.id.cmp(&b_manifest.id))
        });
        hooks
    }

    /// Run hooks in order. Returns true when an event was consumed (handled or error/invalid);
    /// false when every hook passed through (so the native default must run once).
    fn run_hooks(
        &self,
        hooks: &[Rc<HookUnit>],
        envelope: &Data,
        point: &str,
        stamp: EventStamp,
    ) -> bool {
        for hook in hooks {
            match hook.call_handler(envelope) {
                Ok(result) => match interpret_hook_result(&result) {
                    Ok(true) => return true,
                    Ok(false) => {}
                    Err(reason) => {
                        let reason = format!("invalid handleInput result: {reason}");
                        hook.report_runtime_error(point, stamp.sequence, stamp.time_ms, &reason);
                        return true;
                    }
                },
                Err(error) => {
                    hook.report_runtime_error(
                        point,
                        stamp.sequence,
                        stamp.time_ms,
                        error.summary(),
                    );
                    return true;
                }
            }
        }
        false
    }

    /// Reconcile mounted hook units with the hooks root and each unit directory.
    ///
    /// `hooks_root == None` is a no-op false without scanning. When readable, new units are
    /// added, vanished unit directories are dropped, and existing units are scanned for valid
    /// manifest and source changes. Returns true when the mounted hook set, a manifest, or a
    /// VM changed successfully; false for unchanged or error/disabled states.
    pub fn poll_sources(&self) -> bool {
        let Some(root) = self.hooks_root.clone() else {
            return false;
        };
        let dirs = match read_hook_root(&root) {
            Ok(dirs) => dirs,
            Err(error) => {
                let message = format!(
                    "hippocompass-host: could not read input hooks directory {}: {error}",
                    root.display()
                );
                let mut last = self.last_root_error.borrow_mut();
                if last.as_deref() != Some(message.as_str()) {
                    *last = Some(message.clone());
                    drop(last);
                    self.logs.borrow_mut().push(message);
                }
                return false;
            }
        };
        *self.last_root_error.borrow_mut() = None;

        let mut changed = false;
        {
            let mut units = self.units.borrow_mut();
            let before = units.len();
            units.retain(|unit| dirs.iter().any(|dir| dir == &unit.dir));
            if units.len() != before {
                changed = true;
            }
        }
        self.diagnostics
            .borrow_mut()
            .retain(|dir, _| dirs.contains(dir));

        let candidates = self.plan_scan(&dirs);
        let waker = self.waker.borrow().clone();
        for candidate in candidates {
            match candidate.plan {
                ScanPlan::Existing {
                    index,
                    manifest,
                    apply,
                } => {
                    if !apply {
                        continue;
                    }
                    let unit = match self.units.borrow().get(index) {
                        Some(unit) => Rc::clone(unit),
                        None => continue,
                    };
                    let sources = match Sources::from_dir(&candidate.dir) {
                        Ok(sources) => sources,
                        Err(error) => {
                            let message = format!(
                                "hippocompass-host: could not read input hook directory {}: {error}",
                                candidate.dir.display()
                            );
                            self.log_dir_error(&candidate.dir, message);
                            continue;
                        }
                    };
                    let manifest_changed = manifest != unit.manifest();
                    let sources_changed = sources != *unit.last_sources.borrow();
                    if sources_changed {
                        // Record the attempted snapshot before reloading so a failing snapshot
                        // is not retried every poll; the next distinct edit can recover.
                        *unit.last_sources.borrow_mut() = sources.clone();
                        match unit.script.reload(sources.clone()) {
                            Ok(_) => {
                                *unit.manifest.borrow_mut() = manifest;
                                unit.live.set(true);
                                unit.refresh_handler();
                                self.clear_dir_error(&candidate.dir);
                                changed = true;
                            }
                            Err(error) => {
                                let id = manifest.id;
                                self.logs.borrow_mut().push(format!(
                                    "hippocompass-host: input hook {id} reload failed for {}: {}",
                                    candidate.dir.display(),
                                    error.summary()
                                ));
                                self.clear_dir_error(&candidate.dir);
                            }
                        }
                    } else {
                        if manifest_changed && unit.script.sources() == sources {
                            *unit.manifest.borrow_mut() = manifest;
                            changed = true;
                        }
                        self.clear_dir_error(&candidate.dir);
                    }
                }
                ScanPlan::New { manifest } => {
                    let sources = match Sources::from_dir(&candidate.dir) {
                        Ok(sources) => sources,
                        Err(error) => {
                            let message = format!(
                                "hippocompass-host: could not read input hook directory {}: {error}",
                                candidate.dir.display()
                            );
                            self.log_dir_error(&candidate.dir, message);
                            continue;
                        }
                    };
                    let unit = HookUnit::start(
                        candidate.dir.clone(),
                        manifest,
                        sources,
                        &self.camera,
                        &self.config,
                        &self.logs,
                        waker.as_ref(),
                    );
                    self.units.borrow_mut().push(unit);
                    self.clear_dir_error(&candidate.dir);
                    changed = true;
                }
            }
        }
        changed
    }

    fn plan_scan(&self, dirs: &[PathBuf]) -> Vec<ScanCandidate> {
        let mut candidates = Vec::new();
        // Claim every already-mounted unit's current id first, so a newly appearing directory
        // with the same id cannot displace an existing unit; new dirs and id changes then claim
        // free ids in deterministic lexicographic directory-name order.
        let mut claimed: HashMap<String, PathBuf> = HashMap::new();
        let existing_units: Vec<(usize, PathBuf, HookManifest)> = self
            .units
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, unit)| dirs.contains(&unit.dir))
            .map(|(index, unit)| (index, unit.dir.clone(), unit.manifest()))
            .collect();
        for (_, dir, old) in &existing_units {
            if claimed.contains_key(&old.id) {
                let first = claimed.get(&old.id).cloned().unwrap_or_default();
                let message = format!(
                    "hippocompass-host: duplicate input hook id \"{}\" at {}; already mounted from {}; keeping last-good manifest",
                    old.id,
                    dir.display(),
                    first.display()
                );
                self.log_dir_error(dir, message);
            } else {
                claimed.insert(old.id.clone(), dir.clone());
            }
        }

        for dir in dirs {
            let existing = existing_units
                .iter()
                .find(|(_, candidate_dir, _)| candidate_dir == dir)
                .map(|(index, _, old)| (*index, old.clone()));
            let parsed = read_hook_manifest(dir);
            match (existing, parsed) {
                (Some((index, old)), Ok(manifest)) => {
                    if manifest.id != old.id {
                        let old_owned = claimed.get(&old.id).is_some_and(|owner| owner == dir);
                        let new_taken = claimed.get(&manifest.id).is_some_and(|owner| owner != dir);
                        if new_taken {
                            let first = claimed.get(&manifest.id).cloned().unwrap_or_default();
                            let message = format!(
                                "hippocompass-host: duplicate input hook id \"{}\" at {}; already mounted from {}; keeping last-good manifest",
                                manifest.id,
                                dir.display(),
                                first.display()
                            );
                            self.log_dir_error(dir, message);
                            candidates.push(ScanCandidate {
                                dir: dir.clone(),
                                plan: ScanPlan::Existing {
                                    index,
                                    manifest: old,
                                    apply: false,
                                },
                            });
                            continue;
                        }
                        if old_owned {
                            claimed.remove(&old.id);
                        }
                        claimed.insert(manifest.id.clone(), dir.clone());
                    }
                    candidates.push(ScanCandidate {
                        dir: dir.clone(),
                        plan: ScanPlan::Existing {
                            index,
                            manifest,
                            apply: true,
                        },
                    });
                }
                (Some((index, old)), Err(error)) => {
                    let message = format!(
                        "hippocompass-host: input hook manifest error (invalid or missing) at {}: {error}; keeping last-good manifest",
                        manifest_path(dir).display()
                    );
                    self.log_dir_error(dir, message);
                    candidates.push(ScanCandidate {
                        dir: dir.clone(),
                        plan: ScanPlan::Existing {
                            index,
                            manifest: old,
                            apply: false,
                        },
                    });
                }
                (None, Ok(manifest)) => {
                    if let Some(first) = claimed.get(&manifest.id) {
                        let message = format!(
                            "hippocompass-host: duplicate input hook id \"{}\" at {}; hook skipped (already mounted from {})",
                            manifest.id,
                            dir.display(),
                            first.display()
                        );
                        self.log_dir_error(dir, message);
                        continue;
                    }
                    claimed.insert(manifest.id.clone(), dir.clone());
                    candidates.push(ScanCandidate {
                        dir: dir.clone(),
                        plan: ScanPlan::New { manifest },
                    });
                }
                (None, Err(error)) => {
                    let message = format!(
                        "hippocompass-host: input hook manifest error (invalid or missing) at {}: {error}; hook skipped",
                        manifest_path(dir).display()
                    );
                    self.log_dir_error(dir, message);
                }
            }
        }
        candidates
    }

    fn log_dir_error(&self, dir: &Path, message: String) {
        let mut diagnostics = self.diagnostics.borrow_mut();
        if diagnostics.get(dir).map(String::as_str) == Some(message.as_str()) {
            return;
        }
        diagnostics.insert(dir.to_path_buf(), message.clone());
        drop(diagnostics);
        self.logs.borrow_mut().push(message);
    }

    fn clear_dir_error(&self, dir: &Path) {
        self.diagnostics.borrow_mut().remove(dir);
    }
}

enum ScanPlan {
    Existing {
        index: usize,
        manifest: HookManifest,
        apply: bool,
    },
    New {
        manifest: HookManifest,
    },
}

struct ScanCandidate {
    dir: PathBuf,
    plan: ScanPlan,
}

fn manifest_path(dir: &Path) -> PathBuf {
    dir.join(HOOK_MANIFEST_FILE)
}

fn read_hook_manifest(dir: &Path) -> Result<HookManifest, String> {
    let path = manifest_path(dir);
    let text = fs::read_to_string(&path).map_err(|error| error.to_string())?;
    HookManifest::parse(&text)
}

fn read_hook_root(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let is_dir = match entry.file_type() {
            Ok(file_type) if file_type.is_dir() => true,
            Ok(file_type) if file_type.is_symlink() => path.is_dir(),
            Ok(_) => false,
            Err(_) => path.is_dir(),
        };
        if is_dir {
            dirs.push(path);
        }
    }
    dirs.sort_by(|a, b| a.file_name().cmp(&b.file_name()).then_with(|| a.cmp(b)));
    Ok(dirs)
}

fn build_wheel_envelope(stamp: EventStamp, event: &WheelEvent, camera: &CameraHandle) -> Value {
    let transform = camera.view_transform();
    let center = transform.center();
    let viewport = transform.viewport_size();
    let visible = transform.visible_world_rect(0.0);
    let phase = match event.phase {
        rune::GesturePhase::Began => "began",
        rune::GesturePhase::Moved => "moved",
        rune::GesturePhase::Ended => "ended",
    };
    json!({
        "schema": INPUT_ENVELOPE_SCHEMA,
        "point": INPUT_POINT_WHEEL,
        "sequence": stamp.sequence,
        "time_ms": stamp.time_ms,
        "event": {
            "kind": "wheel",
            "x": finite_f64(event.x),
            "y": finite_f64(event.y),
            "dx": finite_f64(event.dx),
            "dy": finite_f64(event.dy),
            "mods": {
                "shift": event.mods.shift,
                "alt": event.mods.alt,
                "ctrl": event.mods.ctrl,
                "cmd": event.mods.cmd,
                "logo": event.mods.logo,
            },
            "touch": event.touch,
            "precise": event.precise,
            "notch": event.notch,
            "phase": phase,
            "cancelled": event.cancelled,
            "momentum": event.momentum,
        },
        "context": {
            "viewport": {
                "width": finite_f64(viewport[0]),
                "height": finite_f64(viewport[1]),
            },
            "camera": {
                "centerX": finite_f64(center[0]),
                "centerY": finite_f64(center[1]),
                "zoom": finite_f64(transform.zoom()),
            },
            "visibleWorld": {
                "x": finite_f64(visible.x),
                "y": finite_f64(visible.y),
                "w": finite_f64(visible.width),
                "h": finite_f64(visible.height),
            },
        },
    })
}

fn finite_f64(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        0.0
    }
}
