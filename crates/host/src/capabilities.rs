//! Narrow host capabilities exposed to PsychoScript VMs.
//!
//! Setup only registers modules, host signals, and synchronous host functions; it never
//! runs user lifecycle code or schedules timers. Every VM boot/reload gets fresh bindings
//! over the shared host camera and config store.
//!
//! Content units receive only:
//! - `@app/camera`: `get()` (narrow plain snapshot from the canonical view transform),
//!   `panBy(dx, dy)` (screen-point delta), `zoomAt(screenX, screenY, factor)`,
//!   `focusBounds(x, y, w, h, padding?)`, `focusPoint(x, y, zoom?)`, `reset()`.
//!   Commands are camera-service policy commands and return a boolean changed flag.
//! - `@app/config`: `get()` (current JSON snapshot) and the `changed` host signal fired by
//!   the host on valid config edits. No setters.
//!
//! The default workspace controller additionally receives the controller-only module:
//! - `@app/input`: `events`, a host signal (`workspace-input`) fired by the native view with
//!   raw viewport input payloads. `Script::fire` skips VM entry/data conversion when no
//!   listener is connected. `Connect`/`Once` wrap listener callbacks so a synchronous listener
//!   exception is recorded as actual dispatch failure (while still rethrowing so Rune logs it
//!   via `on_log`); normal returns, including error-level `console.error` calls, are not
//!   failures. Content units never receive this module.

use std::cell::Cell;
use std::rc::Rc;

use rune_psychoscript::{
    Data, DirectArgs, FnHandle, Host, HostCtx, JsError, JsResult, Val, ValHandle,
};

use crate::camera::{CameraHandle, Rect};
use crate::config::ConfigStore;

/// Capability module name for the host camera.
pub const CAMERA_MODULE: &str = "@app/camera";
/// Capability module name for the generic host config.
pub const CONFIG_MODULE: &str = "@app/config";
/// Host signal fired into mounted content when config.json changes to valid JSON.
pub const CONFIG_CHANGED_SIGNAL: &str = "config-changed";
/// Capability module name for raw workspace-controller input events.
pub const INPUT_MODULE: &str = "@app/input";
/// Host signal name for raw viewport input delivered to the workspace controller.
pub const INPUT_SIGNAL: &str = "workspace-input";

/// Register `@app/camera` and `@app/config` for one mounted content VM boot.
pub(crate) fn register(
    host: &mut Host<'_>,
    camera: &Rc<CameraHandle>,
    config: &Rc<ConfigStore>,
) -> JsResult<()> {
    register_camera_and_config(host, camera, config)
}

/// Register `@app/camera`, `@app/config`, and the controller-only `@app/input` module for one
/// workspace-controller VM boot. Mounted content units keep the narrower `register` set.
pub(crate) fn register_workspace(
    host: &mut Host<'_>,
    camera: &Rc<CameraHandle>,
    config: &Rc<ConfigStore>,
    input_failure: Rc<Cell<bool>>,
) -> JsResult<()> {
    register_camera_and_config(host, camera, config)?;
    let input_signal = host.signal(INPUT_SIGNAL)?;
    let input_module = build_input_module(host, input_signal, input_failure)?;
    host.register_module(INPUT_MODULE, input_module);
    Ok(())
}

fn register_camera_and_config(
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

fn build_input_module(
    host: &mut Host<'_>,
    events_signal: Val,
    input_failure: Rc<Cell<bool>>,
) -> JsResult<Val> {
    let ctx = host.ctx();
    let module = ctx.new_object(1);
    let signal_handle = ctx.pin_val(events_signal);
    let connect = ctx
        .obj_get_str(events_signal, "Connect")
        .and_then(|value| ctx.pin_fn(value))
        .ok_or_else(|| JsError::runtime("@app/input host signal has no Connect"))?;
    let once = ctx
        .obj_get_str(events_signal, "Once")
        .and_then(|value| ctx.pin_fn(value))
        .ok_or_else(|| JsError::runtime("@app/input host signal has no Once"))?;

    let connect_failure = Rc::clone(&input_failure);
    let connect_wrapper = ctx.new_local_fn("Connect", move |ctx, args: DirectArgs<'_>| {
        wrapped_subscribe(
            ctx,
            connect,
            signal_handle,
            args,
            Rc::clone(&connect_failure),
        )
    });
    ctx.obj_set_str(events_signal, "Connect", connect_wrapper);

    let once_wrapper = ctx.new_local_fn("Once", move |ctx, args: DirectArgs<'_>| {
        wrapped_subscribe(ctx, once, signal_handle, args, Rc::clone(&input_failure))
    });
    ctx.obj_set_str(events_signal, "Once", once_wrapper);

    ctx.obj_set_str(module, "events", events_signal);
    Ok(module)
}

/// Subscribe a listener through the original host signal subscription function, wrapping
/// synchronous callback exceptions so `WorkspaceController::dispatch_input` can tell an actual
/// listener failure from a normal return (including a listener that logs an error). The wrapper
/// rethrows the original exception so Rune reports it through `on_log`.
fn wrapped_subscribe(
    ctx: &mut HostCtx<'_>,
    subscribe: FnHandle,
    signal: ValHandle,
    args: DirectArgs<'_>,
    input_failure: Rc<Cell<bool>>,
) -> Result<Val, Val> {
    let callback = args.get(0);
    if !ctx.is_fn(callback) {
        // Delegate invalid subscriptions so the host signal raises its standard error.
        let sig = ctx.get_val(signal);
        let subscribe = ctx.get_fn(subscribe);
        return ctx.call_fn_val(subscribe, sig, &[callback]);
    }
    let callback_handle = ctx.pin_val(callback);
    let wrapped = ctx.new_local_fn("inputListener", move |ctx, args: DirectArgs<'_>| {
        let cb = ctx.get_val(callback_handle);
        let mut call_args = Vec::with_capacity(args.len());
        for index in 0..args.len() {
            call_args.push(args.get(index));
        }
        match ctx.call_fn_val(cb, args.this(), &call_args) {
            Ok(value) => Ok(value),
            Err(error) => {
                input_failure.set(true);
                Err(error)
            }
        }
    });
    let sig = ctx.get_val(signal);
    let subscribe = ctx.get_fn(subscribe);
    ctx.call_fn_val(subscribe, sig, &[wrapped])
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
