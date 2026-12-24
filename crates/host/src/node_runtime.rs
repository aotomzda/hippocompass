//! Host-managed per-node VM runtime: visibility/pause/culling state machine, frozen per-node
//! VM clocks, node-scoped lifecycle, render dispatch, and generation-safe cleanup.
//!
//! One \`NodeRuntime\` belongs to a mounted content unit and tracks only that content's owned
//! \`Element\` nodes. It owns:
//!
//! - runtime-only pause state (offscreen timers, active auto-pause, background-wake flags) and
//!   the derived \`ElementRuntimeState\` published into \`RootScene\` for snapshots/revisions;
//! - per-scripted-node \`Script\` VMs (\`ScriptOptions\` with \`@app/camera\`, \`@app/config\`, and a
//!   subtree-scoped \`@app/nodes\`; no \`@app/tools\`, no \`@app/signals\`) with virtual frame clocks
//!   that freeze while logic is paused;
//! - node VM lifecycle (\`enter\`/\`ready\`/\`exit\`), render dispatch with memoization and bounded
//!   diagnostics, and cleanup on detach/reload/unmount.
//!
//! The runtime never persists anything; pause/groups/script/bounds are runtime-only Element
//! state reconstructed by scripts after reload.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rune::{Cx, El, Tx};
use rune_psychoscript::{Data, ErrorKind, JsFn, LogLevel, Script, ScriptOptions, Sources};
use serde_json::Value;

use crate::camera::CameraHandle;
use crate::capabilities::{self, CONFIG_CHANGED_SIGNAL};
use crate::config::{ConfigStore, LogBuffer};
use crate::content::bounded_element_diagnostic;
use crate::content_runtime::ContentRuntime;
use crate::scene::{
    ElementRuntimeState, ManualPause, NodeId, NodeSnapshot, NodeStateSnapshot, PauseMode,
    SceneHandle, WeakScene,
};
use crate::viewport::Rect;

/// Runtime-only per-Element pause state tracked by the node runtime.
#[derive(Clone, Copy, Debug, Default)]
struct PauseRuntime {
    offscreen_since: Option<f64>,
    auto_pause: PauseMode,
    background_wake: bool,
    wake_suppressed: bool,
    effective_wake_since: Option<f64>,
    foreground_wake: bool,
    wake_poll_served: bool,
    last_logic_paused: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct NodeRenderFailureSig {
    vm_id: Option<u64>,
    phase: u8,
    state_version: u64,
    export: String,
}

struct NodeVm {
    node: NodeId,
    script_path: String,
    script: Script,
    clock_offset: Cell<f64>,
    paused_at: Cell<Option<f64>>,
    vm_entered: Cell<bool>,
    vm_ready: Cell<bool>,
    boot_failed: Cell<bool>,
    fns: RefCell<HashMap<(u64, String), JsFn>>,
    failures: RefCell<HashMap<NodeId, NodeRenderFailureSig>>,
    diagnostics: RefCell<HashSet<String>>,
    logs: LogBuffer,
    suppress_log: Rc<RefCell<Option<String>>>,
    log_capture: Rc<RefCell<Option<Vec<(LogLevel, String)>>>>,
}

impl NodeVm {
    fn update_clock(&self, paused: bool, now: f64) {
        if paused {
            if self.paused_at.get().is_none() {
                self.paused_at.set(Some(now));
            }
        } else if let Some(paused_at) = self.paused_at.take() {
            let elapsed = (now - paused_at).max(0.0);
            let offset = self.clock_offset.get();
            self.clock_offset.set(if offset + elapsed > offset {
                offset + elapsed
            } else {
                offset
            });
        }
    }

    fn virtual_now(&self, now: f64) -> f64 {
        now - self.clock_offset.get()
    }

    fn healthy(&self) -> bool {
        !self.boot_failed.get() && self.script.error().is_none() && self.script.vm_id().is_some()
    }

    fn push_diagnostic(&self, dedup_key: String, message: String) {
        if self.diagnostics.borrow_mut().insert(dedup_key) {
            self.logs.borrow_mut().push(message);
        }
    }

    fn call_optional(&self, export: &str) -> bool {
        let expected_missing = format!("no function {export}");
        *self.log_capture.borrow_mut() = Some(Vec::new());
        *self.suppress_log.borrow_mut() = Some(expected_missing);
        let result = self.script.query(export, []);
        *self.suppress_log.borrow_mut() = None;
        let captured = self.log_capture.borrow_mut().take().unwrap_or_default();
        let mut filtered = captured;
        match &result {
            Ok(_) => {
                let mut logs = self.logs.borrow_mut();
                for (_, message) in filtered {
                    logs.push(message);
                }
                true
            }
            Err(error) => {
                if let Some(index) = filtered.iter().rposition(|(level, message)| {
                    *level == LogLevel::Error && message == &error.message
                }) {
                    filtered.remove(index);
                }
                {
                    let mut logs = self.logs.borrow_mut();
                    for (_, message) in filtered {
                        logs.push(message);
                    }
                }
                if error.kind != ErrorKind::Missing {
                    let message = bounded_element_diagnostic(&format!(
                        "node element node#{} {} failed: {}",
                        self.node.0,
                        export,
                        error.summary()
                    ));
                    self.push_diagnostic(
                        format!("lifecycle:{}:{}:{}", export, error.summary(), message),
                        message,
                    );
                }
                false
            }
        }
    }

    fn record_render_failure(
        &self,
        target: NodeId,
        export: &str,
        state_version: u64,
        vm_id: Option<u64>,
        phase: u8,
        reason: &str,
    ) {
        let signature = NodeRenderFailureSig {
            vm_id,
            phase,
            state_version,
            export: export.to_owned(),
        };
        self.failures.borrow_mut().insert(target, signature);
        let message = bounded_element_diagnostic(&format!("element node#{} {reason}", target.0));
        let key = format!("{}:{}:{}:{}", target.0, state_version, export, message);
        self.push_diagnostic(key, message);
    }
}

/// Per-content host runtime for Element pause/culling and scripted node VMs.
pub(crate) struct NodeRuntime {
    owner: NodeId,
    weak_scene: WeakScene,
    camera: Rc<CameraHandle>,
    config: Rc<ConfigStore>,
    logs: LogBuffer,
    sources: RefCell<Sources>,
    now: Cell<f64>,
    pause: RefCell<HashMap<NodeId, PauseRuntime>>,
    vms: RefCell<HashMap<NodeId, Rc<NodeVm>>>,
    creating: RefCell<HashSet<NodeId>>,
    last_preorder: RefCell<Vec<NodeId>>,
    tick_awake: RefCell<HashSet<NodeId>>,
}

impl NodeRuntime {
    pub(crate) fn new(
        owner: NodeId,
        weak_scene: WeakScene,
        camera: Rc<CameraHandle>,
        config: Rc<ConfigStore>,
        logs: LogBuffer,
        sources: Sources,
        initial_now: f64,
    ) -> Rc<Self> {
        Rc::new(Self {
            owner,
            weak_scene,
            camera,
            config,
            logs,
            sources: RefCell::new(sources),
            now: Cell::new(initial_now),
            pause: RefCell::new(HashMap::new()),
            vms: RefCell::new(HashMap::new()),
            creating: RefCell::new(HashSet::new()),
            last_preorder: RefCell::new(Vec::new()),
            tick_awake: RefCell::new(HashSet::new()),
        })
    }

    pub(crate) fn sources(&self) -> Sources {
        self.sources.borrow().clone()
    }

    pub(crate) fn set_sources(&self, sources: Sources) {
        *self.sources.borrow_mut() = sources;
    }

    /// Remove VM/pause state for nodes that no longer exist in the scene (used after failed
    /// initial starts where the owner Content node was not attached yet).
    pub(crate) fn prune_missing_vms(&self, scene: &SceneHandle) {
        let owned_elements: HashSet<NodeId> = scene
            .nodes()
            .into_iter()
            .filter(|node| {
                matches!(
                    &node.state,
                    NodeStateSnapshot::Element { owner_content, .. }
                        if *owner_content == self.owner
                )
            })
            .map(|node| node.id)
            .collect();
        let scripted: HashSet<NodeId> = scene
            .nodes()
            .into_iter()
            .filter(|node| {
                matches!(
                    &node.state,
                    NodeStateSnapshot::Element { owner_content, script: Some(_), .. }
                        if *owner_content == self.owner
                )
            })
            .map(|node| node.id)
            .collect();
        let preorder = self.last_preorder.borrow().clone();
        let positions: HashMap<NodeId, usize> = preorder
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, index))
            .collect();
        let mut stale: Vec<(NodeId, Rc<NodeVm>)> = self
            .vms
            .borrow()
            .iter()
            .filter(|(id, _)| !scripted.contains(id))
            .map(|(id, vm)| (*id, Rc::clone(vm)))
            .collect();
        // Deterministic bottom-up (reverse pre-order) cleanup order; fall back to descending
        // node ids for entries absent from the last known tree snapshot.
        stale.sort_by(|(left_id, _), (right_id, _)| {
            match (positions.get(left_id), positions.get(right_id)) {
                (Some(left), Some(right)) => right.cmp(left),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => right_id.cmp(left_id),
            }
        });
        for (id, vm) in stale {
            let paused = self
                .pause
                .borrow()
                .get(&id)
                .is_some_and(|pr| pr.last_logic_paused);
            if !paused
                && vm.vm_entered.get()
                && vm.script.error().is_none()
                && !vm.script.is_entered()
            {
                vm.call_optional("exit");
            }
        }
        self.vms.borrow_mut().retain(|id, _| scripted.contains(id));
        self.pause
            .borrow_mut()
            .retain(|id, _| owned_elements.contains(id));
    }

    /// Drop all VM and pause runtime state (unmount/shutdown/cleanup).
    pub(crate) fn dispose_all(&self) {
        self.vms.borrow_mut().clear();
        self.pause.borrow_mut().clear();
        self.creating.borrow_mut().clear();
    }

    fn scene(&self) -> Option<SceneHandle> {
        SceneHandle::from_weak(&self.weak_scene)
    }

    fn snapshot_for_owner(&self, scene: &SceneHandle, id: NodeId) -> Option<NodeSnapshot> {
        let snapshot = scene.node(id)?;
        match &snapshot.state {
            NodeStateSnapshot::Element { owner_content, .. } if *owner_content == self.owner => {
                Some(snapshot)
            }
            _ => None,
        }
    }

    fn vm_for(&self, id: NodeId) -> Option<Rc<NodeVm>> {
        self.vms.borrow().get(&id).cloned()
    }

    /// Resolve visibility/timeout/effective pause for every owned Element and publish derived
    /// runtime status into the scene (single revision bump when anything changed).
    fn resolve_runtimes(&self, scene: &SceneHandle, now: f64) -> bool {
        let snapshots = scene.nodes();
        if snapshots.is_empty() {
            return false;
        }
        *self.last_preorder.borrow_mut() = snapshots.iter().map(|node| node.id).collect();
        let index: HashMap<NodeId, usize> = snapshots
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id, i))
            .collect();
        let visible_rect = self.camera.view_transform().visible_world_rect(0.0);
        // Known subtree visibility: only Elements with known bounds that intersect the
        // visible world rect contribute known-visible to ancestors. An unbounded Element is
        // unknown (it disables its own auto-pause) and never pins ancestors visible.
        let mut subtree_visible = vec![false; snapshots.len()];
        for (i, node) in snapshots.iter().enumerate() {
            if matches!(node.state, NodeStateSnapshot::Element { .. }) {
                let own_visible = node.bounds.is_some_and(|bounds| {
                    rects_intersect_positive(bounds, visible_rect)
                });
                subtree_visible[i] = own_visible;
            }
        }
        for i in (0..snapshots.len()).rev() {
            if subtree_visible[i]
                && let Some(parent) = snapshots[i].parent
                && let Some(&parent_index) = index.get(&parent)
            {
                subtree_visible[parent_index] = true;
            }
        }

        let mut eff_pause: HashMap<NodeId, PauseMode> = HashMap::new();
        let mut eff_bg: HashMap<NodeId, bool> = HashMap::new();
        let mut manual_hold: HashMap<NodeId, bool> = HashMap::new();
        let mut updates: Vec<(NodeId, ElementRuntimeState)> = Vec::new();
        let mut pause = self.pause.borrow_mut();
        for (i, node) in snapshots.iter().enumerate() {
            let parent_eff = node
                .parent
                .and_then(|parent| eff_pause.get(&parent).copied())
                .unwrap_or(PauseMode::Off);
            let parent_bg = node
                .parent
                .and_then(|parent| eff_bg.get(&parent).copied())
                .unwrap_or(false);
            let parent_manual = node
                .parent
                .and_then(|parent| manual_hold.get(&parent).copied())
                .unwrap_or(false);
            match &node.state {
                NodeStateSnapshot::Element {
                    owner_content,
                    pause: config,
                    runtime: existing,
                    ..
                } if *owner_content == self.owner => {
                    let visible = subtree_visible[i];
                    let pr = pause.entry(node.id).or_default();
                    if node.bounds.is_none() {
                        // Unknown visibility: never auto-paused on its own.
                        pr.offscreen_since = None;
                        pr.auto_pause = PauseMode::Off;
                    } else if visible {
                        pr.offscreen_since = None;
                        pr.auto_pause = PauseMode::Off;
                    } else {
                        let since = *pr.offscreen_since.get_or_insert(now);
                        let elapsed_ms = ((now - since).max(0.0)) * 1000.0;
                        pr.auto_pause = match config.mode {
                            PauseMode::Off => PauseMode::Off,
                            PauseMode::Render
                                if elapsed_ms >= config.timeout_ms =>
                            {
                                PauseMode::Render
                            }
                            PauseMode::Full if elapsed_ms >= config.timeout_ms => PauseMode::Full,
                            _ => PauseMode::Off,
                        };
                    }
                    let manual = config.manual.to_pause_mode();
                    let local = manual.strongest(pr.auto_pause);
                    if pr.foreground_wake
                        && (!visible || parent_manual || config.manual != ManualPause::None)
                    {
                        pr.foreground_wake = false;
                    }
                    let effective = if pr.foreground_wake {
                        PauseMode::Off
                    } else {
                        parent_eff.strongest(local)
                    };
                    let raw_wake = (pr.background_wake || parent_bg) && !pr.wake_suppressed;
                    let mut background_wake = false;
                    if effective != PauseMode::Full {
                        pr.background_wake = false;
                        pr.wake_suppressed = false;
                        pr.effective_wake_since = None;
                        pr.wake_poll_served = false;
                    } else if raw_wake {
                        background_wake = true;
                        if pr.effective_wake_since.is_none() {
                            pr.effective_wake_since = Some(now);
                            pr.wake_poll_served = false;
                        }
                    } else {
                        pr.effective_wake_since = None;
                        pr.wake_poll_served = false;
                    }
                    let logic_paused = effective == PauseMode::Full && !background_wake;
                    pr.last_logic_paused = logic_paused;
                    let runtime = ElementRuntimeState {
                        visible,
                        render_culled: effective != PauseMode::Off,
                        logic_paused,
                        background_wake,
                        effective_mode: effective,
                    };
                    eff_pause.insert(node.id, effective);
                    eff_bg.insert(node.id, background_wake);
                    manual_hold
                        .insert(node.id, parent_manual || config.manual != ManualPause::None);
                    if runtime != *existing {
                        updates.push((node.id, runtime));
                    }
                }
                NodeStateSnapshot::Element {
                    runtime: existing, ..
                } => {
                    let effective = parent_eff.strongest(existing.effective_mode);
                    eff_pause.insert(node.id, effective);
                    let background_wake = effective == PauseMode::Full
                        && (parent_bg || existing.background_wake);
                    eff_bg.insert(node.id, background_wake);
                    manual_hold.insert(node.id, parent_manual);
                }
                _ => {
                    eff_pause.insert(node.id, parent_eff);
                    eff_bg.insert(node.id, parent_bg && parent_eff == PauseMode::Full);
                    manual_hold.insert(node.id, parent_manual);
                }
            }
        }
        let owned_ids: HashSet<NodeId> = snapshots
            .iter()
            .filter_map(|node| match &node.state {
                NodeStateSnapshot::Element { owner_content, .. }
                    if *owner_content == self.owner =>
                {
                    Some(node.id)
                }
                _ => None,
            })
            .collect();
        pause.retain(|id, _| owned_ids.contains(id));
        drop(pause);
        if updates.is_empty() {
            false
        } else {
            scene.apply_element_runtimes(&updates)
        }
    }

    /// Ensure scripted node VMs exist, prune removed nodes, synchronize lifecycle exports and
    /// per-node clocks against the resolved runtime state.
    fn sync_vms(self: &Rc<Self>, scene: &SceneHandle, cr: &ContentRuntime) -> bool {
        self.prune_missing_vms(scene);
        let now = self.now.get();
        let snapshots = scene.nodes();
        let mut ran_lifecycle = false;
        for snapshot in snapshots {
            let NodeStateSnapshot::Element {
                owner_content,
                script: Some(script_path),
                ..
            } = &snapshot.state
            else {
                continue;
            };
            if *owner_content != self.owner {
                continue;
            }
            let generation = cr
                .element_generation(snapshot.id)
                .unwrap_or_else(|| cr.active_generation());
            let Some(vm) = self.ensure_vm(scene, cr, snapshot.id, script_path, generation) else {
                continue;
            };
            let Some(fresh) = self.snapshot_for_owner(scene, snapshot.id) else {
                continue;
            };
            if self.sync_single_vm(scene, &fresh, &vm, now) {
                ran_lifecycle = true;
            }
        }
        ran_lifecycle
    }

    fn sync_single_vm(
        &self,
        _scene: &SceneHandle,
        snapshot: &NodeSnapshot,
        vm: &Rc<NodeVm>,
        now: f64,
    ) -> bool {
        let NodeStateSnapshot::Element { runtime, .. } = &snapshot.state else {
            return false;
        };
        let paused = runtime.logic_paused;
        vm.update_clock(paused, now);
        let healthy = vm.healthy();
        let host_entered = snapshot.lifecycle.entered;
        let host_ready = snapshot.lifecycle.ready;
        let mut ran = false;
        if !host_entered {
            if vm.vm_entered.get() {
                if !paused && healthy && !vm.script.is_entered() {
                    vm.call_optional("exit");
                    ran = true;
                }
                vm.vm_entered.set(false);
                vm.vm_ready.set(false);
            }
        } else {
            if !vm.vm_entered.get() && !paused && healthy && !vm.script.is_entered() {
                vm.call_optional("enter");
                vm.vm_entered.set(true);
                vm.vm_ready.set(false);
                ran = true;
            }
            if vm.vm_entered.get()
                && host_ready
                && !vm.vm_ready.get()
                && !paused
                && healthy
                && !vm.script.is_entered()
            {
                vm.call_optional("ready");
                vm.vm_ready.set(true);
                ran = true;
            }
        }
        ran
    }

    fn ensure_vm(
        self: &Rc<Self>,
        _scene: &SceneHandle,
        cr: &ContentRuntime,
        id: NodeId,
        script_path: &str,
        generation: u64,
    ) -> Option<Rc<NodeVm>> {
        if let Some(vm) = self.vm_for(id) {
            if vm.script_path == script_path {
                return Some(vm);
            }
            self.vms.borrow_mut().remove(&id);
        }
        if !self.creating.borrow_mut().insert(id) {
            return None;
        }
        let sources = self.sources.borrow().clone().entry(script_path);
        let suppress_log: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let on_log_suppress = Rc::clone(&suppress_log);
        let log_capture: Rc<RefCell<Option<Vec<(LogLevel, String)>>>> =
            Rc::new(RefCell::new(None));
        let on_log_capture = Rc::clone(&log_capture);
        let on_log_logs = Rc::clone(&self.logs);
        let setup_camera = Rc::clone(&self.camera);
        let setup_config = Rc::clone(&self.config);
        let setup_weak_scene = self.weak_scene.clone();
        let setup_runtime = cr.clone();
        let setup_node_runtime = Rc::downgrade(self);
        let setup_owner = self.owner;
        let setup_generation = generation;
        let options = ScriptOptions::new()
            .setup(move |host| {
                capabilities::register_camera_and_config(host, &setup_camera, &setup_config)?;
                crate::editor_api::register_node_nodes_module(
                    host,
                    setup_owner,
                    id,
                    &setup_weak_scene,
                    &setup_runtime,
                    &setup_node_runtime,
                    setup_generation,
                )?;
                Ok(())
            })
            .on_log(move |level: LogLevel, message: &str| {
                if on_log_suppress.borrow().as_deref() == Some(message) {
                    return;
                }
                let mut capture = on_log_capture.borrow_mut();
                if let Some(buffer) = capture.as_mut() {
                    buffer.push((level, message.to_owned()));
                    return;
                }
                drop(capture);
                on_log_logs.borrow_mut().push(message.to_owned());
            });
        let script = Script::with_options(&format!("node:{}", id.0), sources, options);
        self.creating.borrow_mut().remove(&id);
        let start_error = script.error();
        let boot_failed = start_error.is_some();
        if let Some(error) = &start_error {
            let message = bounded_element_diagnostic(&format!(
                "node element node#{} failed to start: {}",
                id.0,
                error.summary()
            ));
            self.logs.borrow_mut().push(message);
        }
        let vm = Rc::new(NodeVm {
            node: id,
            script_path: script_path.to_owned(),
            script,
            clock_offset: Cell::new(self.now.get()),
            paused_at: Cell::new(None),
            vm_entered: Cell::new(false),
            vm_ready: Cell::new(false),
            boot_failed: Cell::new(boot_failed),
            fns: RefCell::new(HashMap::new()),
            failures: RefCell::new(HashMap::new()),
            diagnostics: RefCell::new(HashSet::new()),
            logs: Rc::clone(&self.logs),
            suppress_log,
            log_capture,
        });
        self.vms.borrow_mut().insert(id, Rc::clone(&vm));
        Some(vm)
    }

    /// Resolve pause/visibility runtime state and synchronize VMs/lifecycle immediately at the
    /// current stored host time.
    pub(crate) fn resolve_and_sync(
        self: &Rc<Self>,
        scene: &SceneHandle,
        cr: &ContentRuntime,
    ) -> bool {
        let now = self.now.get();
        let runtime_changed = self.resolve_runtimes(scene, now);
        let lifecycle_ran = self.sync_vms(scene, cr);
        let runtime_changed_after = self.resolve_runtimes(scene, now);
        runtime_changed || lifecycle_ran || runtime_changed_after
    }

    pub(crate) fn tick(
        self: &Rc<Self>,
        scene: &SceneHandle,
        cr: &ContentRuntime,
        now: f64,
        tx: &mut Tx,
    ) -> bool {
        self.now.set(now);
        let mut changed = false;
        if self.resolve_runtimes(scene, now) {
            changed = true;
        }
        if self.sync_vms(scene, cr) {
            changed = true;
        }
        if self.resolve_runtimes(scene, now) {
            changed = true;
        }

        // Remember which background-woken Elements were logic-awake when this frame's
        // tree-order poll runs; finish_tick only marks a wake origin as poll-served if the
        // tree poll actually observed it awake.
        {
            let mut tick_awake = self.tick_awake.borrow_mut();
            tick_awake.clear();
            for node in scene.nodes() {
                let NodeStateSnapshot::Element {
                    owner_content,
                    runtime,
                    ..
                } = &node.state
                else {
                    continue;
                };
                if *owner_content == self.owner
                    && runtime.effective_mode == PauseMode::Full
                    && runtime.background_wake
                    && !runtime.logic_paused
                {
                    tick_awake.insert(node.id);
                }
            }
        }

        let order = scene.order();
        for id in order {
            let Some(snapshot) = self.snapshot_for_owner(scene, id) else {
                continue;
            };
            let NodeStateSnapshot::Element {
                script: Some(_),
                runtime,
                ..
            } = &snapshot.state
            else {
                continue;
            };
            let Some(vm) = self.vm_for(id) else {
                continue;
            };
            let paused = runtime.logic_paused;
            vm.update_clock(paused, now);
            if paused || !vm.healthy() {
                continue;
            }
            let vnow = vm.virtual_now(now);
            if vm.script.poll(vnow, tx) {
                changed = true;
            }
        }

        changed
    }

    /// Finish one host frame after the tree-order poll and event drain: deliver a poll
    /// opportunity to non-scripted background-woken Elements, then auto re-quiesce wake origins
    /// when all woken scripted descendants have no pending work or the wake origin's timeout
    /// window elapsed.
    pub(crate) fn finish_tick(
        self: &Rc<Self>,
        scene: &SceneHandle,
        cr: &ContentRuntime,
        now: f64,
    ) -> bool {
        self.now.set(now);
        let snapshots = scene.nodes();
        if snapshots.is_empty() {
            return false;
        }
        let index: HashMap<NodeId, usize> = snapshots
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id, i))
            .collect();

        // Wake origins that were logic-awake when this frame's tree-order poll ran have now
        // had their poll opportunity (non-scripted Elements queued/drained their poll event;
        // scripted VMs were polled in tick).
        {
            let tick_awake = self.tick_awake.borrow();
            let mut pause = self.pause.borrow_mut();
            for node in &snapshots {
                let NodeStateSnapshot::Element {
                    owner_content,
                    runtime,
                    ..
                } = &node.state
                else {
                    continue;
                };
                if *owner_content != self.owner
                    || runtime.effective_mode != PauseMode::Full
                    || !runtime.background_wake
                    || runtime.logic_paused
                    || !tick_awake.contains(&node.id)
                {
                    continue;
                }
                if let Some(pr) = pause.get_mut(&node.id)
                    && pr.background_wake
                {
                    pr.wake_poll_served = true;
                }
            }
        }

        // Bottom-up accounting of pending scripted node-VM work among woken Elements.
        let mut subtree_pending = vec![false; snapshots.len()];
        for (i, node) in snapshots.iter().enumerate() {
            let NodeStateSnapshot::Element {
                owner_content,
                script,
                runtime,
                ..
            } = &node.state
            else {
                continue;
            };
            if *owner_content != self.owner
                || script.is_none()
                || runtime.effective_mode != PauseMode::Full
                || !runtime.background_wake
                || runtime.logic_paused
            {
                continue;
            }
            if let Some(vm) = self.vm_for(node.id)
                && vm.healthy()
                && vm.script.next_deadline().is_some()
            {
                subtree_pending[i] = true;
            }
        }
        for i in (0..snapshots.len()).rev() {
            if subtree_pending[i]
                && let Some(parent) = snapshots[i].parent
                && let Some(&parent_index) = index.get(&parent)
            {
                subtree_pending[parent_index] = true;
            }
        }

        let mut requiesce: Vec<NodeId> = Vec::new();
        {
            let pause_map = self.pause.borrow();
            for (i, node) in snapshots.iter().enumerate() {
                let NodeStateSnapshot::Element {
                    owner_content,
                    pause: config,
                    script,
                    runtime,
                    ..
                } = &node.state
                else {
                    continue;
                };
                if *owner_content != self.owner
                    || runtime.effective_mode != PauseMode::Full
                    || !runtime.background_wake
                    || runtime.logic_paused
                {
                    continue;
                }
                let Some(pr) = pause_map.get(&node.id) else {
                    continue;
                };
                if !pr.background_wake {
                    // Inherited wake follows its wake origin; it does not re-quiesce alone.
                    continue;
                }
                let wake_since = pr.effective_wake_since.unwrap_or(now);
                let has_window = config.mode != PauseMode::Off || config.timeout_ms > 0.0;
                let window_elapsed =
                    has_window && now >= wake_since + config.timeout_ms / 1000.0;
                let pending = subtree_pending[i];
                let keep_wake = if !pr.wake_poll_served {
                    // Give the wake one tick/poll opportunity before quiescing.
                    true
                } else if window_elapsed {
                    false
                } else if script.is_some() {
                    pending
                } else if has_window {
                    true
                } else {
                    pending
                };
                if !keep_wake {
                    requiesce.push(node.id);
                }
            }
        }
        if !requiesce.is_empty() {
            {
                let mut pause = self.pause.borrow_mut();
                for id in requiesce {
                    if let Some(pr) = pause.get_mut(&id) {
                        pr.background_wake = false;
                        pr.wake_suppressed = true;
                        pr.effective_wake_since = None;
                        pr.wake_poll_served = false;
                    }
                }
            }
            let runtime_changed = self.resolve_runtimes(scene, now);
            let lifecycle_ran = self.sync_vms(scene, cr);
            return runtime_changed || lifecycle_ran;
        }
        false
    }

    pub(crate) fn on_element_enter(self: &Rc<Self>, id: NodeId, cr: &ContentRuntime) {
        let Some(scene) = self.scene() else {
            return;
        };
        self.resolve_runtimes(&scene, self.now.get());
        self.sync_vms(&scene, cr);
        let _ = id;
    }

    pub(crate) fn on_element_ready(self: &Rc<Self>, id: NodeId, cr: &ContentRuntime) {
        let Some(scene) = self.scene() else {
            return;
        };
        let _ = id;
        self.resolve_runtimes(&scene, self.now.get());
        self.sync_vms(&scene, cr);
    }

    pub(crate) fn on_element_exit(self: &Rc<Self>, id: NodeId, cr: &ContentRuntime) {
        let Some(scene) = self.scene() else {
            return;
        };
        let _ = id;
        self.resolve_runtimes(&scene, self.now.get());
        self.sync_vms(&scene, cr);
    }

    pub(crate) fn on_element_removed(&self, id: NodeId) {
        self.vms.borrow_mut().remove(&id);
        self.pause.borrow_mut().remove(&id);
        self.creating.borrow_mut().remove(&id);
    }

    pub(crate) fn pause_element(
        self: &Rc<Self>,
        scene: &SceneHandle,
        cr: &ContentRuntime,
        id: NodeId,
        mode: PauseMode,
    ) -> bool {
        let manual = match mode {
            PauseMode::Render => ManualPause::Render,
            PauseMode::Full => ManualPause::Full,
            PauseMode::Off => return false,
        };
        let Some(snapshot) = scene.node(id) else {
            return false;
        };
        if !matches!(snapshot.state, NodeStateSnapshot::Element { .. }) {
            return false;
        }
        let changed = scene.set_element_manual_pause(id, manual);
        if !changed {
            return false;
        }
        self.resolve_and_sync(scene, cr);
        true
    }

    pub(crate) fn resume_element(
        self: &Rc<Self>,
        scene: &SceneHandle,
        cr: &ContentRuntime,
        id: NodeId,
    ) -> bool {
        let Some(snapshot) = scene.node(id) else {
            return false;
        };
        let NodeStateSnapshot::Element {
            pause, runtime, ..
        } = &snapshot.state
        else {
            return false;
        };
        let manual_was = pause.manual != ManualPause::None;
        let effective_bg = runtime.background_wake;
        let state_wake = self.pause.borrow().get(&id).is_some_and(|pr| {
            pr.background_wake || pr.wake_suppressed || pr.foreground_wake
        });
        if !manual_was && !effective_bg && !state_wake {
            return false;
        }
        let manual_changed = scene.set_element_manual_pause(id, ManualPause::None);
        let mut wake_changed = false;
        {
            let mut pause_map = self.pause.borrow_mut();
            if let Some(pr) = pause_map.get_mut(&id) {
                if pr.background_wake || pr.foreground_wake {
                    wake_changed = true;
                }
                pr.background_wake = false;
                pr.foreground_wake = false;
                pr.effective_wake_since = None;
                pr.wake_poll_served = false;
                if effective_bg || pr.wake_suppressed {
                    pr.wake_suppressed = true;
                    wake_changed = wake_changed || effective_bg;
                }
            }
        }
        let runtime_changed = self.resolve_and_sync(scene, cr);
        manual_changed || wake_changed || runtime_changed
    }

    pub(crate) fn wake_element(
        self: &Rc<Self>,
        scene: &SceneHandle,
        cr: &ContentRuntime,
        id: NodeId,
    ) -> bool {
        let Some(before) = scene.node(id) else {
            return false;
        };
        let NodeStateSnapshot::Element {
            runtime: before_runtime,
            ..
        } = &before.state
        else {
            return false;
        };
        let before_full = before_runtime.effective_mode == PauseMode::Full;
        let before_logic_paused = before_runtime.logic_paused;
        let before_bg = before_runtime.background_wake;

        let mut changed = self.resolve_and_sync(scene, cr);
        let Some(after) = scene.node(id) else {
            return changed;
        };
        let NodeStateSnapshot::Element {
            runtime: after_runtime,
            ..
        } = &after.state
        else {
            return changed;
        };
        if after_runtime.effective_mode != PauseMode::Full {
            if before_full {
                return true;
            }
            return false;
        }
        if after_runtime.background_wake {
            return false;
        }
        let render_permitted = after_runtime.visible && !manual_hold_along(scene, id);
        if render_permitted && after_runtime.logic_paused && !after_runtime.background_wake {
            let subtree = scene.subtree_order(id);
            let mut pause = self.pause.borrow_mut();
            for node_id in subtree {
                if let Some(pr) = pause.get_mut(&node_id) {
                    pr.wake_suppressed = false;
                    pr.effective_wake_since = None;
                    pr.wake_poll_served = false;
                }
            }
            let pr = pause.entry(id).or_default();
            pr.foreground_wake = true;
            pr.background_wake = false;
            pr.wake_suppressed = false;
            pr.effective_wake_since = None;
            pr.wake_poll_served = false;
        } else {
            let subtree = scene.subtree_order(id);
            let mut pause = self.pause.borrow_mut();
            for node_id in subtree {
                if let Some(pr) = pause.get_mut(&node_id) {
                    pr.wake_suppressed = false;
                    pr.effective_wake_since = None;
                    pr.wake_poll_served = false;
                }
            }
            let pr = pause.entry(id).or_default();
            pr.background_wake = true;
            pr.wake_suppressed = false;
            pr.effective_wake_since = None;
            pr.wake_poll_served = false;
        }
        if self.resolve_and_sync(scene, cr) {
            changed = true;
        }
        changed || !before_bg || !before_logic_paused
    }

    pub(crate) fn fire_config_changed(&self, value: &Value) -> bool {
        let Some(scene) = self.scene() else {
            return false;
        };
        let mut fired = false;
        let order = scene.order();
        for id in order {
            let Some(snapshot) = self.snapshot_for_owner(&scene, id) else {
                continue;
            };
            let NodeStateSnapshot::Element {
                script: Some(_),
                runtime,
                ..
            } = &snapshot.state
            else {
                continue;
            };
            if runtime.logic_paused {
                continue;
            }
            let Some(vm) = self.vm_for(id) else {
                continue;
            };
            if !vm.healthy() {
                continue;
            }
            if vm
                .script
                .fire(CONFIG_CHANGED_SIGNAL, [Data::from_json(value)])
            {
                fired = true;
            }
        }
        fired
    }

    /// Render one Element surface through the owning node VM. \`own_script\` dispatches the
    /// scripted root's fixed \`render\` export; plain children use their stored export name.
    pub(crate) fn render_element<S: 'static>(
        &self,
        cx: &Cx<S>,
        vm_node: NodeId,
        target_id: NodeId,
        export: &str,
        props: &Value,
        state_version: u64,
        own_script: bool,
    ) -> Option<El> {
        let scene = self.scene();
        if let Some(scene) = &scene
            && let Some(snapshot) = scene.node(vm_node)
            && let NodeStateSnapshot::Element { runtime, .. } = &snapshot.state
            && runtime.logic_paused
        {
            return None;
        }
        let vm = self.vm_for(vm_node)?;
        if !vm.healthy() {
            return None;
        }
        let vm_id = vm.script.vm_id();
        let dispatch_export = if own_script { "render" } else { export };
        let error_state = vm.script.error().is_some();
        let phase = if error_state {
            2
        } else if vm_id.is_none() || vm.boot_failed.get() {
            3
        } else {
            0
        };
        let signature = NodeRenderFailureSig {
            vm_id,
            phase,
            state_version,
            export: dispatch_export.to_owned(),
        };
        if vm
            .failures
            .borrow()
            .get(&target_id)
            .is_some_and(|cached| *cached == signature)
        {
            return None;
        }
        if phase != 0 {
            vm.record_render_failure(
                target_id,
                dispatch_export,
                state_version,
                vm_id,
                phase,
                "render unavailable: node VM is not live",
            );
            return None;
        }
        let Some(vm_id_value) = vm_id else {
            return None;
        };
        let function = {
            let key = (vm_id_value, dispatch_export.to_owned());
            let cached = {
                let mut cache = vm.fns.borrow_mut();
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
                let fetched = vm.script.module().and_then(|module| {
                    vm.script
                        .with_ctx(|ctx| module.get_fn(ctx, dispatch_export))
                        .flatten()
                });
                if let Some(function) = &fetched {
                    vm.fns.borrow_mut().insert(key, function.clone());
                }
                fetched
            }
        };
        let Some(function) = function else {
            vm.record_render_failure(
                target_id,
                dispatch_export,
                state_version,
                Some(vm_id_value),
                0,
                &format!("render unavailable: missing export {dispatch_export}"),
            );
            return None;
        };
        let dark = cx.system_dark();
        let reduced = cx.is_reduced_motion();
        vm.script.set_reduced_motion(reduced);
        let script_version = vm.script.version();
        let memo_id = format!("element-{}", target_id.0);
        let version = node_memo_version(vm_id_value, script_version, state_version);
        let args = [Data::from_json(props)];
        let outer_capture = vm.log_capture.borrow_mut().take();
        *vm.log_capture.borrow_mut() = Some(Vec::new());
        let result = vm
            .script
            .render_fn::<S>(&memo_id, version, dark, &function, &args);
        let captured = vm.log_capture.borrow_mut().take().unwrap_or_default();
        let mut filtered = captured;
        if let Err(error) = &result
            && let Some(index) = filtered.iter().rposition(|(level, message)| {
                *level == LogLevel::Error && message == &error.message
            })
        {
            filtered.remove(index);
        }
        match outer_capture {
            Some(mut existing) => {
                existing.extend(filtered);
                *vm.log_capture.borrow_mut() = Some(existing);
            }
            None => {
                let mut logs = self.logs.borrow_mut();
                for (_, message) in filtered {
                    logs.push(message);
                }
            }
        }
        match result {
            Ok(Some(el)) => {
                vm.failures.borrow_mut().remove(&target_id);
                Some(el)
            }
            Ok(None) => {
                vm.record_render_failure(
                    target_id,
                    dispatch_export,
                    state_version,
                    Some(vm_id_value),
                    0,
                    "render unavailable: export returned no element",
                );
                None
            }
            Err(error) => {
                vm.record_render_failure(
                    target_id,
                    dispatch_export,
                    state_version,
                    Some(vm_id_value),
                    0,
                    &format!("render failed: {}", error.summary()),
                );
                None
            }
        }
    }
}

fn manual_hold_along(scene: &SceneHandle, id: NodeId) -> bool {
    let mut cursor = Some(id);
    while let Some(current) = cursor {
        let Some(snapshot) = scene.node(current) else {
            break;
        };
        if let NodeStateSnapshot::Element { pause, .. } = &snapshot.state
            && pause.manual != ManualPause::None
        {
            return true;
        }
        cursor = snapshot.parent;
    }
    false
}

fn rects_intersect_positive(a: Rect, b: Rect) -> bool {
    let left = a.x.max(b.x);
    let right = (a.x + a.width).min(b.x + b.width);
    let top = a.y.max(b.y);
    let bottom = (a.y + a.height).min(b.y + b.height);
    right > left && bottom > top
}

fn node_memo_version(vm_id: u64, script_version: u64, state_version: u64) -> u64 {
    (state_version.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ script_version.wrapping_mul(0xBF58_476D_1CE4_E5B9))
    .rotate_left(23)
        ^ vm_id.wrapping_mul(0x94D0_49BB_1331_11EB)
}

