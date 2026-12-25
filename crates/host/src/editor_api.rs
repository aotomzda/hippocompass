//! Content-only editor script capabilities: `@app/nodes`, `@app/tools`, and `@app/signals`.
//!
//! Mounted content VMs receive `@app/camera`, `@app/config`, and these narrow capability
//! modules; scripted Element node VMs receive `@app/camera`, `@app/config`, and
//! subtree-scoped `@app/nodes`/`@app/signals` (no controller ops, no `@app/tools`). Input hook
//! VMs never receive `@app/nodes`, `@app/tools`, or `@app/signals` (they keep only
//! `@app/camera` + `@app/config`), and `@app/input` remains retired.
//!
//! `@app/signals` exposes plain-JSON, fail-closed host-managed node signals:
//! `declareSignal(nodeId, name)` -> boolean, `connect(srcNodeId, signalName, dstNodeId,
//! handlerExport)` -> monotonic connection id or null, `disconnect(connectionId)` -> boolean,
//! `emit(nodeId, signalName, payload?)` -> boolean, `ports(nodeId)` -> sorted signal names,
//! and `connections()` -> visible in-scope connections in ascending id order. Callers are
//! owner/generation/visibility/scope validated like `@app/nodes`; signals are runtime-only,
//! generation-tagged, and delivered by the host queue at VM-free host boundaries.
//!
//! `@app/nodes` exposes plain JSON snapshots and narrow host-driven controller operations for
//! the content's own `Controller` nodes (no raw handles, no arbitrary node mutation):
//!
//! - `root()` -> root node snapshot JSON, `get(id)` -> node snapshot JSON or null,
//!   `list()` -> full scene snapshot JSON (`{world, root, revision, nodes}`).
//! - `attachElement(parentId, export, props?)` -> new element node id or null. Any existing
//!   parent visible to this generation except a `Controller` is accepted; the element is owned
//!   by the current content and stores a validated bounded export name plus opaque plain-JSON
//!   props. Attaching runs the normal node lifecycle and queues element enter/ready events.
//! - `setElement(id, payload)` -> changed boolean. Only owned visible elements are accepted;
//!   `payload` is a plain object with `export` and/or `props` (opaque JSON, including null).
//!   Unchanged values return false without bumping the scene revision.
//! - `removeElement(id)` -> boolean. Only owned visible elements are removable; detaching runs
//!   the normal bottom-up exit lifecycle.
//! - `attachController(parentId, label?)` -> new controller node id or null. Only an existing
//!   `Background` or `Grid` parent is accepted; the controller is owned by the current content
//!   node and carries an optional sanitized/truncated label. Attaching runs the normal node
//!   lifecycle and queues controller enter/ready events.
//! - `removeController(controllerId)` -> boolean. Only controllers owned by the current
//!   content node are removable; detaching runs the normal bottom-up exit lifecycle.
//! - `command(controllerId, command, payload?)` -> boolean changed flag. Only controllers
//!   owned by the current content node are accepted and the command is dispatched through the
//!   existing `SceneHandle::apply_controller_command` narrow parent commands:
//!   `setColor` (RGBA array or `{r,g,b,a}` object), `clearColor`, `setVisible` (boolean or
//!   `{visible}`), `setColors` (`{minor, major}` each an RGBA array/object), `clearColors`.
//!   Malformed payloads, wrong parent kinds, and non-owned/missing controllers return false.
//! - `events` host signal (`node-event`): host fires `{phase, controller, ownerContent,
//!   snapshot}` JSON after script calls return, in queue order (top-down enter, bottom-up
//!   ready, per-frame poll, bottom-up exit). `Script::fire` never enters a VM without listeners.
//!
//! `@app/tools` exposes scripted tool registration and the editor session snapshot:
//!
//! - `register(name, handlerExportName?)` -> numeric tool id or null. Names are validated
//!   (non-empty, unique, bounded) and the handler export defaults to `handleToolInput`;
//!   registered tools are active by default and owned by the current content node.
//! - `session()` -> JSON `{activeTool, activeTools, selectedNode, focusedNode, capture}`.
//! - `selectNode(nodeId|null)` / `focusNode(nodeId|null)` -> boolean, validated through the
//!   `RootScene` (missing nodes rejected, null clears).
//!
//! Scripted tool handlers are dispatched before hooks/native behavior for wheel, magnify,
//! drag, and long-press points. The handler receives a JSON event with `kind`, `toolId`,
//! `toolName`, and the raw point fields. A boolean `true` result or `{handled: true}` consumes
//! the event; `false`, `{handled: false}`, `null`, and `undefined` pass it through. Any other
//! result, handler query error, or missing handler logs a host diagnostic (once per distinct
//! message per tool) and is treated as a pass without panicking.

use std::rc::{Rc, Weak};

use rune::{MagnifyEvent, Phase, PointerButton, PointerKind, WheelEvent};
use rune_psychoscript::{Data, Host, HostCtx, JsResult, Sources, Val};
use serde_json::{Value, json};

use crate::content::ContentUnit;
use crate::content_runtime::ContentRuntime;
use crate::node_runtime::NodeRuntime;
use crate::scene::{
    ControllerCommand, ControllerState, ElementPause, ElementState, ElementUpdate, LifecyclePhase,
    ManualPause, NodeId, NodeKind, NodeSpec, NodeState, NodeStateSnapshot, PauseMode, SceneHandle,
    WeakScene,
};
use crate::tools::{NAVIGATION_TOOL, ToolDescriptor, ToolId, ToolLayer};
use crate::viewport::Rect;

/// Capability module name for host node tree snapshots and controller operations.
pub const NODES_MODULE: &str = "@app/nodes";
/// Capability module name for scripted tool registration and editor session snapshots.
pub const TOOLS_MODULE: &str = "@app/tools";
/// Capability module name for host-managed node signals (`declareSignal`/`connect`/
/// `disconnect`/`emit`/`ports`/`connections`).
pub const SIGNALS_MODULE: &str = "@app/signals";
/// Host signal fired into mounted content for queued controller lifecycle/poll events.
pub const NODE_EVENT_SIGNAL: &str = "node-event";
/// Default scripted tool handler export name.
pub const DEFAULT_TOOL_HANDLER: &str = "handleToolInput";

/// Maximum controller label length in characters after sanitization.
pub const MAX_CONTROLLER_LABEL_CHARS: usize = 64;
/// Maximum Element render export name length in characters.
pub const MAX_ELEMENT_EXPORT_CHARS: usize = 128;
/// Maximum tool name length in characters.
pub const MAX_TOOL_NAME_CHARS: usize = 64;
/// Maximum tool handler export name length in characters.
pub const MAX_TOOL_HANDLER_CHARS: usize = 128;
/// Maximum controller events processed in one drain loop (guards against event storms).
const MAX_EVENTS_PER_DRAIN: usize = 4096;

/// Maximum Element script path length in characters.
pub const MAX_ELEMENT_SCRIPT_CHARS: usize = 256;
/// Maximum group tag length in characters after trimming.
pub const MAX_ELEMENT_GROUP_CHARS: usize = 64;
/// Maximum group tags per Element.
pub const MAX_ELEMENT_GROUPS: usize = 32;

/// Register the content-only `@app/nodes` capability module plus its `node-event` signal.
pub(crate) fn register_nodes_module(
    host: &mut Host<'_>,
    owner: NodeId,
    weak_scene: &WeakScene,
    runtime: &ContentRuntime,
    node_runtime: &Rc<NodeRuntime>,
    generation: u64,
) -> JsResult<()> {
    let node_event_signal = host.signal(NODE_EVENT_SIGNAL)?;
    let module = build_nodes_module(
        host,
        owner,
        weak_scene.clone(),
        runtime.clone(),
        NodeRuntimeAccess::Strong(Rc::clone(node_runtime)),
        generation,
        NodeScope::content(),
        Some(node_event_signal),
    );
    host.register_module(NODES_MODULE, module);
    Ok(())
}

/// Register the node-scoped `@app/nodes` capability module for one scripted Element VM. The
/// module is limited to the scripted Element's own subtree, exposes no controller operations,
/// and captures a weak runtime handle so node VMs never form ownership cycles.
pub(crate) fn register_node_nodes_module(
    host: &mut Host<'_>,
    owner: NodeId,
    scope_root: NodeId,
    weak_scene: &WeakScene,
    runtime: &ContentRuntime,
    node_runtime: &Weak<NodeRuntime>,
    generation: u64,
) -> JsResult<()> {
    let module = build_nodes_module(
        host,
        owner,
        weak_scene.clone(),
        runtime.clone(),
        NodeRuntimeAccess::Weak(node_runtime.clone()),
        generation,
        NodeScope::subtree(scope_root),
        None,
    );
    host.register_module(NODES_MODULE, module);
    Ok(())
}

/// Register the content-scoped `@app/signals` capability module for the mounted content VM.
/// Callers may declare/connect/disconnect/emit across any Element owned by the content in
/// the caller's visible generation.
pub(crate) fn register_signals_module(
    host: &mut Host<'_>,
    weak_scene: &WeakScene,
    runtime: &ContentRuntime,
    node_runtime: &Rc<NodeRuntime>,
    generation: u64,
) -> JsResult<()> {
    let module = build_signals_module(
        host,
        weak_scene.clone(),
        runtime.clone(),
        NodeRuntimeAccess::Strong(Rc::clone(node_runtime)),
        generation,
        NodeScope::content(),
    );
    host.register_module(SIGNALS_MODULE, module);
    Ok(())
}

/// Register the node-scoped `@app/signals` capability module for one scripted Element VM.
/// The module is limited to the scripted Element's own subtree (connections/introspection
/// require both endpoints inside it), captures a weak runtime handle to avoid ownership
/// cycles, and never replaces `@app/nodes.events` (`node-event` stays host lifecycle only).
pub(crate) fn register_node_signals_module(
    host: &mut Host<'_>,
    scope_root: NodeId,
    weak_scene: &WeakScene,
    runtime: &ContentRuntime,
    node_runtime: &Weak<NodeRuntime>,
    generation: u64,
) -> JsResult<()> {
    let module = build_signals_module(
        host,
        weak_scene.clone(),
        runtime.clone(),
        NodeRuntimeAccess::Weak(node_runtime.clone()),
        generation,
        NodeScope::subtree(scope_root),
    );
    host.register_module(SIGNALS_MODULE, module);
    Ok(())
}

fn build_signals_module(
    host: &mut Host<'_>,
    weak_scene: WeakScene,
    runtime: ContentRuntime,
    node_runtime: NodeRuntimeAccess,
    generation: u64,
    scope: NodeScope,
) -> Val {
    let ctx = host.ctx();
    let module = ctx.new_object(6);

    let declare_scene = weak_scene.clone();
    let declare_runtime = runtime.clone();
    let declare_node_runtime = node_runtime.clone();
    let declare_signal = ctx.new_local_fn(
        "declareSignal",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(node_id) = parse_node_id(args.get(0)) else {
                return Ok(Val::Bool(false));
            };
            let Some(name) = ctx.as_str(args.get(1)) else {
                return Ok(Val::Bool(false));
            };
            let Some(scene) = upgrade_scene(&declare_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = declare_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            Ok(Val::Bool(node_runtime_value.declare_signal(
                &scene,
                &declare_runtime,
                generation,
                scope.root,
                node_id,
                &name,
            )))
        },
    );
    ctx.obj_set_str(module, "declareSignal", declare_signal);

    let connect_scene = weak_scene.clone();
    let connect_runtime = runtime.clone();
    let connect_node_runtime = node_runtime.clone();
    let connect = ctx.new_local_fn(
        "connect",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(source) = parse_node_id(args.get(0)) else {
                return Ok(Val::Null);
            };
            let Some(signal) = ctx.as_str(args.get(1)) else {
                return Ok(Val::Null);
            };
            let Some(target) = parse_node_id(args.get(2)) else {
                return Ok(Val::Null);
            };
            let Some(handler) = ctx.as_str(args.get(3)) else {
                return Ok(Val::Null);
            };
            let Some(scene) = upgrade_scene(&connect_scene) else {
                return Ok(Val::Null);
            };
            let Some(node_runtime_value) = connect_node_runtime.get() else {
                return Ok(Val::Null);
            };
            match node_runtime_value.connect_signal(
                &scene,
                &connect_runtime,
                generation,
                scope.root,
                source,
                &signal,
                target,
                &handler,
            ) {
                Some(id) => Ok(Val::Num(id as f64)),
                None => Ok(Val::Null),
            }
        },
    );
    ctx.obj_set_str(module, "connect", connect);

    let disconnect_scene = weak_scene.clone();
    let disconnect_runtime = runtime.clone();
    let disconnect_node_runtime = node_runtime.clone();
    let disconnect = ctx.new_local_fn(
        "disconnect",
        move |_ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(connection_id) = parse_connection_id(args.get(0)) else {
                return Ok(Val::Bool(false));
            };
            let Some(scene) = upgrade_scene(&disconnect_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = disconnect_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            Ok(Val::Bool(node_runtime_value.disconnect_signal(
                &scene,
                &disconnect_runtime,
                generation,
                scope.root,
                connection_id,
            )))
        },
    );
    ctx.obj_set_str(module, "disconnect", disconnect);

    let emit_scene = weak_scene.clone();
    let emit_runtime = runtime.clone();
    let emit_node_runtime = node_runtime.clone();
    let emit = ctx.new_local_fn(
        "emit",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(source) = parse_node_id(args.get(0)) else {
                return Ok(Val::Bool(false));
            };
            let Some(signal) = ctx.as_str(args.get(1)) else {
                return Ok(Val::Bool(false));
            };
            let payload_val = args.get(2);
            let payload = if payload_val.is_nullish() {
                Value::Null
            } else {
                Data::from_val(ctx, payload_val).to_json()
            };
            let Some(scene) = upgrade_scene(&emit_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = emit_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            Ok(Val::Bool(node_runtime_value.emit_signal(
                &scene,
                &emit_runtime,
                generation,
                scope.root,
                source,
                &signal,
                payload,
            )))
        },
    );
    ctx.obj_set_str(module, "emit", emit);

    let ports_scene = weak_scene.clone();
    let ports_runtime = runtime.clone();
    let ports_node_runtime = node_runtime.clone();
    let ports = ctx.new_local_fn(
        "ports",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let names =
                match parse_node_id(args.get(0)) {
                    Some(node_id) => {
                        match (upgrade_scene(&ports_scene), ports_node_runtime.get()) {
                            (Some(scene), Some(node_runtime_value)) => node_runtime_value
                                .ports_for(&scene, &ports_runtime, generation, scope.root, node_id),
                            _ => Vec::new(),
                        }
                    }
                    None => Vec::new(),
                };
            Ok(json_to_val(ctx, &json!(names)))
        },
    );
    ctx.obj_set_str(module, "ports", ports);

    let connections_scene = weak_scene.clone();
    let connections_runtime = runtime.clone();
    let connections_node_runtime = node_runtime.clone();
    let connections = ctx.new_local_fn("connections", move |ctx, _args| {
        let entries: Vec<Value> = match (
            upgrade_scene(&connections_scene),
            connections_node_runtime.get(),
        ) {
            (Some(scene), Some(node_runtime_value)) => node_runtime_value
                .connections_for(&scene, &connections_runtime, generation, scope.root)
                .into_iter()
                .map(|connection| {
                    json!({
                        "id": connection.id,
                        "sourceNodeId": connection.source.0,
                        "signal": connection.signal,
                        "targetNodeId": connection.target.0,
                        "handler": connection.handler,
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        Ok(json_to_val(ctx, &Value::Array(entries)))
    });
    ctx.obj_set_str(module, "connections", connections);

    module
}

#[derive(Clone)]
enum NodeRuntimeAccess {
    Strong(Rc<NodeRuntime>),
    Weak(Weak<NodeRuntime>),
}

impl NodeRuntimeAccess {
    fn get(&self) -> Option<Rc<NodeRuntime>> {
        match self {
            Self::Strong(runtime) => Some(Rc::clone(runtime)),
            Self::Weak(weak) => weak.upgrade(),
        }
    }
}

#[derive(Clone, Copy)]
struct NodeScope {
    root: Option<NodeId>,
}

impl NodeScope {
    fn content() -> Self {
        Self { root: None }
    }

    fn subtree(root: NodeId) -> Self {
        Self { root: Some(root) }
    }

    fn includes(self, scene: &SceneHandle, id: NodeId) -> bool {
        match self.root {
            Some(root) => scene.is_in_subtree(root, id),
            None => true,
        }
    }
}

/// Register the content-only `@app/tools` capability module.
pub(crate) fn register_tools_module(
    host: &mut Host<'_>,
    owner: NodeId,
    weak_scene: &WeakScene,
    tools: &ToolLayer,
    runtime: &ContentRuntime,
    generation: u64,
) -> JsResult<()> {
    let module = build_tools_module(
        host,
        owner,
        weak_scene.clone(),
        tools.clone(),
        runtime.clone(),
        generation,
    );
    host.register_module(TOOLS_MODULE, module);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_nodes_module(
    host: &mut Host<'_>,
    owner: NodeId,
    weak_scene: WeakScene,
    runtime: ContentRuntime,
    node_runtime: NodeRuntimeAccess,
    generation: u64,
    scope: NodeScope,
    node_event_signal: Option<Val>,
) -> Val {
    let ctx = host.ctx();
    let module = ctx.new_object(20);

    let root_scene = weak_scene.clone();
    let root_runtime = runtime.clone();
    let root = ctx.new_local_fn("root", move |ctx, _args| {
        let value = match upgrade_scene(&root_scene) {
            Some(scene) => {
                let root_id = scope.root.unwrap_or_else(|| scene.root_id());
                if scope.root.is_some()
                    && !root_runtime.node_visible_for(&scene, root_id, generation)
                {
                    Value::Null
                } else {
                    filtered_node_json(&scene, &root_runtime, generation, root_id)
                        .unwrap_or(Value::Null)
                }
            }
            None => Value::Null,
        };
        Ok(json_to_val(ctx, &value))
    });
    ctx.obj_set_str(module, "root", root);

    let get_scene = weak_scene.clone();
    let get_runtime = runtime.clone();
    let get = ctx.new_local_fn(
        "get",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(id) = parse_node_id(args.get(0)) else {
                return Ok(Val::Null);
            };
            let value = match upgrade_scene(&get_scene) {
                Some(scene) => {
                    if scope.root.is_some() && !scope.includes(&scene, id) {
                        Value::Null
                    } else {
                        filtered_node_json(&scene, &get_runtime, generation, id)
                            .unwrap_or(Value::Null)
                    }
                }
                None => Value::Null,
            };
            Ok(json_to_val(ctx, &value))
        },
    );
    ctx.obj_set_str(module, "get", get);

    let list_scene = weak_scene.clone();
    let list_runtime = runtime.clone();
    let list = ctx.new_local_fn("list", move |ctx, _args| {
        let value = match upgrade_scene(&list_scene) {
            Some(scene) => match scope.root {
                Some(root) => scoped_scene_json(&scene, &list_runtime, generation, root),
                None => filtered_scene_json(&scene, &list_runtime, generation),
            },
            None => Value::Null,
        };
        Ok(json_to_val(ctx, &value))
    });
    ctx.obj_set_str(module, "list", list);

    if scope.root.is_none() {
        let attach_scene = weak_scene.clone();
        let attach_runtime = runtime.clone();
        let attach = ctx.new_local_fn(
            "attachController",
            move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
                let Some(parent_id) = parse_node_id(args.get(0)) else {
                    return Ok(Val::Null);
                };
                let label_val = args.get(1);
                let label = if label_val.is_nullish() {
                    None
                } else {
                    let Some(raw) = ctx.as_str(label_val) else {
                        return Ok(Val::Null);
                    };
                    sanitize_label(&raw)
                };
                let Some(scene) = upgrade_scene(&attach_scene) else {
                    return Ok(Val::Null);
                };
                if !content_can_mutate(&scene, owner) {
                    return Ok(Val::Null);
                }
                let Some(parent) = scene.node(parent_id) else {
                    return Ok(Val::Null);
                };
                if !matches!(parent.kind, NodeKind::Background | NodeKind::Grid) {
                    return Ok(Val::Null);
                }
                let spec = NodeSpec::new(NodeState::Controller(ControllerState {
                    owner_content: Some(owner),
                    label,
                }));
                match scene.attach(parent_id, spec) {
                    Ok(id) => {
                        attach_runtime.tag_controller(id, generation);
                        Ok(Val::Num(id.0 as f64))
                    }
                    Err(_) => Ok(Val::Null),
                }
            },
        );
        ctx.obj_set_str(module, "attachController", attach);

        let remove_scene = weak_scene.clone();
        let remove_runtime = runtime.clone();
        let remove = ctx.new_local_fn(
            "removeController",
            move |_ctx, args: rune_psychoscript::DirectArgs<'_>| {
                let Some(controller_id) = parse_node_id(args.get(0)) else {
                    return Ok(Val::Bool(false));
                };
                let Some(scene) = upgrade_scene(&remove_scene) else {
                    return Ok(Val::Bool(false));
                };
                if !content_can_mutate(&scene, owner) {
                    return Ok(Val::Bool(false));
                }
                if !controller_owned_by(&scene, controller_id, owner) {
                    return Ok(Val::Bool(false));
                }
                if !remove_runtime.controller_visible(controller_id, generation) {
                    return Ok(Val::Bool(false));
                }
                Ok(Val::Bool(scene.detach(controller_id).is_ok()))
            },
        );
        ctx.obj_set_str(module, "removeController", remove);

        let command_scene = weak_scene.clone();
        let command_runtime = runtime.clone();
        let command = ctx.new_local_fn(
            "command",
            move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
                let Some(controller_id) = parse_node_id(args.get(0)) else {
                    return Ok(Val::Bool(false));
                };
                let Some(name) = ctx.as_str(args.get(1)) else {
                    return Ok(Val::Bool(false));
                };
                let Some(scene) = upgrade_scene(&command_scene) else {
                    return Ok(Val::Bool(false));
                };
                if !content_can_mutate(&scene, owner) {
                    return Ok(Val::Bool(false));
                }
                if !controller_owned_by(&scene, controller_id, owner) {
                    return Ok(Val::Bool(false));
                }
                if !command_runtime.controller_visible(controller_id, generation) {
                    return Ok(Val::Bool(false));
                }
                let payload = Data::from_val(ctx, args.get(2)).to_json();
                let Some(parsed) = parse_controller_command(&name, &payload) else {
                    return Ok(Val::Bool(false));
                };
                match scene.apply_controller_command(controller_id, parsed) {
                    Ok(changed) => Ok(Val::Bool(changed)),
                    Err(_) => Ok(Val::Bool(false)),
                }
            },
        );
        ctx.obj_set_str(module, "command", command);
    }

    let attach_element_scene = weak_scene.clone();
    let attach_element_runtime = runtime.clone();
    let attach_element_node_runtime = node_runtime.clone();
    let attach_element = ctx.new_local_fn(
        "attachElement",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(parent_id) = parse_node_id(args.get(0)) else {
                return Ok(Val::Null);
            };
            let Some(raw_export) = ctx.as_str(args.get(1)) else {
                return Ok(Val::Null);
            };
            let Some(export) = validate_element_export(&raw_export) else {
                return Ok(Val::Null);
            };
            let props_val = args.get(2);
            let props = if props_val.is_nullish() {
                Value::Null
            } else {
                Data::from_val(ctx, props_val).to_json()
            };
            let Some(scene) = upgrade_scene(&attach_element_scene) else {
                return Ok(Val::Null);
            };
            let Some(node_runtime_value) = attach_element_node_runtime.get() else {
                return Ok(Val::Null);
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Null);
            }
            let options_val = args.get(3);
            let options = if options_val.is_nullish() {
                AttachElementOptions::default()
            } else {
                let payload = Data::from_val(ctx, options_val).to_json();
                let Some(parsed) = parse_attach_options(&payload, &node_runtime_value.sources())
                else {
                    return Ok(Val::Null);
                };
                parsed
            };
            let Some(parent) = scene.node(parent_id) else {
                return Ok(Val::Null);
            };
            if parent.kind == NodeKind::Controller {
                return Ok(Val::Null);
            }
            if !attach_element_runtime.node_visible_for(&scene, parent_id, generation) {
                return Ok(Val::Null);
            }
            if scope.root.is_some() && !scope.includes(&scene, parent_id) {
                return Ok(Val::Null);
            }
            let id = scene.reserve_node_id();
            attach_element_runtime.tag_element(id, generation);
            let mut spec = NodeSpec::new(NodeState::Element(
                ElementState::new(owner, export, props)
                    .with_pause(options.pause)
                    .with_groups(options.groups)
                    .with_script(options.script),
            ));
            if let Some(bounds) = options.bounds {
                spec = spec.with_bounds(bounds);
            }
            match scene.attach_with_id(parent_id, id, spec) {
                Ok(id) => {
                    node_runtime_value.resolve_and_sync(&scene, &attach_element_runtime);
                    Ok(Val::Num(id.0 as f64))
                }
                Err(_) => {
                    attach_element_runtime.untag_element(id);
                    Ok(Val::Null)
                }
            }
        },
    );
    ctx.obj_set_str(module, "attachElement", attach_element);

    let set_element_scene = weak_scene.clone();
    let set_element_runtime = runtime.clone();
    let set_element_node_runtime = node_runtime.clone();
    let set_element = ctx.new_local_fn(
        "setElement",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(element_id) = parse_node_id(args.get(0)) else {
                return Ok(Val::Bool(false));
            };
            let payload = Data::from_val(ctx, args.get(1)).to_json();
            let Some(object) = payload.as_object() else {
                return Ok(Val::Bool(false));
            };
            if object.contains_key("script") {
                return Ok(Val::Bool(false));
            }
            let export_present = object.contains_key("export");
            let props_present = object.contains_key("props");
            let bounds_present = object.contains_key("bounds");
            let pause_present = object.contains_key("pause");
            let groups_present = object.contains_key("groups");
            if !export_present
                && !props_present
                && !bounds_present
                && !pause_present
                && !groups_present
            {
                return Ok(Val::Bool(false));
            }
            let export = if export_present {
                let Some(raw_export) = object.get("export").and_then(Value::as_str) else {
                    return Ok(Val::Bool(false));
                };
                let Some(export) = validate_element_export(raw_export) else {
                    return Ok(Val::Bool(false));
                };
                Some(export)
            } else {
                None
            };
            let props = if props_present {
                Some(object.get("props").cloned().unwrap_or(Value::Null))
            } else {
                None
            };
            let bounds = if bounds_present {
                let Some(parsed) = parse_bounds_field(object.get("bounds").unwrap_or(&Value::Null))
                else {
                    return Ok(Val::Bool(false));
                };
                Some(parsed)
            } else {
                None
            };
            let pause = if pause_present {
                let Some(parsed) = parse_pause_patch(object.get("pause").unwrap_or(&Value::Null))
                else {
                    return Ok(Val::Bool(false));
                };
                Some(parsed)
            } else {
                None
            };
            let groups = if groups_present {
                let Some(parsed) = parse_groups_field(object.get("groups").unwrap_or(&Value::Null))
                else {
                    return Ok(Val::Bool(false));
                };
                Some(parsed)
            } else {
                None
            };
            let Some(scene) = upgrade_scene(&set_element_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = set_element_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            if validate_element_target(
                &scene,
                &set_element_runtime,
                owner,
                generation,
                scope,
                element_id,
                true,
            )
            .is_none()
            {
                return Ok(Val::Bool(false));
            }
            let update = ElementUpdate {
                export,
                props,
                bounds,
                pause_mode: pause.as_ref().and_then(|p| p.mode),
                pause_timeout_ms: pause.as_ref().and_then(|p| p.timeout_ms),
                manual_pause: pause.as_ref().and_then(|p| p.manual),
                groups,
            };
            let changed = scene.update_element(element_id, update);
            if changed {
                node_runtime_value.resolve_and_sync(&scene, &set_element_runtime);
            }
            Ok(Val::Bool(changed))
        },
    );
    ctx.obj_set_str(module, "setElement", set_element);

    let remove_element_scene = weak_scene.clone();
    let remove_element_runtime = runtime.clone();
    let remove_element_node_runtime = node_runtime.clone();
    let remove_element = ctx.new_local_fn(
        "removeElement",
        move |_ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(element_id) = parse_node_id(args.get(0)) else {
                return Ok(Val::Bool(false));
            };
            let Some(scene) = upgrade_scene(&remove_element_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = remove_element_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            if scope.root == Some(element_id) {
                return Ok(Val::Bool(false));
            }
            if validate_element_target(
                &scene,
                &remove_element_runtime,
                owner,
                generation,
                scope,
                element_id,
                false,
            )
            .is_none()
            {
                return Ok(Val::Bool(false));
            }
            if scene.detach(element_id).is_err() {
                return Ok(Val::Bool(false));
            }
            node_runtime_value.resolve_and_sync(&scene, &remove_element_runtime);
            Ok(Val::Bool(true))
        },
    );
    ctx.obj_set_str(module, "removeElement", remove_element);

    let pause_element_scene = weak_scene.clone();
    let pause_element_runtime = runtime.clone();
    let pause_element_node_runtime = node_runtime.clone();
    let pause_element = ctx.new_local_fn(
        "pauseElement",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(element_id) = parse_node_id(args.get(0)) else {
                return Ok(Val::Bool(false));
            };
            let mode = match parse_pause_op_mode(args.get(1), ctx) {
                Some(mode) => mode,
                None => return Ok(Val::Bool(false)),
            };
            let Some(scene) = upgrade_scene(&pause_element_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = pause_element_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            if validate_element_target(
                &scene,
                &pause_element_runtime,
                owner,
                generation,
                scope,
                element_id,
                true,
            )
            .is_none()
            {
                return Ok(Val::Bool(false));
            }
            Ok(Val::Bool(node_runtime_value.pause_element(
                &scene,
                &pause_element_runtime,
                element_id,
                mode,
            )))
        },
    );
    ctx.obj_set_str(module, "pauseElement", pause_element);

    let resume_element_scene = weak_scene.clone();
    let resume_element_runtime = runtime.clone();
    let resume_element_node_runtime = node_runtime.clone();
    let resume_element = ctx.new_local_fn(
        "resumeElement",
        move |_ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(element_id) = parse_node_id(args.get(0)) else {
                return Ok(Val::Bool(false));
            };
            let Some(scene) = upgrade_scene(&resume_element_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = resume_element_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            if validate_element_target(
                &scene,
                &resume_element_runtime,
                owner,
                generation,
                scope,
                element_id,
                true,
            )
            .is_none()
            {
                return Ok(Val::Bool(false));
            }
            Ok(Val::Bool(node_runtime_value.resume_element(
                &scene,
                &resume_element_runtime,
                element_id,
            )))
        },
    );
    ctx.obj_set_str(module, "resumeElement", resume_element);

    let wake_element_scene = weak_scene.clone();
    let wake_element_runtime = runtime.clone();
    let wake_element_node_runtime = node_runtime.clone();
    let wake_element = ctx.new_local_fn(
        "wakeElement",
        move |_ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(element_id) = parse_node_id(args.get(0)) else {
                return Ok(Val::Bool(false));
            };
            let Some(scene) = upgrade_scene(&wake_element_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = wake_element_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            if validate_element_target(
                &scene,
                &wake_element_runtime,
                owner,
                generation,
                scope,
                element_id,
                true,
            )
            .is_none()
            {
                return Ok(Val::Bool(false));
            }
            Ok(Val::Bool(node_runtime_value.wake_element(
                &scene,
                &wake_element_runtime,
                element_id,
            )))
        },
    );
    ctx.obj_set_str(module, "wakeElement", wake_element);

    let pause_group_scene = weak_scene.clone();
    let pause_group_runtime = runtime.clone();
    let pause_group_node_runtime = node_runtime.clone();
    let pause_group = ctx.new_local_fn(
        "pauseGroup",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(group) = parse_group_arg(args.get(0), ctx) else {
                return Ok(Val::Bool(false));
            };
            let mode = match parse_pause_op_mode(args.get(1), ctx) {
                Some(mode) => mode,
                None => return Ok(Val::Bool(false)),
            };
            let Some(scene) = upgrade_scene(&pause_group_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = pause_group_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            let matched = matched_group_elements(
                &scene,
                &pause_group_runtime,
                owner,
                generation,
                scope,
                &group,
            );
            if matched.is_empty() {
                return Ok(Val::Bool(false));
            }
            let mut changed = false;
            for id in matched {
                changed |= node_runtime_value.pause_element(&scene, &pause_group_runtime, id, mode);
            }
            Ok(Val::Bool(changed))
        },
    );
    ctx.obj_set_str(module, "pauseGroup", pause_group);

    let resume_group_scene = weak_scene.clone();
    let resume_group_runtime = runtime.clone();
    let resume_group_node_runtime = node_runtime.clone();
    let resume_group = ctx.new_local_fn(
        "resumeGroup",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(group) = parse_group_arg(args.get(0), ctx) else {
                return Ok(Val::Bool(false));
            };
            let Some(scene) = upgrade_scene(&resume_group_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = resume_group_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            let matched = matched_group_elements(
                &scene,
                &resume_group_runtime,
                owner,
                generation,
                scope,
                &group,
            );
            if matched.is_empty() {
                return Ok(Val::Bool(false));
            }
            let mut changed = false;
            for id in matched {
                changed |= node_runtime_value.resume_element(&scene, &resume_group_runtime, id);
            }
            Ok(Val::Bool(changed))
        },
    );
    ctx.obj_set_str(module, "resumeGroup", resume_group);

    let wake_group_scene = weak_scene.clone();
    let wake_group_runtime = runtime.clone();
    let wake_group_node_runtime = node_runtime.clone();
    let wake_group = ctx.new_local_fn(
        "wakeGroup",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(group) = parse_group_arg(args.get(0), ctx) else {
                return Ok(Val::Bool(false));
            };
            let Some(scene) = upgrade_scene(&wake_group_scene) else {
                return Ok(Val::Bool(false));
            };
            let Some(node_runtime_value) = wake_group_node_runtime.get() else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            let matched = matched_group_elements(
                &scene,
                &wake_group_runtime,
                owner,
                generation,
                scope,
                &group,
            );
            if matched.is_empty() {
                return Ok(Val::Bool(false));
            }
            let mut changed = false;
            for id in matched {
                changed |= node_runtime_value.wake_element(&scene, &wake_group_runtime, id);
            }
            Ok(Val::Bool(changed))
        },
    );
    ctx.obj_set_str(module, "wakeGroup", wake_group);

    let nodes_in_group_scene = weak_scene.clone();
    let nodes_in_group_runtime = runtime.clone();
    let nodes_in_group = ctx.new_local_fn(
        "nodesInGroup",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let ids: Vec<Value> = match parse_group_arg(args.get(0), ctx) {
                Some(group) => match upgrade_scene(&nodes_in_group_scene) {
                    Some(scene) => matched_group_elements(
                        &scene,
                        &nodes_in_group_runtime,
                        owner,
                        generation,
                        scope,
                        &group,
                    )
                    .into_iter()
                    .map(|id| json!(id.0))
                    .collect(),
                    None => Vec::new(),
                },
                None => Vec::new(),
            };
            Ok(json_to_val(ctx, &Value::Array(ids)))
        },
    );
    ctx.obj_set_str(module, "nodesInGroup", nodes_in_group);

    if let Some(signal) = node_event_signal {
        ctx.obj_set_str(module, "events", signal);
    }
    module
}

#[derive(Clone, Debug, Default)]
struct AttachElementOptions {
    bounds: Option<Rect>,
    pause: ElementPause,
    groups: Vec<String>,
    script: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
struct PausePatch {
    mode: Option<PauseMode>,
    timeout_ms: Option<f64>,
    manual: Option<ManualPause>,
}

fn parse_pause_op_mode(val: Val, ctx: &mut HostCtx<'_>) -> Option<PauseMode> {
    if val.is_nullish() {
        return Some(PauseMode::Full);
    }
    let raw = ctx.as_str(val)?;
    match raw.as_str() {
        "render" => Some(PauseMode::Render),
        "full" => Some(PauseMode::Full),
        _ => None,
    }
}

fn parse_group_arg(val: Val, ctx: &mut HostCtx<'_>) -> Option<String> {
    let raw = ctx.as_str(val)?;
    validate_group_name(&raw)
}

fn parse_attach_options(payload: &Value, sources: &Sources) -> Option<AttachElementOptions> {
    if payload.is_null() {
        return Some(AttachElementOptions::default());
    }
    let object = payload.as_object()?;
    let mut options = AttachElementOptions::default();
    if let Some(value) = object.get("bounds") {
        if !value.is_null() {
            options.bounds = Some(parse_rect_json(value)?);
        }
    }
    if let Some(value) = object.get("pause") {
        let pause_object = value.as_object()?;
        let mut pause = ElementPause::default();
        if let Some(mode) = pause_object.get("mode") {
            pause.mode = parse_pause_mode_value(mode)?;
        }
        if let Some(timeout) = pause_object.get("timeoutMs") {
            pause.timeout_ms = parse_timeout_ms_value(timeout)?;
        }
        if let Some(manual) = pause_object.get("manual") {
            pause.manual = parse_manual_pause_value(manual)?;
        }
        options.pause = pause;
    }
    if let Some(value) = object.get("groups") {
        options.groups = parse_groups_field(value)?;
    }
    if let Some(value) = object.get("script") {
        let raw = value.as_str()?;
        options.script = Some(validate_element_script_path(raw, sources)?);
    }
    Some(options)
}

fn parse_bounds_field(value: &Value) -> Option<Option<Rect>> {
    if value.is_null() {
        return Some(None);
    }
    Some(Some(parse_rect_json(value)?))
}

fn parse_rect_json(value: &Value) -> Option<Rect> {
    let object = value.as_object()?;
    let x = object.get("x")?.as_f64()? as f32;
    let y = object.get("y")?.as_f64()? as f32;
    let width = object.get("width")?.as_f64()? as f32;
    let height = object.get("height")?.as_f64()? as f32;
    let rect = Rect::new(x, y, width, height);
    if rect.is_valid() && width >= 0.0 && height >= 0.0 {
        Some(rect)
    } else {
        None
    }
}

fn parse_pause_patch(value: &Value) -> Option<PausePatch> {
    let object = value.as_object()?;
    let mut patch = PausePatch::default();
    if let Some(mode) = object.get("mode") {
        patch.mode = Some(parse_pause_mode_value(mode)?);
    }
    if let Some(timeout) = object.get("timeoutMs") {
        patch.timeout_ms = Some(parse_timeout_ms_value(timeout)?);
    }
    if let Some(manual) = object.get("manual") {
        patch.manual = Some(parse_manual_pause_value(manual)?);
    }
    Some(patch)
}

fn parse_pause_mode_value(value: &Value) -> Option<PauseMode> {
    PauseMode::parse(value.as_str()?)
}

fn parse_manual_pause_value(value: &Value) -> Option<ManualPause> {
    ManualPause::parse(value.as_str()?)
}

fn parse_timeout_ms_value(value: &Value) -> Option<f64> {
    let number = value.as_f64()?;
    if number.is_finite() && number >= 0.0 {
        Some(number)
    } else {
        None
    }
}

fn validate_group_name(raw: &str) -> Option<String> {
    if raw.chars().any(char::is_control) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_ELEMENT_GROUP_CHARS {
        return None;
    }
    Some(trimmed.to_owned())
}

fn parse_groups_field(value: &Value) -> Option<Vec<String>> {
    let items = value.as_array()?;
    if items.len() > MAX_ELEMENT_GROUPS {
        return None;
    }
    let mut groups = Vec::with_capacity(items.len());
    let mut seen = std::collections::HashSet::new();
    for item in items {
        let group = validate_group_name(item.as_str()?)?;
        if !seen.insert(group.clone()) {
            return None;
        }
        groups.push(group);
    }
    Some(groups)
}

fn validate_element_script_path(raw: &str, sources: &Sources) -> Option<String> {
    if raw.is_empty()
        || raw.chars().count() > MAX_ELEMENT_SCRIPT_CHARS
        || raw.chars().any(char::is_control)
        || raw.trim() != raw
    {
        return None;
    }
    if raw.starts_with('/') || raw.contains('\\') {
        return None;
    }
    let segments: Vec<&str> = raw.split('/').collect();
    if segments.is_empty()
        || segments
            .iter()
            .any(|segment| segment.is_empty() || *segment == "." || *segment == "..")
    {
        return None;
    }
    let is_script = raw.ends_with(".js")
        || raw.ends_with(".jsx")
        || raw.ends_with(".tsx")
        || (raw.ends_with(".ts") && !raw.ends_with(".d.ts"));
    if !is_script || raw.ends_with(".d.ts") {
        return None;
    }
    if sources.get(raw).is_none() && sources.psbc(raw).is_none() {
        return None;
    }
    Some(raw.to_owned())
}

fn validate_element_target(
    scene: &SceneHandle,
    runtime: &ContentRuntime,
    owner: NodeId,
    generation: u64,
    scope: NodeScope,
    id: NodeId,
    allow_scope_root: bool,
) -> Option<NodeId> {
    if !element_owned_by(scene, id, owner) {
        return None;
    }
    if !runtime.node_visible_for(scene, id, generation) {
        return None;
    }
    if let Some(root) = scope.root {
        if !scene.is_in_subtree(root, id) {
            return None;
        }
        if !allow_scope_root && id == root {
            return None;
        }
    }
    Some(id)
}

fn matched_group_elements(
    scene: &SceneHandle,
    runtime: &ContentRuntime,
    owner: NodeId,
    generation: u64,
    scope: NodeScope,
    group: &str,
) -> Vec<NodeId> {
    let hidden = runtime.hidden_owned_ids(scene, generation);
    scene
        .order()
        .into_iter()
        .filter(|id| {
            if hidden.contains(id) || !scope.includes(scene, *id) {
                return false;
            }
            if !runtime.node_visible_for(scene, *id, generation) {
                return false;
            }
            scene.node(*id).is_some_and(|snapshot| {
                matches!(
                    snapshot.state,
                    NodeStateSnapshot::Element {
                        owner_content,
                        ref groups,
                        ..
                    } if owner_content == owner && groups.iter().any(|tag| tag == group)
                )
            })
        })
        .collect()
}

fn scoped_scene_json(
    scene: &SceneHandle,
    runtime: &ContentRuntime,
    generation: u64,
    scope_root: NodeId,
) -> Value {
    if !runtime.node_visible_for(scene, scope_root, generation) {
        return Value::Null;
    }
    let hidden = runtime.hidden_owned_ids(scene, generation);
    let subtree: std::collections::HashSet<NodeId> =
        scene.subtree_order(scope_root).into_iter().collect();
    let mut snapshot = scene.snapshot();
    snapshot.root = scope_root;
    snapshot
        .nodes
        .retain(|node| subtree.contains(&node.id) && !hidden.contains(&node.id));
    for node in &mut snapshot.nodes {
        node.children
            .retain(|child| subtree.contains(child) && !hidden.contains(child));
    }
    snapshot.to_json()
}

fn build_tools_module(
    host: &mut Host<'_>,
    owner: NodeId,
    weak_scene: WeakScene,
    tools: ToolLayer,
    runtime: ContentRuntime,
    generation: u64,
) -> Val {
    let ctx = host.ctx();
    let module = ctx.new_object(4);

    let register_scene = weak_scene.clone();
    let register_tools = tools.clone();
    let register = ctx.new_local_fn(
        "register",
        move |ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(raw_name) = ctx.as_str(args.get(0)) else {
                return Ok(Val::Null);
            };
            let Some(name) = validate_tool_name(&raw_name) else {
                return Ok(Val::Null);
            };
            let handler_val = args.get(1);
            let handler = if handler_val.is_nullish() {
                DEFAULT_TOOL_HANDLER.to_owned()
            } else {
                let Some(raw_handler) = ctx.as_str(handler_val) else {
                    return Ok(Val::Null);
                };
                let Some(handler) = validate_tool_handler(&raw_handler) else {
                    return Ok(Val::Null);
                };
                handler
            };
            let Some(scene) = upgrade_scene(&register_scene) else {
                return Ok(Val::Null);
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Null);
            }
            match register_tools.register_scripted_tool(owner, generation, &name, &handler) {
                Ok(id) => Ok(Val::Num(id.0 as f64)),
                Err(_) => Ok(Val::Null),
            }
        },
    );
    ctx.obj_set_str(module, "register", register);

    let session_tools = tools.clone();
    let session_scene = weak_scene.clone();
    let session_runtime = runtime.clone();
    let session = ctx.new_local_fn("session", move |ctx, _args| {
        let value = session_json(
            &session_tools,
            &session_runtime,
            &session_scene,
            owner,
            generation,
        );
        Ok(json_to_val(ctx, &value))
    });
    ctx.obj_set_str(module, "session", session);

    let select_scene = weak_scene.clone();
    let select_tools = tools.clone();
    let select_runtime = runtime.clone();
    let select_node = ctx.new_local_fn(
        "selectNode",
        move |_ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let target = match parse_optional_node_arg(args.get(0)) {
                Ok(target) => target,
                Err(()) => return Ok(Val::Bool(false)),
            };
            let Some(scene) = upgrade_scene(&select_scene) else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            if let Some(id) = target
                && !select_runtime.node_visible_for(&scene, id, generation)
            {
                return Ok(Val::Bool(false));
            }
            Ok(Val::Bool(select_tools.select_node(&scene, target).is_ok()))
        },
    );
    ctx.obj_set_str(module, "selectNode", select_node);

    let focus_scene = weak_scene.clone();
    let focus_tools = tools.clone();
    let focus_runtime = runtime.clone();
    let focus_node = ctx.new_local_fn(
        "focusNode",
        move |_ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let target = match parse_optional_node_arg(args.get(0)) {
                Ok(target) => target,
                Err(()) => return Ok(Val::Bool(false)),
            };
            let Some(scene) = upgrade_scene(&focus_scene) else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            if let Some(id) = target
                && !focus_runtime.node_visible_for(&scene, id, generation)
            {
                return Ok(Val::Bool(false));
            }
            Ok(Val::Bool(focus_tools.focus_node(&scene, target).is_ok()))
        },
    );
    ctx.obj_set_str(module, "focusNode", focus_node);

    module
}

fn upgrade_scene(weak: &WeakScene) -> Option<SceneHandle> {
    SceneHandle::from_weak(weak)
}

/// Filter a node snapshot for `generation`: hidden old-generation content-owned controllers
/// and Elements are removed from both the node list and every parent's children list.
fn filtered_node_json(
    scene: &SceneHandle,
    runtime: &ContentRuntime,
    generation: u64,
    id: NodeId,
) -> Option<Value> {
    let hidden = runtime.hidden_owned_ids(scene, generation);
    if hidden.contains(&id) {
        return None;
    }
    let mut snapshot = scene.node(id)?;
    snapshot.children.retain(|child| !hidden.contains(child));
    Some(snapshot.to_json())
}

fn filtered_scene_json(scene: &SceneHandle, runtime: &ContentRuntime, generation: u64) -> Value {
    let hidden = runtime.hidden_owned_ids(scene, generation);
    let mut snapshot = scene.snapshot();
    snapshot.nodes.retain(|node| !hidden.contains(&node.id));
    for node in &mut snapshot.nodes {
        node.children.retain(|child| !hidden.contains(child));
    }
    snapshot.to_json()
}

/// Mutating content capabilities require the VM's owner node to be the current content node
/// (or, during initial VM construction before the Content node is attached, no content node
/// mounted and the preassigned owner id unused).
fn content_can_mutate(scene: &SceneHandle, owner: NodeId) -> bool {
    match scene.content_id() {
        Some(current) => current == owner,
        None => scene.node(owner).is_none(),
    }
}

fn controller_owned_by(scene: &SceneHandle, controller: NodeId, owner: NodeId) -> bool {
    scene.node(controller).is_some_and(|snapshot| {
        snapshot.kind == NodeKind::Controller
            && matches!(
                snapshot.state,
                NodeStateSnapshot::Controller {
                    owner_content: Some(content),
                    ..
                } if content == owner
            )
    })
}

fn element_owned_by(scene: &SceneHandle, element: NodeId, owner: NodeId) -> bool {
    scene.node(element).is_some_and(|snapshot| {
        snapshot.kind == NodeKind::Element
            && matches!(
                snapshot.state,
                NodeStateSnapshot::Element { owner_content, .. } if owner_content == owner
            )
    })
}

fn validate_element_export(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_ELEMENT_EXPORT_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed.to_owned())
}

fn parse_node_id(val: Val) -> Option<NodeId> {
    let id = val.as_i64()?;
    if id < 0 {
        return None;
    }
    Some(NodeId(id as u64))
}

fn parse_connection_id(val: Val) -> Option<u64> {
    let id = val.as_i64()?;
    if id < 0 {
        return None;
    }
    Some(id as u64)
}

/// Parse a nullable node id argument: `null`/`undefined` clears, a non-negative integer id
/// selects, any other value is invalid.
fn parse_optional_node_arg(val: Val) -> Result<Option<NodeId>, ()> {
    if val.is_nullish() {
        return Ok(None);
    }
    parse_node_id(val).map(Some).ok_or(())
}

fn sanitize_label(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut last_space = false;
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
                last_space = true;
            }
            continue;
        }
        if out.chars().count() >= MAX_CONTROLLER_LABEL_CHARS {
            break;
        }
        out.push(ch);
        last_space = false;
    }
    let trimmed = out.trim().to_owned();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn validate_tool_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_TOOL_NAME_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed.to_owned())
}

fn validate_tool_handler(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_TOOL_HANDLER_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed.to_owned())
}

fn parse_controller_command(name: &str, payload: &Value) -> Option<ControllerCommand> {
    match name {
        "setColor" => Some(ControllerCommand::SetColor(parse_color_json(payload)?)),
        "clearColor" => Some(ControllerCommand::ClearColor),
        "setVisible" => Some(ControllerCommand::SetVisible(parse_visible_json(payload)?)),
        "setColors" => {
            let object = payload.as_object()?;
            let minor = object
                .get("minor")
                .or_else(|| object.get("minorColor"))
                .and_then(parse_color_json)?;
            let major = object
                .get("major")
                .or_else(|| object.get("majorColor"))
                .and_then(parse_color_json)?;
            Some(ControllerCommand::SetColors { minor, major })
        }
        "clearColors" => Some(ControllerCommand::ClearColors),
        _ => None,
    }
}

fn parse_visible_json(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(visible) => Some(*visible),
        Value::Object(object) => object.get("visible").and_then(Value::as_bool),
        _ => None,
    }
}

fn parse_color_json(value: &Value) -> Option<[f32; 4]> {
    match value {
        Value::Array(items) => {
            if items.len() != 4 {
                return None;
            }
            Some([
                finite_component(&items[0])?,
                finite_component(&items[1])?,
                finite_component(&items[2])?,
                finite_component(&items[3])?,
            ])
        }
        Value::Object(object) => {
            let r = finite_component(object.get("r")?)?;
            let g = finite_component(object.get("g")?)?;
            let b = finite_component(object.get("b")?)?;
            let a = match object.get("a") {
                Some(Value::Null) | None => 1.0,
                Some(value) => finite_component(value)?,
            };
            Some([r, g, b, a])
        }
        _ => None,
    }
}

fn finite_component(value: &Value) -> Option<f32> {
    let n = value.as_f64()?;
    if !n.is_finite() {
        return None;
    }
    let f = n as f32;
    f.is_finite().then_some(f)
}

fn json_to_val(ctx: &mut HostCtx<'_>, value: &Value) -> Val {
    Data::from_json(value).to_val(ctx)
}

/// JSON snapshot of the editor session plus active tool descriptors filtered to
/// `generation` (old-generation scripted tools and hidden controller references are not
/// leaked to candidate top-level reads).
fn session_json(
    tools: &ToolLayer,
    runtime: &ContentRuntime,
    weak_scene: &WeakScene,
    owner: NodeId,
    generation: u64,
) -> Value {
    let mut session = tools.session_for_generation(owner, generation, Some(NAVIGATION_TOOL));
    if let Some(scene) = upgrade_scene(weak_scene) {
        if let Some(id) = session.selected_node
            && !runtime.node_visible_for(&scene, id, generation)
        {
            session.selected_node = None;
        }
        if let Some(id) = session.focused_node
            && !runtime.node_visible_for(&scene, id, generation)
        {
            session.focused_node = None;
        }
    }
    let active_tools: Vec<Value> = tools
        .visible_descriptors(owner, generation)
        .iter()
        .filter(|tool| tool.active)
        .map(tool_descriptor_json)
        .collect();
    let capture = session.capture.map(|capture| {
        let mut object = serde_json::Map::new();
        object.insert("tool".to_owned(), json!(capture.tool.0));
        object.insert(
            "kind".to_owned(),
            json!(match capture.kind {
                crate::tools::CaptureKind::Pan => "pan",
                crate::tools::CaptureKind::ToolDrag => "toolDrag",
            }),
        );
        if let Some(center) = capture.start_center {
            object.insert(
                "startCenter".to_owned(),
                json!([finite_f64(center[0]), finite_f64(center[1])]),
            );
        }
        Value::Object(object)
    });
    json!({
        "activeTool": session.active_tool.map(|id| id.0),
        "activeTools": active_tools,
        "selectedNode": session.selected_node.map(|id| id.0),
        "focusedNode": session.focused_node.map(|id| id.0),
        "capture": capture,
    })
}

fn tool_descriptor_json(tool: &ToolDescriptor) -> Value {
    json!({
        "id": tool.id.0,
        "name": tool.name,
        "active": tool.active,
        "scripted": tool.scripted,
        "owner": tool.owner.map(|id| id.0),
        "handler": tool.handler,
    })
}

/// JSON payload fired on the `node-event` signal for one queued `ControllerEvent`.
pub(crate) fn node_event_json(event: &crate::scene::ControllerEvent) -> Value {
    json!({
        "phase": event.phase.as_str(),
        "controller": event.controller.0,
        "ownerContent": event.owner_content.map(|id| id.0),
        "snapshot": event.snapshot.to_json(),
    })
}

/// Drain queued controller events to the current content VM's `node-event` signal.
///
/// Events with no owner, an unknown owner, or an owner that is not the currently mounted
/// content node are dropped safely. Non-exit phases are dropped if their controller node no
/// longer exists in the tree (direct existence check with no snapshot clone; poll events
/// never accumulate for removed nodes); exit events are delivered while the owning content VM
/// is still alive. Listener callbacks may attach/remove controllers; new events are picked up
/// in bounded follow-up batches. The event JSON payload is built lazily only when a listener
/// consumes it; `Script::fire` returns false without entering the VM or building the payload
/// when no listener is connected (so idle drain never enters a VM without listeners).
pub(crate) fn drain_controller_events(scene: &SceneHandle) -> bool {
    let mut fired_any = false;
    let mut processed = 0usize;
    while processed < MAX_EVENTS_PER_DRAIN {
        let events = scene.take_controller_events();
        if events.is_empty() {
            break;
        }
        let mut fired_batch = false;
        for event in events {
            if processed >= MAX_EVENTS_PER_DRAIN {
                break;
            }
            processed += 1;
            let Some(owner) = event.owner_content else {
                continue;
            };
            if event.phase != LifecyclePhase::Exit && !scene.node_exists(event.controller) {
                continue;
            }
            let Some(content_id) = scene.content_id() else {
                continue;
            };
            if content_id != owner {
                continue;
            }
            let Some(unit) = scene.content_unit() else {
                continue;
            };
            if unit.owner_node_id() != owner {
                continue;
            }
            if unit.fire_node_event_lazy(|| node_event_json(&event)) {
                fired_any = true;
                fired_batch = true;
            }
        }
        if !fired_batch {
            break;
        }
    }
    fired_any
}

/// Interpret a scripted tool handler result.
///
/// `Bool(true)` and `{handled: true}` consume; `Bool(false)`, `{handled: false}`, `Nil`
/// (undefined/null) pass through. Any other shape is an invalid result (logged diagnostic,
/// treated as pass by the dispatcher).
pub(crate) fn interpret_tool_result(result: &Data) -> Result<bool, String> {
    match result {
        Data::Nil => Ok(false),
        Data::Bool(value) => Ok(*value),
        Data::Map(fields) => match fields.get("handled") {
            Some(Data::Bool(value)) => Ok(*value),
            Some(_) => Err("object handled field must be a boolean".to_owned()),
            None => Err("object result must include a boolean handled field".to_owned()),
        },
        _ => Err("result must be a boolean or an object with a boolean handled field".to_owned()),
    }
}

/// Call one scripted tool handler (active or capturing) and interpret its result. Errors,
/// missing handlers, invalid results, and missing owner VMs log a host diagnostic once per
/// distinct message per tool and are treated as a pass without panicking.
pub(crate) fn dispatch_scripted_tool(
    scene: &SceneHandle,
    tools: &ToolLayer,
    tool: &crate::tools::ScriptedToolInfo,
    base_event: &Value,
) -> bool {
    let Some(unit) = resolve_owner_unit(scene, tool) else {
        tools.report_scripted_tool_error(tool.id, "owner content is not mounted");
        return false;
    };
    if tool.generation != unit.active_generation() {
        return false;
    }
    let event = with_tool_fields(base_event, tool);
    match unit.call_tool_handler(&tool.handler, &event) {
        Ok(result) => match interpret_tool_result(&result) {
            Ok(handled) => {
                tools.clear_scripted_tool_errors(tool.id);
                handled
            }
            Err(reason) => {
                tools.report_scripted_tool_error(
                    tool.id,
                    &format!("invalid handler result: {reason}"),
                );
                false
            }
        },
        Err(error) => {
            tools.report_scripted_tool_error(tool.id, &error.summary());
            false
        }
    }
}

/// Dispatch a point event through active scripted tools in registration order. Returns the id
/// of the first tool that consumed the event (boolean true or `{handled:true}`), or `None`
/// when all tools passed.
pub(crate) fn dispatch_active_scripted_tools(
    scene: &SceneHandle,
    tools: &ToolLayer,
    base_event: &Value,
) -> Option<ToolId> {
    let unit = scene.content_unit()?;
    let owner = unit.owner_node_id();
    let generation = unit.active_generation();
    if generation == 0 {
        return None;
    }
    for tool in tools.active_scripted_tools_for(owner, generation) {
        if dispatch_scripted_tool(scene, tools, &tool, base_event) {
            return Some(tool.id);
        }
    }
    None
}

fn resolve_owner_unit(
    scene: &SceneHandle,
    tool: &crate::tools::ScriptedToolInfo,
) -> Option<Rc<ContentUnit>> {
    if scene.content_id() != Some(tool.owner) {
        return None;
    }
    let unit = scene.content_unit()?;
    (unit.owner_node_id() == tool.owner).then_some(unit)
}

fn with_tool_fields(base_event: &Value, tool: &crate::tools::ScriptedToolInfo) -> Value {
    let mut event = base_event.clone();
    if let Some(object) = event.as_object_mut() {
        object.insert("toolId".to_owned(), json!(tool.id.0));
        object.insert("toolName".to_owned(), json!(tool.name));
    }
    event
}

/// Build the base JSON event for the wheel input point (tool fields added per handler call).
pub(crate) fn wheel_tool_event(event: &WheelEvent) -> Value {
    json!({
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
        "ticks": finite_option_f64(event.ticks),
        "ticks_x": finite_option_f64(event.ticks_x),
        "unrouted_dy": finite_option_f64(event.unrouted_dy),
        "page": event.page,
        "phase": gesture_phase_str(event.phase),
        "cancelled": event.cancelled,
        "momentum": event.momentum,
    })
}

/// Build the base JSON event for the magnify input point.
pub(crate) fn magnify_tool_event(event: &MagnifyEvent) -> Value {
    json!({
        "kind": "magnify",
        "x": finite_f64(event.x),
        "y": finite_f64(event.y),
        "delta": finite_f64(event.delta),
        "phase": gesture_phase_str(event.phase),
        "cancelled": event.cancelled,
        "wheel": event.wheel,
        "ticks": finite_option_f64(event.ticks),
    })
}

/// Build the base JSON event for one drag phase.
#[allow(clippy::too_many_arguments)]
pub(crate) fn drag_tool_event(
    button: PointerButton,
    touch: bool,
    pointer_kind: PointerKind,
    phase: Phase,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    cancelled: bool,
) -> Value {
    json!({
        "kind": "drag",
        "phase": phase_str(phase),
        "x": finite_f64(x),
        "y": finite_f64(y),
        "dx": finite_f64(dx),
        "dy": finite_f64(dy),
        "button": button_str(button),
        "pointerKind": pointer_kind_str(pointer_kind),
        "touch": touch,
        "cancelled": cancelled,
    })
}

/// Build the base JSON event for the long-press input point.
pub(crate) fn long_press_tool_event(
    pointer: [f32; 2],
    world: [f32; 2],
    pointer_kind: PointerKind,
) -> Value {
    json!({
        "kind": "long_press",
        "x": finite_f64(pointer[0]),
        "y": finite_f64(pointer[1]),
        "worldX": finite_f64(world[0]),
        "worldY": finite_f64(world[1]),
        "pointerKind": pointer_kind_str(pointer_kind),
    })
}

fn gesture_phase_str(phase: rune::GesturePhase) -> &'static str {
    match phase {
        rune::GesturePhase::Began => "began",
        rune::GesturePhase::Moved => "moved",
        rune::GesturePhase::Ended => "ended",
    }
}

fn phase_str(phase: Phase) -> &'static str {
    match phase {
        Phase::Down => "down",
        Phase::Move => "move",
        Phase::Up => "up",
    }
}

fn pointer_kind_str(kind: PointerKind) -> &'static str {
    match kind {
        PointerKind::Mouse => "mouse",
        PointerKind::Touch => "touch",
        PointerKind::Pen => "pen",
    }
}

fn button_str(button: PointerButton) -> String {
    match button {
        PointerButton::Primary => "primary".to_owned(),
        PointerButton::Secondary => "secondary".to_owned(),
        PointerButton::Middle => "middle".to_owned(),
        PointerButton::Back => "back".to_owned(),
        PointerButton::Forward => "forward".to_owned(),
        PointerButton::Other(number) => format!("other:{number}"),
        _ => "other".to_owned(),
    }
}

fn finite_f64(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        0.0
    }
}

fn finite_option_f64(value: Option<f32>) -> Option<f64> {
    value.and_then(|value| value.is_finite().then_some(f64::from(value)))
}
