//! Generation tagging and candidate-boot transaction state for mounted content VMs.
//!
//! Each VM boot runs `ScriptOptions::setup`, which calls `begin_boot`: a monotonically
//! increasing generation id is allocated, a candidate transaction baseline is captured, and a
//! candidate camera scope is opened. Capability closures registered for that boot capture the
//! generation and tag every scripted controller/tool they create with it.
//!
//! - Candidate reads (`@app/nodes`, `@app/tools.session()`) hide content-owned controllers and
//!   scripted tools from older generations, and rewrite stale active-tool/capture/node session
//!   references so top-level code sees a coherent new-generation view.
//! - Successful reload commits the candidate: the active generation advances, old-generation
//!   controllers/tools (including ones created from `render()` or `saveHotState()`) and their
//!   stale events are removed while the candidate generation survives.
//! - Failed initial load/reload rolls the candidate back: candidate-generation controllers and
//!   tools are removed, candidate controller events are purged, Background/Grid node state,
//!   editor session state, and the camera view state (without persisting candidate changes)
//!   are restored, and any candidate camera continuous-input scope is closed.
//!
//! Cleanup ordering mirrors the existing host lifecycle: owned controllers are detached
//! bottom-up (reverse pre-order), then controller descendants under the content node.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use crate::camera::{CameraHandle, ViewState};
use crate::node_runtime::NodeRuntime;
use crate::scene::{BackgroundState, GridState, NodeId, NodeStateSnapshot, SceneHandle, WeakScene};
use crate::tools::{EditorSession, ToolLayer};

struct PendingBoot {
    generation: u64,
    camera_baseline: (ViewState, bool),
    session_baseline: EditorSession,
    background_baseline: BackgroundState,
    grid_baseline: GridState,
}

struct ContentRuntimeData {
    owner: NodeId,
    weak_scene: WeakScene,
    camera: Rc<CameraHandle>,
    tools: ToolLayer,
    active_generation: u64,
    next_generation: u64,
    pending: Option<PendingBoot>,
    controller_generations: HashMap<NodeId, u64>,
    element_generations: HashMap<NodeId, u64>,
    node_runtime: Option<Weak<NodeRuntime>>,
}

/// Shared generation/transaction state for one mounted content unit.
#[derive(Clone)]
pub(crate) struct ContentRuntime(Rc<RefCell<ContentRuntimeData>>);

impl ContentRuntime {
    pub(crate) fn new(
        owner: NodeId,
        weak_scene: WeakScene,
        camera: Rc<CameraHandle>,
        tools: ToolLayer,
    ) -> Self {
        Self(Rc::new(RefCell::new(ContentRuntimeData {
            owner,
            weak_scene,
            camera,
            tools,
            active_generation: 0,
            next_generation: 0,
            pending: None,
            controller_generations: HashMap::new(),
            element_generations: HashMap::new(),
            node_runtime: None,
        })))
    }

    /// Bind the per-content node runtime so generation commit/rollback and unmount cleanup
    /// can remove/retain runtime-only signal declarations, connections, and queued deliveries.
    /// Uses a weak handle because NodeVm capability closures hold a `ContentRuntime` clone.
    pub(crate) fn bind_node_runtime(&self, node_runtime: Weak<NodeRuntime>) {
        self.0.borrow_mut().node_runtime = Some(node_runtime);
    }

    fn node_runtime_handle(&self) -> Option<Rc<NodeRuntime>> {
        self.0
            .borrow()
            .node_runtime
            .as_ref()
            .and_then(Weak::upgrade)
    }

    pub(crate) fn owner(&self) -> NodeId {
        self.0.borrow().owner
    }

    pub(crate) fn active_generation(&self) -> u64 {
        self.0.borrow().active_generation
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.0.borrow().pending.is_some()
    }

    /// Begin a candidate VM boot; returns the new boot generation. Any earlier uncommitted
    /// candidate is rolled back first so a second reload attempt starts from last-good state.
    pub(crate) fn begin_boot(&self) -> u64 {
        if self.has_pending() {
            let _ = self.rollback_pending();
        }
        let (owner, weak_scene, camera, tools, next_generation) = {
            let data = self.0.borrow();
            (
                data.owner,
                data.weak_scene.clone(),
                Rc::clone(&data.camera),
                data.tools.clone(),
                data.next_generation,
            )
        };
        let (background_baseline, grid_baseline) = SceneHandle::from_weak(&weak_scene)
            .map(|scene| scene.control_states())
            .unwrap_or_else(|| (BackgroundState::default(), GridState::default()));
        let session_baseline = tools.session();
        let camera_baseline = camera.candidate_baseline();
        let generation = next_generation.saturating_add(1);
        camera.begin_candidate_scope();
        {
            let mut data = self.0.borrow_mut();
            data.next_generation = generation;
            data.pending = Some(PendingBoot {
                generation,
                camera_baseline,
                session_baseline,
                background_baseline,
                grid_baseline,
            });
        }
        let _ = owner;
        generation
    }

    /// Tag a controller node created by `generation`.
    pub(crate) fn tag_controller(&self, id: NodeId, generation: u64) {
        self.0
            .borrow_mut()
            .controller_generations
            .insert(id, generation);
    }

    /// Whether a content-owned controller is visible/actionable to a VM of `boot_generation`.
    /// Controllers created by the current boot generation are visible; old-generation tagged
    /// controllers and untracked host controllers are hidden from candidate boots. An active
    /// committed VM also sees untracked host-attached controllers (legacy behavior).
    pub(crate) fn controller_visible(&self, id: NodeId, boot_generation: u64) -> bool {
        let data = self.0.borrow();
        match data.controller_generations.get(&id) {
            Some(generation) => *generation == boot_generation,
            None => boot_generation == data.active_generation,
        }
    }

    /// Tag an Element node created by `generation`.
    pub(crate) fn tag_element(&self, id: NodeId, generation: u64) {
        self.0
            .borrow_mut()
            .element_generations
            .insert(id, generation);
    }

    /// Generation tag recorded for an Element node, if it was created through a tagged
    /// capability call.
    pub(crate) fn element_generation(&self, id: NodeId) -> Option<u64> {
        self.0.borrow().element_generations.get(&id).copied()
    }

    /// Remove a provisional Element generation tag (used when attach validation fails).
    pub(crate) fn untag_element(&self, id: NodeId) {
        self.0.borrow_mut().element_generations.remove(&id);
    }

    /// Whether a content-owned Element is visible/actionable to a VM of `boot_generation`
    /// (same generation rule as controllers: tagged generations must match; untracked host
    /// elements are visible only to the active committed generation).
    pub(crate) fn element_visible(&self, id: NodeId, boot_generation: u64) -> bool {
        let data = self.0.borrow();
        match data.element_generations.get(&id) {
            Some(generation) => *generation == boot_generation,
            None => boot_generation == data.active_generation,
        }
    }

    fn is_generation_element(&self, id: NodeId, generation: u64) -> bool {
        self.0
            .borrow()
            .element_generations
            .get(&id)
            .is_some_and(|tag| *tag == generation)
    }

    /// Whether `id` is visible to this VM generation (content-owned controllers/elements of
    /// other generations are hidden; all other nodes are visible when they exist).
    pub(crate) fn node_visible_for(
        &self,
        scene: &SceneHandle,
        id: NodeId,
        boot_generation: u64,
    ) -> bool {
        let Some(snapshot) = scene.node(id) else {
            return false;
        };
        let owner = self.owner();
        match snapshot.state {
            NodeStateSnapshot::Controller {
                owner_content: Some(content),
                ..
            } if content == owner => self.controller_visible(id, boot_generation),
            NodeStateSnapshot::Element { owner_content, .. } if owner_content == owner => {
                self.element_visible(id, boot_generation)
            }
            _ => true,
        }
    }

    /// All hidden content-owned controller/Element ids for `boot_generation`.
    pub(crate) fn hidden_owned_ids(
        &self,
        scene: &SceneHandle,
        boot_generation: u64,
    ) -> HashSet<NodeId> {
        let owner = self.owner();
        let mut hidden = HashSet::new();
        for snapshot in scene.nodes() {
            let owned = match snapshot.state {
                NodeStateSnapshot::Controller {
                    owner_content: Some(content),
                    ..
                } => content == owner && !self.controller_visible(snapshot.id, boot_generation),
                NodeStateSnapshot::Element { owner_content, .. } => {
                    owner_content == owner && !self.element_visible(snapshot.id, boot_generation)
                }
                _ => false,
            };
            if owned {
                hidden.insert(snapshot.id);
            }
        }
        hidden
    }

    /// Commit the pending candidate generation: advance the active generation, remove all
    /// old-generation owned controllers/elements/tools and stale events, prune stale session
    /// node references, and close the candidate camera scope with commit flush semantics.
    pub(crate) fn commit_pending(&self) -> Option<u64> {
        let pending = {
            let mut data = self.0.borrow_mut();
            data.pending.take()?
        };
        let generation = pending.generation;
        let (owner, weak_scene, camera, tools) = {
            let data = self.0.borrow();
            (
                data.owner,
                data.weak_scene.clone(),
                Rc::clone(&data.camera),
                data.tools.clone(),
            )
        };
        if let Some(scene) = SceneHandle::from_weak(&weak_scene) {
            let old_controllers: Vec<NodeId> = scene
                .controllers_for_content(owner)
                .into_iter()
                .filter(|id| !self.is_generation_controller(*id, generation))
                .collect();
            let old_elements: Vec<NodeId> = scene
                .elements_for_content(owner)
                .into_iter()
                .filter(|id| !self.is_generation_element(*id, generation))
                .collect();
            if !old_elements.is_empty() {
                scene.remove_elements_owned_by_in(owner, &old_elements);
            }
            if !old_controllers.is_empty() {
                scene.remove_controllers_for_content_in(owner, &old_controllers);
            }
            let mut removed = old_controllers.clone();
            removed.extend(old_elements);
            scene.purge_controller_events_after_cleanup(owner, &removed);
            {
                let mut data = self.0.borrow_mut();
                data.controller_generations
                    .retain(|id, _| scene.node(*id).is_some());
                data.element_generations
                    .retain(|id, _| scene.node(*id).is_some());
            }
        }
        tools.remove_scripted_tools_not_generation(owner, generation);
        if let Some(scene) = SceneHandle::from_weak(&weak_scene) {
            let mut session = tools.session();
            let mut changed = false;
            if session
                .selected_node
                .is_some_and(|id| scene.node(id).is_none())
            {
                session.selected_node = None;
                changed = true;
            }
            if session
                .focused_node
                .is_some_and(|id| scene.node(id).is_none())
            {
                session.focused_node = None;
                changed = true;
            }
            if changed {
                tools.restore_session(session);
            }
        }
        {
            let mut data = self.0.borrow_mut();
            data.active_generation = generation;
        }
        if let Some(node_runtime) = self.node_runtime_handle() {
            node_runtime.on_generation_commit(generation);
        }
        camera.finish_candidate_scope(pending.camera_baseline, true);
        let _ = pending.session_baseline;
        let _ = pending.background_baseline;
        let _ = pending.grid_baseline;
        Some(generation)
    }

    fn is_generation_controller(&self, id: NodeId, generation: u64) -> bool {
        self.0
            .borrow()
            .controller_generations
            .get(&id)
            .is_some_and(|tag| *tag == generation)
    }

    /// Roll back the pending candidate generation (failed host reload, failed initial load, or
    /// failed error-card reload): remove candidate controllers/elements/tools, purge candidate
    /// events, restore Background/Grid node state, editor session state, and the camera view
    /// state without persisting candidate camera commands.
    pub(crate) fn rollback_pending(&self) -> bool {
        let pending = {
            let mut data = self.0.borrow_mut();
            data.pending.take()
        };
        let Some(pending) = pending else {
            return false;
        };
        let generation = pending.generation;
        let (owner, weak_scene, camera, tools) = {
            let data = self.0.borrow();
            (
                data.owner,
                data.weak_scene.clone(),
                Rc::clone(&data.camera),
                data.tools.clone(),
            )
        };
        let (candidate_controllers, candidate_elements): (Vec<NodeId>, Vec<NodeId>) = {
            let data = self.0.borrow();
            let controllers = data
                .controller_generations
                .iter()
                .filter_map(|(id, tag)| (*tag == generation).then_some(*id))
                .collect();
            let elements = data
                .element_generations
                .iter()
                .filter_map(|(id, tag)| (*tag == generation).then_some(*id))
                .collect();
            (controllers, elements)
        };
        if let Some(scene) = SceneHandle::from_weak(&weak_scene) {
            if !candidate_elements.is_empty() {
                scene.remove_elements_owned_by_in(owner, &candidate_elements);
            }
            if !candidate_controllers.is_empty() {
                scene.remove_controllers_for_content_in(owner, &candidate_controllers);
            }
            let mut removed = candidate_controllers;
            removed.extend(candidate_elements);
            scene.purge_controller_events_after_cleanup(owner, &removed);
            scene.restore_control_states(pending.background_baseline, pending.grid_baseline);
        }
        tools.remove_scripted_tools_by_generation(owner, generation);
        tools.restore_session(pending.session_baseline);
        {
            let mut data = self.0.borrow_mut();
            data.controller_generations
                .retain(|_, tag| *tag != generation);
            data.element_generations.retain(|_, tag| *tag != generation);
        }
        if let Some(node_runtime) = self.node_runtime_handle() {
            node_runtime.on_generation_rollback(generation);
        }
        camera.finish_candidate_scope(pending.camera_baseline, false);
        true
    }

    /// Remove all controllers/elements/scripted tools owned by this content and purge queued
    /// events (used on unmount/detach). Any pending candidate transaction is rolled back first
    /// so the camera candidate scope stays balanced.
    pub(crate) fn cleanup_all_owned(&self) {
        if self.has_pending() {
            let _ = self.rollback_pending();
        }
        let (owner, weak_scene, tools) = {
            let data = self.0.borrow();
            (data.owner, data.weak_scene.clone(), data.tools.clone())
        };
        if let Some(scene) = SceneHandle::from_weak(&weak_scene) {
            scene.remove_elements_for_content(owner);
            scene.remove_controllers_for_content(owner);
            scene.purge_controller_events_for_content(owner);
            let mut session = tools.session();
            let mut changed = false;
            if session
                .selected_node
                .is_some_and(|id| scene.node(id).is_none())
            {
                session.selected_node = None;
                changed = true;
            }
            if session
                .focused_node
                .is_some_and(|id| scene.node(id).is_none())
            {
                session.focused_node = None;
                changed = true;
            }
            if changed {
                tools.restore_session(session);
            }
        }
        tools.remove_scripted_tools_owned_by(owner);
        {
            let mut data = self.0.borrow_mut();
            data.controller_generations.clear();
            data.element_generations.clear();
        }
        if let Some(node_runtime) = self.node_runtime_handle() {
            node_runtime.clear_signal_state();
        }
    }
}
