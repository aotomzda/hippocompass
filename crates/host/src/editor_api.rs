//! Content-only editor script capabilities: `@app/nodes` and `@app/tools`.
//!
//! Mounted content VMs receive `@app/camera`, `@app/config`, and these two additional
//! narrow capability modules. Input hook VMs never receive `@app/nodes` or `@app/tools`
//! (they keep only `@app/camera` + `@app/config`), and `@app/input` remains retired.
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

use std::rc::Rc;

use rune::{MagnifyEvent, Phase, PointerButton, PointerKind, WheelEvent};
use rune_psychoscript::{Data, Host, HostCtx, JsResult, Val};
use serde_json::{Value, json};

use crate::content::ContentUnit;
use crate::content_runtime::ContentRuntime;
use crate::scene::{
    ControllerCommand, ControllerState, ElementState, LifecyclePhase, NodeId, NodeKind, NodeSpec,
    NodeState, NodeStateSnapshot, SceneHandle, WeakScene,
};
use crate::tools::{NAVIGATION_TOOL, ToolDescriptor, ToolId, ToolLayer};

/// Capability module name for host node tree snapshots and controller operations.
pub const NODES_MODULE: &str = "@app/nodes";
/// Capability module name for scripted tool registration and editor session snapshots.
pub const TOOLS_MODULE: &str = "@app/tools";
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

/// Register the content-only `@app/nodes` capability module plus its `node-event` signal.
pub(crate) fn register_nodes_module(
    host: &mut Host<'_>,
    owner: NodeId,
    weak_scene: &WeakScene,
    runtime: &ContentRuntime,
    generation: u64,
) -> JsResult<()> {
    let node_event_signal = host.signal(NODE_EVENT_SIGNAL)?;
    let module = build_nodes_module(
        host,
        owner,
        weak_scene.clone(),
        runtime.clone(),
        generation,
        node_event_signal,
    );
    host.register_module(NODES_MODULE, module);
    Ok(())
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

fn build_nodes_module(
    host: &mut Host<'_>,
    owner: NodeId,
    weak_scene: WeakScene,
    runtime: ContentRuntime,
    generation: u64,
    node_event_signal: Val,
) -> Val {
    let ctx = host.ctx();
    let module = ctx.new_object(10);

    let root_scene = weak_scene.clone();
    let root_runtime = runtime.clone();
    let root = ctx.new_local_fn("root", move |ctx, _args| {
        let value = match upgrade_scene(&root_scene) {
            Some(scene) => filtered_node_json(&scene, &root_runtime, generation, scene.root_id())
                .unwrap_or(Value::Null),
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
                    filtered_node_json(&scene, &get_runtime, generation, id).unwrap_or(Value::Null)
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
            Some(scene) => filtered_scene_json(&scene, &list_runtime, generation),
            None => Value::Null,
        };
        Ok(json_to_val(ctx, &value))
    });
    ctx.obj_set_str(module, "list", list);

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

    let attach_element_scene = weak_scene.clone();
    let attach_element_runtime = runtime.clone();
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
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Null);
            }
            let Some(parent) = scene.node(parent_id) else {
                return Ok(Val::Null);
            };
            if parent.kind == NodeKind::Controller {
                return Ok(Val::Null);
            }
            if !attach_element_runtime.node_visible_for(&scene, parent_id, generation) {
                return Ok(Val::Null);
            }
            let spec = NodeSpec::new(NodeState::Element(ElementState::new(owner, export, props)));
            match scene.attach(parent_id, spec) {
                Ok(id) => {
                    attach_element_runtime.tag_element(id, generation);
                    Ok(Val::Num(id.0 as f64))
                }
                Err(_) => Ok(Val::Null),
            }
        },
    );
    ctx.obj_set_str(module, "attachElement", attach_element);

    let set_element_scene = weak_scene.clone();
    let set_element_runtime = runtime.clone();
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
            let export_present = object.contains_key("export");
            let props_present = object.contains_key("props");
            if !export_present && !props_present {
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
            let Some(scene) = upgrade_scene(&set_element_scene) else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            if !element_owned_by(&scene, element_id, owner) {
                return Ok(Val::Bool(false));
            }
            if !set_element_runtime.node_visible_for(&scene, element_id, generation) {
                return Ok(Val::Bool(false));
            }
            Ok(Val::Bool(
                scene.set_element_payload(element_id, export, props),
            ))
        },
    );
    ctx.obj_set_str(module, "setElement", set_element);

    let remove_element_scene = weak_scene.clone();
    let remove_element_runtime = runtime.clone();
    let remove_element = ctx.new_local_fn(
        "removeElement",
        move |_ctx, args: rune_psychoscript::DirectArgs<'_>| {
            let Some(element_id) = parse_node_id(args.get(0)) else {
                return Ok(Val::Bool(false));
            };
            let Some(scene) = upgrade_scene(&remove_element_scene) else {
                return Ok(Val::Bool(false));
            };
            if !content_can_mutate(&scene, owner) {
                return Ok(Val::Bool(false));
            }
            if !element_owned_by(&scene, element_id, owner) {
                return Ok(Val::Bool(false));
            }
            if !remove_element_runtime.node_visible_for(&scene, element_id, generation) {
                return Ok(Val::Bool(false));
            }
            Ok(Val::Bool(scene.detach(element_id).is_ok()))
        },
    );
    ctx.obj_set_str(module, "removeElement", remove_element);

    ctx.obj_set_str(module, "events", node_event_signal);
    module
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
/// longer exists in the tree (poll events never accumulate for removed nodes); exit events are
/// delivered while the owning content VM is still alive. Listener callbacks may attach/remove
/// controllers; new events are picked up in bounded follow-up batches. `Script::fire` returns
/// false without entering the VM when no listener is connected (so idle drain never enters a
/// VM without listeners).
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
            if event.phase != LifecyclePhase::Exit && scene.node(event.controller).is_none() {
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
            let payload = node_event_json(&event);
            if unit.fire_node_event(&payload) {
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
