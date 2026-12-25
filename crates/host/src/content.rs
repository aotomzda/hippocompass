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
//!    reload removes the previous generation's owned controller nodes (bottom-up exit) and
//!    scripted tools and purges stale queued controller events before rerunning `enter` then
//!    `ready`; new-generation top-level registrations are preserved. A failed reload logs the
//!    error and leaves the old VM, sources, owned controllers/tools, and listeners alive; the
//!    bad snapshot is not retried until the directory contents change again.
//! 4. On explicit unmount/shutdown (and content node detach, never on reload), owned
//!    controller nodes across the tree and owned scripted tools are removed (bottom-up exit)
//!    and optional `exit` is invoked once.
//! 5. The RootScene per-frame node poll advances due script tasks and timers through
//!    `Script::poll` each frame (no separate user tick export in M1); an idle script never
//!    enters its VM.
//!
//! Deferred from M1 (not implemented here): pause/resume, fixed-step ticking, children
//! worlds, and `Script::watch` watchers. Native content UI is rendered under the host
//! camera transform; the host view renders via `Script::render_fn` so camera-only changes
//! hit the script surface memo without entering the VM.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use rune::{Cx, El, Tx, Waker};
use rune_psychoscript::{
    Data, ErrorKind, JsFn, LogLevel, LogLine, Metrics, Script, ScriptError, ScriptOptions, Sources,
};

use crate::camera::CameraHandle;
use crate::capabilities::{self, CONFIG_CHANGED_SIGNAL};
use crate::config::{ConfigStore, LogBuffer};
use crate::content_runtime::ContentRuntime;
use crate::editor_api::{NODE_EVENT_SIGNAL, drain_controller_events};
use crate::node_runtime::NodeRuntime;
use crate::scene::{NodeId, RootScene, SceneHandle};
use crate::tools::ToolLayer;

/// Script name used for the mounted content VM.
pub const CONTENT_NAME: &str = "content";

/// Host-side source polling interval requested through `Tx::wake_after` while content is
/// mounted, so a real window notices file edits while idle. Headless tests drive frames/poll
/// directly and the poll never enters the VM when nothing changed.
pub const WATCH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(200);
/// Maximum Element render diagnostic length in characters.
const MAX_ELEMENT_DIAGNOSTIC_CHARS: usize = 256;

#[derive(Clone, PartialEq, Eq)]
struct ElementFailureSignature {
    vm_id: Option<u64>,
    content_generation: u64,
    state_version: u64,
    export: String,
    phase_tag: u8,
}

#[derive(Clone, PartialEq, Eq)]
struct ElementDiagnosticKey {
    state_version: u64,
    export: String,
    message: String,
}

/// One mounted content unit held by a `Content` node in `RootScene`.
pub struct ContentUnit {
    source_dir: PathBuf,
    /// Owner `Content` node id in `RootScene` (preassigned before load).
    owner_node: NodeId,
    /// Weak scene handle for controller event delivery.
    weak_scene: Weak<RefCell<RootScene>>,
    /// Generation/transaction state shared with this content's capability closures.
    runtime: ContentRuntime,
    /// Per-content host node runtime (pause/culling state and scripted node VMs).
    node_runtime: Rc<NodeRuntime>,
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
    /// Per-Element failed/unavailable render outcomes cached by node/state/VM generation so
    /// unrelated script execution does not retry the export or spam diagnostics.
    element_failures: RefCell<HashMap<NodeId, ElementFailureSignature>>,
    /// Last emitted Element diagnostic per node/state/export/message, independent of retry
    /// signature so repeated same failures log once.
    element_diagnostics: RefCell<HashMap<NodeId, ElementDiagnosticKey>>,
    /// Cached module export functions for Element rendering, keyed by VM id and export name.
    element_fns: RefCell<HashMap<(u64, String), JsFn>>,
    logs: LogBuffer,
    suppress_log: Rc<RefCell<Option<String>>>,
    log_capture: Rc<RefCell<Option<Vec<(LogLevel, String)>>>>,
}

impl ContentUnit {
    /// Construct and start a content unit from `source_dir` without auto-running `enter`/
    /// `ready` (the owning Content node lifecycle drives those). `owner_node` is the
    /// preassigned Content node id and `weak_scene`/`tools` let successful reloads/unmount
    /// remove controller nodes and scripted tools owned by this content. On compile failure the
    /// unit still exists and renders the script error card; a later fixed source reloads it.
    pub fn load(
        source_dir: impl Into<PathBuf>,
        owner_node: NodeId,
        weak_scene: Weak<RefCell<RootScene>>,
        camera: Rc<CameraHandle>,
        config: Rc<ConfigStore>,
        tools: ToolLayer,
        logs: LogBuffer,
        initial_now: f64,
    ) -> Self {
        let source_dir = source_dir.into();
        let suppress_log = Rc::new(RefCell::new(None::<String>));
        let on_log_suppress = Rc::clone(&suppress_log);
        let log_capture = Rc::new(RefCell::new(None::<Vec<(LogLevel, String)>>));
        let on_log_capture = Rc::clone(&log_capture);
        let on_log_logs = Rc::clone(&logs);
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
        let node_runtime = NodeRuntime::new(
            owner_node,
            weak_scene.clone(),
            Rc::clone(&camera),
            Rc::clone(&config),
            Rc::clone(&logs),
            sources.clone(),
            initial_now,
        );
        let runtime = ContentRuntime::new(
            owner_node,
            weak_scene.clone(),
            Rc::clone(&camera),
            tools.clone(),
        );
        runtime.bind_node_runtime(Rc::downgrade(&node_runtime));
        let setup_camera = Rc::clone(&camera);
        let setup_config = Rc::clone(&config);
        let setup_scene = weak_scene.clone();
        let setup_tools = tools.clone();
        let setup_runtime = runtime.clone();
        let setup_node_runtime = Rc::clone(&node_runtime);
        let options = ScriptOptions::new()
            .setup(move |host| {
                let generation = setup_runtime.begin_boot();
                capabilities::register_content(
                    host,
                    &setup_camera,
                    &setup_config,
                    owner_node,
                    &setup_scene,
                    &setup_tools,
                    &setup_runtime,
                    &setup_node_runtime,
                    generation,
                )
            })
            .on_log(move |level: LogLevel, message: &str| {
                let mut capture = on_log_capture.borrow_mut();
                if let Some(buffer) = capture.as_mut() {
                    buffer.push((level, message.to_owned()));
                    return;
                }
                drop(capture);
                if on_log_suppress.borrow().as_deref() == Some(message) {
                    return;
                }
                on_log_logs.borrow_mut().push(message.to_owned());
            });

        let script = Script::with_options(CONTENT_NAME, sources.clone(), options);
        let observed_script_reloads = script.metrics().reloads;
        let start_error = script.error();
        if start_error.is_none() {
            let _ = runtime.commit_pending();
        } else {
            let _ = runtime.rollback_pending();
            if let Some(scene) = SceneHandle::from_weak(&weak_scene) {
                node_runtime.prune_missing_vms(&scene);
            }
        }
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
            runtime,
            node_runtime,
            script,
            last_sources: RefCell::new(sources),
            last_scan_error: RefCell::new(scan_error),
            reloads: Cell::new(0),
            observed_script_reloads: Cell::new(observed_script_reloads),
            script_live: Cell::new(start_error.is_none()),
            exited: Cell::new(false),
            surface_error: Cell::new(surface_error),
            render_fn: RefCell::new(None),
            element_failures: RefCell::new(HashMap::new()),
            element_diagnostics: RefCell::new(HashMap::new()),
            element_fns: RefCell::new(HashMap::new()),
            logs,
            suppress_log,
            log_capture,
        }
    }

    /// Owner `Content` node id in `RootScene`.
    pub fn owner_node_id(&self) -> NodeId {
        self.owner_node
    }

    /// Per-content host node runtime.
    pub(crate) fn node_runtime(&self) -> Rc<NodeRuntime> {
        Rc::clone(&self.node_runtime)
    }

    /// Borrowed per-content host node runtime for view-time Element rendering.
    pub(crate) fn node_runtime_ref(&self) -> &NodeRuntime {
        &self.node_runtime
    }

    /// Shared content generation/transaction state.
    pub(crate) fn content_runtime(&self) -> ContentRuntime {
        self.runtime.clone()
    }

    /// Resolve Element pause/culling runtime and synchronize node VMs immediately at the
    /// current stored host time (initial mount / editor ops).
    pub(crate) fn sync_node_runtime(&self, scene: &SceneHandle) {
        let _ = self.node_runtime.resolve_and_sync(scene, &self.runtime);
    }

    /// Per-frame node runtime tick: resolve visibility/timeouts and poll awake node VMs
    /// with a frozen per-node clock (auto re-quiesce runs after tree-order poll/event drain).
    pub(crate) fn tick_node_runtime(&self, scene: &SceneHandle, now: f64, tx: &mut Tx) -> bool {
        self.node_runtime.tick(scene, &self.runtime, now, tx)
    }

    /// Finish the node runtime frame after tree-order poll/event drain: mark non-scripted
    /// wake poll delivery and auto re-quiesce background-woken origins.
    pub(crate) fn finish_node_runtime_tick(&self, scene: &SceneHandle, now: f64) -> bool {
        self.node_runtime.finish_tick(scene, &self.runtime, now)
    }

    /// Deliver a valid config snapshot to awake scripted node VMs only, then drain any
    /// signal deliveries queued by config listeners at this host boundary.
    pub(crate) fn fire_node_config_changed(&self, value: &serde_json::Value) -> bool {
        let fired = self.node_runtime.fire_config_changed(value);
        let drained = self.drain_signals();
        fired || drained
    }

    /// Drain queued `@app/signals` deliveries at a host boundary outside VM call frames.
    /// Never drains while a candidate boot is pending.
    pub(crate) fn drain_signals(&self) -> bool {
        let Some(scene) = SceneHandle::from_weak(&self.weak_scene) else {
            return false;
        };
        self.node_runtime.drain_signals(&scene, &self.runtime)
    }

    /// Currently active committed content generation (0 before a successful VM boot).
    pub(crate) fn active_generation(&self) -> u64 {
        self.runtime.active_generation()
    }

    /// Roll back an uncommitted candidate boot if the script is now in error-card state.
    fn settle_candidate_if_failed(&self) -> bool {
        if self.runtime.has_pending() && self.script.error().is_some() {
            self.runtime.rollback_pending()
        } else {
            false
        }
    }

    /// Settle candidate side effects at a host boundary (input handlers, queries): roll back
    /// a failed candidate, or reconcile/commit a successful external (error-card) reload.
    pub(crate) fn settle_candidate_at_boundary(&self) -> bool {
        if self.settle_candidate_if_failed() {
            return true;
        }
        if self.runtime.has_pending()
            && self.script.metrics().reloads > self.observed_script_reloads.get()
        {
            return self.reconcile_script_reloads();
        }
        false
    }

    /// Node enter lifecycle: run script `enter` if the VM is live, then deliver any controller
    /// events queued by the script call.
    pub(crate) fn enter_node(&self) {
        self.exited.set(false);
        if self.script_live.get() {
            self.call_optional("enter");
        }
        self.drain_node_events();
        let _ = self.drain_signals();
    }

    /// Node ready lifecycle: run script `ready` if the VM is live, then deliver any controller
    /// events queued by the script call.
    pub(crate) fn ready_node(&self) {
        if self.script_live.get() {
            self.call_optional("ready");
        }
        self.drain_node_events();
        let _ = self.drain_signals();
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

    /// Deliver one controller event payload to the content VM's `@app/nodes` `events`
    /// signal, building the JSON payload only when a listener actually consumes it.
    /// `Script::fire` returns false without entering the VM or consuming arguments when no
    /// listener is connected.
    pub fn fire_node_event_lazy(&self, build: impl FnOnce() -> serde_json::Value) -> bool {
        self.script.fire(
            NODE_EVENT_SIGNAL,
            std::iter::once_with(move || Data::from_json(&build())),
        )
    }

    /// Deliver one controller event JSON payload to the content VM's `@app/nodes` `events`
    /// signal. Delegates to the lazy path: `Script::fire` returns false without entering the
    /// VM when no listener is connected.
    pub fn fire_node_event(&self, event: &serde_json::Value) -> bool {
        self.fire_node_event_lazy(|| event.clone())
    }

    /// Invoke a script export synchronously (test/helper access). Any controller events queued
    /// by capability calls made in the script run are delivered after the call returns.
    pub fn query(
        &self,
        name: &str,
        args: impl IntoIterator<Item = Data>,
    ) -> Result<Data, ScriptError> {
        self.settle_candidate_at_boundary();
        let result = self.script.query(name, args);
        self.drain_node_events();
        let _ = self.drain_signals();
        result
    }

    /// Call a scripted tool handler export with one JSON event argument. Rune's duplicate
    /// query-error log line is suppressed in favor of the host's scripted-tool diagnostic while
    /// script console output is still forwarded. Controller events queued by the handler are
    /// delivered after it returns.
    pub(crate) fn call_tool_handler(
        &self,
        export: &str,
        event: &serde_json::Value,
    ) -> Result<Data, ScriptError> {
        self.settle_candidate_at_boundary();
        *self.log_capture.borrow_mut() = Some(Vec::new());
        let result = self.script.query(export, [Data::from_json(event)]);
        let captured = self.log_capture.borrow_mut().take().unwrap_or_default();
        match &result {
            Ok(_) => {
                for (_, message) in captured {
                    self.logs.borrow_mut().push(message);
                }
            }
            Err(error) => {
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
        self.drain_node_events();
        let _ = self.drain_signals();
        result
    }

    /// Render the entry module's `render(view)` surface, returning Rune's built-in error
    /// card and recording that status from the actual `Script::render_fn` result. Healthy
    /// renders that merely log errors (for example `console.error`, or a `virtualList` row
    /// that renders an inline row error) still return `Ok(Some(el))` and remain world-space
    /// content; no log-delta heuristics are used, and memo-hit frames always refresh the
    /// recorded status.
    pub fn view<S: 'static>(&self, cx: &Cx<S>) -> El {
        self.settle_candidate_if_failed();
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

    /// Render one Element node's export `export(view, props)` through Rune's memoized
    /// render path. Returns `None` (and logs one bounded diagnostic per node/state) when the
    /// owning content is unavailable, the export is missing, the export fails, or it returns no
    /// element. Successful surfaces are memoized by node/state/script version so steady and
    /// camera-only frames do not enter the VM.
    pub(crate) fn render_element<S: 'static>(
        &self,
        cx: &Cx<S>,
        node: NodeId,
        export: &str,
        props: &serde_json::Value,
        state_version: u64,
    ) -> Option<El> {
        self.settle_candidate_if_failed();
        let pending = self.runtime.has_pending();
        let error_state = self.script.error().is_some() || self.surface_error.get();
        let vm_id = self.script.vm_id();
        let script_live = self.script_live.get();
        let phase_tag = if pending {
            1
        } else if error_state {
            2
        } else if vm_id.is_none() || !script_live {
            3
        } else {
            0
        };
        let content_generation = self.runtime.active_generation();
        let signature = ElementFailureSignature {
            vm_id,
            content_generation,
            state_version,
            export: export.to_owned(),
            phase_tag,
        };
        if self
            .element_failures
            .borrow()
            .get(&node)
            .is_some_and(|cached| *cached == signature)
        {
            return None;
        }
        let unavailable = match phase_tag {
            1 => Some("render unavailable: content is reloading"),
            2 => Some("render unavailable: content is in error-card state"),
            3 => Some("render unavailable: content has no live VM"),
            _ => None,
        };
        if let Some(reason) = unavailable {
            self.record_element_failure(node, signature, reason);
            return None;
        }
        let Some(vm_id_value) = vm_id else {
            self.record_element_failure(
                node,
                signature,
                "render unavailable: content has no live VM",
            );
            return None;
        };
        let function = {
            let key = (vm_id_value, export.to_owned());
            let cached = {
                let mut cache = self.element_fns.borrow_mut();
                if let Some((cached_vm, _)) = cache.keys().next()
                    && *cached_vm != vm_id_value
                {
                    cache.clear();
                }
                cache.get(&key).cloned()
            };
            if let Some(function) = cached {
                Some(function)
            } else {
                let fetched = self.script.module().and_then(|module| {
                    self.script
                        .with_ctx(|ctx| module.get_fn(ctx, export))
                        .flatten()
                });
                if let Some(function) = &fetched {
                    self.element_fns.borrow_mut().insert(key, function.clone());
                }
                fetched
            }
        };
        let Some(function) = function else {
            self.record_element_failure(
                node,
                signature,
                &format!("render unavailable: missing export {export}"),
            );
            return None;
        };
        let dark = cx.system_dark();
        let reduced = cx.is_reduced_motion();
        self.script.set_reduced_motion(reduced);
        let script_version = self.script.version();
        let memo_id = format!("element-{}", node.0);
        let version = element_memo_version(vm_id_value, script_version, state_version);
        let outer_capture = self.log_capture.borrow_mut().take();
        *self.log_capture.borrow_mut() = Some(Vec::new());
        let result = self
            .script
            .render_fn_with::<S>(&memo_id, version, dark, &function, |ctx| {
                vec![Data::from_json(props).to_val(ctx)]
            });
        let captured = self.log_capture.borrow_mut().take().unwrap_or_default();
        *self.log_capture.borrow_mut() = outer_capture;
        let mut filtered = captured;
        if let Err(error) = &result
            && let Some(index) = filtered.iter().rposition(|(level, message)| {
                *level == LogLevel::Error && message == &error.message
            })
        {
            filtered.remove(index);
        }
        match self.log_capture.borrow_mut().as_mut() {
            Some(existing) => existing.extend(filtered),
            None => {
                let mut logs = self.logs.borrow_mut();
                for (_, message) in filtered {
                    logs.push(message);
                }
            }
        }
        match result {
            Ok(Some(el)) => {
                self.element_failures.borrow_mut().remove(&node);
                Some(el)
            }
            Ok(None) => {
                self.record_element_failure(
                    node,
                    signature,
                    "render unavailable: export returned no element",
                );
                None
            }
            Err(error) => {
                self.record_element_failure(
                    node,
                    signature,
                    &format!("render failed: {}", error.summary()),
                );
                None
            }
        }
    }

    fn record_element_failure(
        &self,
        node: NodeId,
        signature: ElementFailureSignature,
        reason: &str,
    ) {
        let body = format!("element node#{} {reason}", node.0);
        let message = bounded_element_diagnostic(&body);
        let key = ElementDiagnosticKey {
            state_version: signature.state_version,
            export: signature.export.clone(),
            message: message.clone(),
        };
        self.element_failures.borrow_mut().insert(node, signature);
        let should_log = {
            let mut diagnostics = self.element_diagnostics.borrow_mut();
            if diagnostics.get(&node) == Some(&key) {
                false
            } else {
                diagnostics.insert(node, key);
                true
            }
        };
        if should_log {
            self.logs.borrow_mut().push(message);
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
        self.settle_candidate_if_failed();
        let reconciled = self.reconcile_script_reloads();
        let changed = self.script.poll(now, tx);
        reconciled || changed
    }

    /// Deliver a valid config snapshot to the mounted script's `config-changed` signal. A
    /// listener may register tools/attach controllers, so queued controller events are
    /// delivered after the signal returns.
    pub fn fire_config_changed(&self, value: &serde_json::Value) -> bool {
        let fired = self.script.fire(
            CONFIG_CHANGED_SIGNAL,
            std::iter::once_with(|| Data::from_json(value)),
        );
        self.drain_node_events();
        let _ = self.drain_signals();
        fired
    }

    /// Call one content-VM signal handler export with one plain JSON payload argument,
    /// capturing console output and suppressing Rune's duplicate query-error line on failure.
    /// The handler result is ignored; only success/failure is reported.
    pub(crate) fn call_signal_handler(
        &self,
        export: &str,
        payload: &serde_json::Value,
    ) -> Result<(), String> {
        if !self.script_live.get() {
            return Err("content VM is not live".to_owned());
        }
        if self.script.error().is_some() {
            return Err("content VM is in error state".to_owned());
        }
        if self.script.vm_id().is_none() {
            return Err("content VM is not running".to_owned());
        }
        if self.script.is_entered() {
            return Err("content VM is currently entered".to_owned());
        }
        *self.log_capture.borrow_mut() = Some(Vec::new());
        let result = self.script.query(export, [Data::from_json(payload)]);
        let captured = self.log_capture.borrow_mut().take().unwrap_or_default();
        let mut filtered = captured;
        if let Err(error) = &result
            && let Some(index) = filtered.iter().rposition(|(level, message)| {
                *level == LogLevel::Error && message == &error.message
            })
        {
            filtered.remove(index);
        }
        {
            let mut logs = self.logs.borrow_mut();
            for (_, message) in filtered {
                logs.push(message);
            }
        }
        result
            .map(|_| ())
            .map_err(|error| error.summary().to_owned())
    }

    /// Reconcile framework-initiated (error-card) reloads and pending candidate state without
    /// touching disk; always safe to run every poll.
    pub(crate) fn poll_reconcile(&self) -> bool {
        self.settle_candidate_if_failed();
        self.reconcile_script_reloads()
    }

    /// Re-read the script directory once. When its files differ from the last attempted
    /// snapshot, attempt a hot reload (which carries hot state and disposes the old VM).
    /// Returns true only when a reload succeeded and the rendered content may change.
    pub fn poll_sources(&self) -> bool {
        let changed = self.poll_reconcile();
        let scanned = self.poll_source_scan();
        changed || scanned
    }

    /// Disk source scan half of [`Self::poll_sources`] (scheduled on the host watch cadence).
    /// Returns true when a reload succeeded or failure-drained signals are pending.
    pub(crate) fn poll_source_scan(&self) -> bool {
        let Some(sources) = self.scan_sources() else {
            return false;
        };
        // Record the attempted snapshot before reloading so a failing snapshot is not
        // retried every poll; the next distinct file change can recover. Candidate boot
        // side effects are generation-tagged and either committed (old generation cleanup)
        // or rolled back below. Node runtime sources swap in lockstep with the content VM so
        // node VMs created by candidate top-level/enter use the attempted snapshot.
        *self.last_sources.borrow_mut() = sources.clone();
        let previous_sources = self.node_runtime.sources();
        self.node_runtime.set_sources(sources.clone());
        match self.script.reload(sources) {
            Ok(_) => {
                let after = self.script.metrics().reloads;
                self.observed_script_reloads.set(after);
                self.reloads.set(self.reloads.get().saturating_add(1));
                self.script_live.set(true);
                self.exited.set(false);
                let _ = self.runtime.commit_pending();
                self.node_runtime.set_sources(self.script.sources());
                self.call_optional("enter");
                self.call_optional("ready");
                self.drain_node_events();
                let _ = self.drain_signals();
                true
            }
            Err(error) => {
                let _ = self.runtime.rollback_pending();
                self.node_runtime.set_sources(previous_sources);
                let message = format!(
                    "hippocompass-host: content reload failed for {}: {}",
                    self.source_dir.display(),
                    error.summary()
                );
                self.push_error(message);
                self.drain_signals()
            }
        }
    }

    /// Explicit unmount/shutdown: invoke optional `exit` once and remove owned controllers,
    /// scripted tools, and stale queued controller events. Never called on reload.
    pub fn unmount(&self) {
        self.exit_node();
        if self.runtime.has_pending() {
            if self.script.error().is_some() {
                let _ = self.runtime.rollback_pending();
            } else {
                let _ = self.runtime.commit_pending();
            }
        }
        self.runtime.cleanup_all_owned();
        self.node_runtime.dispose_all();
    }

    fn drain_node_events(&self) {
        if let Some(scene) = SceneHandle::from_weak(&self.weak_scene) {
            drain_controller_events(&scene);
        }
    }

    /// Account for successful reloads initiated outside the host source watcher (the framework
    /// error card's Reload button calls `Script::reload_from_card` directly). Runs the same
    /// VM-live/cleanup/enter/ready transition as a host reload and keeps host reload count in
    /// sync.
    fn reconcile_script_reloads(&self) -> bool {
        self.settle_candidate_if_failed();
        let current = self.script.metrics().reloads;
        let observed = self.observed_script_reloads.get();
        if current <= observed {
            return false;
        }
        self.observed_script_reloads.set(current);
        self.reloads
            .set(self.reloads.get().saturating_add(current - observed));
        let _ = self.runtime.commit_pending();
        self.node_runtime.set_sources(self.script.sources());
        self.script_live.set(true);
        self.exited.set(false);
        self.call_optional("enter");
        self.call_optional("ready");
        self.drain_node_events();
        let _ = self.drain_signals();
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

/// Bound a host Element render diagnostic to a fixed character budget.
pub(crate) fn bounded_element_diagnostic(body: &str) -> String {
    const PREFIX: &str = "hippocompass-host: ";
    let remaining = MAX_ELEMENT_DIAGNOSTIC_CHARS.saturating_sub(PREFIX.len());
    let mut out = String::with_capacity(MAX_ELEMENT_DIAGNOSTIC_CHARS);
    out.push_str(PREFIX);
    if body.chars().count() <= remaining {
        out.push_str(body);
    } else {
        let keep = remaining.saturating_sub(3);
        out.extend(body.chars().take(keep));
        out.push_str("...");
    }
    out
}

fn element_memo_version(vm_id: u64, script_version: u64, state_version: u64) -> u64 {
    (state_version.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ script_version.wrapping_mul(0xBF58_476D_1CE4_E5B9))
    .rotate_left(23)
        ^ vm_id.wrapping_mul(0x94D0_49BB_1331_11EB)
}

impl Drop for ContentUnit {
    fn drop(&mut self) {
        self.unmount();
    }
}
