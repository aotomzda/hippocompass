//! Narrow host capabilities exposed to PsychoScript VMs.
//!
//! Setup only registers modules, host signals, and synchronous host functions; it never
//! runs user lifecycle code or schedules timers. Every VM boot/reload gets fresh bindings
//! over the shared host camera and config store.
//!
//! Mounted content units and direct input hook units both receive:
//! - `@app/camera`: `get()` (narrow plain snapshot from the canonical view transform),
//!   `panBy(dx, dy)` (screen-point delta), `zoomAt(screenX, screenY, factor)`,
//!   `focusBounds(x, y, w, h, padding?)`, `focusPoint(x, y, zoom?)`, `reset()`.
//!   Commands are camera-service policy commands and return a boolean changed flag.
//! - `@app/config`: `get()` (current JSON snapshot) and the `changed` host signal fired by
//!   the host on valid config edits. No setters.
//!
//! Mounted content units additionally receive the content-only editor modules built in
//! `editor_api`: `@app/nodes` (plain node/scene snapshots, owned controller attach/remove and
//! narrow parent commands, owner-scoped generic Element attach/update/remove, and the
//! `node-event` host signal), `@app/tools` (scripted tool registration plus editor session
//! snapshot/node selection), and `@app/signals` (runtime-only, generation-tagged node signal
//! declaration/connect/disconnect/emit and scoped read-only graph introspection). Scripted
//! Element node VMs receive `@app/camera`, `@app/config`, subtree-scoped `@app/nodes`, and
//! subtree-scoped `@app/signals`. Direct input hook units never receive `@app/nodes`,
//! `@app/tools`, or `@app/signals`.
//!
//! `@app/input` is retired and never registered. Content units never receive raw viewport input;
//! input hook units receive raw input through the host's direct `handleInput` envelope
//! (`input_hooks`), and wheel input with no hook consumption runs the native host default
//! (`input::apply_wheel_default`). No UI capabilities are exposed.

use std::rc::Rc;

use rune_psychoscript::{Data, DirectArgs, Host, JsResult, Val};

use crate::camera::{CameraHandle, Rect};
use crate::config::ConfigStore;
use crate::scene::{NodeId, WeakScene};
use crate::tools::ToolLayer;

/// Capability module name for the host camera.
pub const CAMERA_MODULE: &str = "@app/camera";
/// Capability module name for the generic host config.
pub const CONFIG_MODULE: &str = "@app/config";
/// Host signal fired into mounted content and input hooks when config.json changes to valid
/// JSON.
pub const CONFIG_CHANGED_SIGNAL: &str = "config-changed";

/// Register `@app/camera` and `@app/config` for one input-hook VM boot. `@app/input` is
/// retired and never registered, and hook VMs never receive `@app/nodes` or `@app/tools`.
pub(crate) fn register(
    host: &mut Host<'_>,
    camera: &Rc<CameraHandle>,
    config: &Rc<ConfigStore>,
) -> JsResult<()> {
    register_camera_and_config(host, camera, config)
}

/// Register all content VM capabilities: `@app/camera` and `@app/config` plus the
/// content-only `@app/nodes` and `@app/tools` editor modules bound to the owner content node,
/// the shared `RootScene` (weak) and the host tool layer.
pub(crate) fn register_content(
    host: &mut Host<'_>,
    camera: &Rc<CameraHandle>,
    config: &Rc<ConfigStore>,
    owner_node: NodeId,
    weak_scene: &WeakScene,
    tools: &ToolLayer,
    runtime: &crate::content_runtime::ContentRuntime,
    node_runtime: &Rc<crate::node_runtime::NodeRuntime>,
    generation: u64,
) -> JsResult<()> {
    register_camera_and_config(host, camera, config)?;
    crate::editor_api::register_nodes_module(
        host,
        owner_node,
        weak_scene,
        runtime,
        node_runtime,
        generation,
    )?;
    crate::editor_api::register_tools_module(
        host, owner_node, weak_scene, tools, runtime, generation,
    )?;
    crate::editor_api::register_signals_module(
        host,
        weak_scene,
        runtime,
        node_runtime,
        generation,
    )?;
    Ok(())
}

pub(crate) fn register_camera_and_config(
    host: &mut Host<'_>,
    camera: &Rc<CameraHandle>,
    config: &Rc<ConfigStore>,
) -> JsResult<()> {
    let camera_module = build_camera_module(host, Rc::clone(camera));
    let config_signal = host.signal(CONFIG_CHANGED_SIGNAL)?;
    let config_module = build_config_module(host, Rc::clone(config), config_signal);
    host.register_module(CAMERA_MODULE, camera_module);
    host.register_module(CONFIG_MODULE, config_module);
    Ok(())
}

fn build_camera_module(host: &mut Host<'_>, camera: Rc<CameraHandle>) -> Val {
    let ctx = host.ctx();
    let module = ctx.new_object(7);

    let camera_get = Rc::clone(&camera);
    let get = ctx.new_local_fn("get", move |ctx, _args| {
        let transform = camera_get.view_transform();
        let center = transform.center();
        let viewport = transform.viewport_size();
        let visible = transform.visible_world_rect(0.0);
        let value = serde_json::json!({
            "centerX": center[0],
            "centerY": center[1],
            "zoom": transform.zoom(),
            "viewportWidth": viewport[0],
            "viewportHeight": viewport[1],
            "visibleWorld": {
                "x": visible.x,
                "y": visible.y,
                "w": visible.width,
                "h": visible.height,
            },
        });
        Ok(Data::from_json(&value).to_val(ctx))
    });
    ctx.obj_set_str(module, "get", get);

    let camera_pan = Rc::clone(&camera);
    let pan_by = ctx.new_local_fn("panBy", move |_ctx, args: DirectArgs<'_>| {
        let dx = finite_f32(args.get(0)).unwrap_or(0.0);
        let dy = finite_f32(args.get(1)).unwrap_or(0.0);
        Ok(Val::Bool(camera_pan.pan_by_screen_delta(dx, dy)))
    });
    ctx.obj_set_str(module, "panBy", pan_by);

    let camera_zoom = Rc::clone(&camera);
    let zoom_at = ctx.new_local_fn("zoomAt", move |_ctx, args: DirectArgs<'_>| {
        let anchor = [
            finite_f32(args.get(0)).unwrap_or(f32::NAN),
            finite_f32(args.get(1)).unwrap_or(f32::NAN),
        ];
        let factor = finite_f32(args.get(2)).unwrap_or(f32::NAN);
        Ok(Val::Bool(camera_zoom.zoom_at_screen(anchor, factor)))
    });
    ctx.obj_set_str(module, "zoomAt", zoom_at);

    let camera_fit = Rc::clone(&camera);
    let focus_bounds = ctx.new_local_fn("focusBounds", move |_ctx, args: DirectArgs<'_>| {
        let x = finite_f32(args.get(0)).unwrap_or(f32::NAN);
        let y = finite_f32(args.get(1)).unwrap_or(f32::NAN);
        let w = finite_f32(args.get(2)).unwrap_or(f32::NAN);
        let h = finite_f32(args.get(3)).unwrap_or(f32::NAN);
        let padding = finite_f32(args.get(4)).unwrap_or(0.0);
        Ok(Val::Bool(
            camera_fit.fit_bounds(Rect::new(x, y, w, h), padding),
        ))
    });
    ctx.obj_set_str(module, "focusBounds", focus_bounds);

    let camera_focus = Rc::clone(&camera);
    let focus_point = ctx.new_local_fn("focusPoint", move |_ctx, args: DirectArgs<'_>| {
        let point = [
            finite_f32(args.get(0)).unwrap_or(f32::NAN),
            finite_f32(args.get(1)).unwrap_or(f32::NAN),
        ];
        let zoom = finite_f32(args.get(2));
        Ok(Val::Bool(camera_focus.focus_point(point, zoom)))
    });
    ctx.obj_set_str(module, "focusPoint", focus_point);

    let camera_reset = Rc::clone(&camera);
    let reset = ctx.new_local_fn("reset", move |_ctx, _args| {
        Ok(Val::Bool(camera_reset.reset()))
    });
    ctx.obj_set_str(module, "reset", reset);

    module
}

fn build_config_module(host: &mut Host<'_>, config: Rc<ConfigStore>, changed_signal: Val) -> Val {
    let ctx = host.ctx();
    let module = ctx.new_object(2);
    let get = ctx.new_local_fn("get", move |ctx, _args| {
        let value = config.get();
        Ok(Data::from_json(&value).to_val(ctx))
    });
    ctx.obj_set_str(module, "get", get);
    ctx.obj_set_str(module, "changed", changed_signal);
    module
}

fn finite_f32(value: Val) -> Option<f32> {
    let n = value.as_f64()?;
    if !n.is_finite() {
        return None;
    }
    let f = n as f32;
    f.is_finite().then_some(f)
}
