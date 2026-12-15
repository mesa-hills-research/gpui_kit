//! The `window` global exposes GPUI window dimensions, type metrics, and
//! platform state. Scripts can read them during `render` to size a view from
//! the viewport.
//!
//! Changing the rem size, focus, or platform state mutates the window. Apply
//! the same phase checks as for overlays to prevent changes during render or
//! layout.

use gpui::{Window, WindowAppearance};
use rquickjs::{Ctx, Exception, Object, Result as JsResult, function::Func};

use crate::action::ShellAction;
use crate::scope::{self, ScopePhase};

/// Installs the host halves of the `window` measurement and control members.
pub(super) fn install(ctx: &Ctx<'_>) -> JsResult<()> {
    let globals = ctx.globals();

    // The reads. Legal from `render`, because a view that sizes itself from
    // the window has to ask during the pass that draws it.
    globals.set(
        "__window_rem_size",
        Func::from(|ctx: Ctx<'_>| -> JsResult<f32> {
            read(&ctx, "window.rem_size()", |window| {
                f32::from(window.rem_size())
            })
        }),
    )?;
    globals.set(
        "__window_line_height",
        Func::from(|ctx: Ctx<'_>| -> JsResult<f32> {
            read(&ctx, "window.line_height()", |window| {
                f32::from(window.line_height())
            })
        }),
    )?;
    globals.set("__window_viewport_size", Func::from(viewport_size))?;
    globals.set("__window_bounds", Func::from(bounds))?;
    globals.set("__window_mouse_position", Func::from(mouse_position))?;
    globals.set(
        "__window_appearance",
        Func::from(|ctx: Ctx<'_>| -> JsResult<String> {
            read(&ctx, "window.appearance()", |window| {
                appearance_name(window.appearance()).to_owned()
            })
        }),
    )?;
    // Read each flag separately so a single query doesn't fetch all three and
    // allocate an object.
    globals.set(
        "__window_is_active",
        Func::from(|ctx: Ctx<'_>| -> JsResult<bool> {
            read(&ctx, "window.is_window_active()", Window::is_window_active)
        }),
    )?;
    globals.set(
        "__window_is_fullscreen",
        Func::from(|ctx: Ctx<'_>| -> JsResult<bool> {
            read(&ctx, "window.is_fullscreen()", Window::is_fullscreen)
        }),
    )?;
    globals.set(
        "__window_is_maximized",
        Func::from(|ctx: Ctx<'_>| -> JsResult<bool> {
            read(&ctx, "window.is_maximized()", Window::is_maximized)
        }),
    )?;

    // Like `cx.notify()`, window changes require an event or task.
    globals.set(
        "__window_set_rem_size",
        Func::from(|ctx: Ctx<'_>, size: f32| -> JsResult<()> {
            write(&ctx, "window.set_rem_size()", |window, _| {
                window.set_rem_size(gpui::px(size));
            })
        }),
    )?;
    globals.set(
        "__window_refresh",
        Func::from(|ctx: Ctx<'_>| -> JsResult<()> {
            write(&ctx, "window.refresh()", |window, _| window.refresh())
        }),
    )?;
    globals.set(
        "__window_focus_next",
        Func::from(|ctx: Ctx<'_>| -> JsResult<()> {
            write(&ctx, "window.focus_next()", |window, app| {
                window.focus_next(app)
            })
        }),
    )?;
    globals.set(
        "__window_focus_prev",
        Func::from(|ctx: Ctx<'_>| -> JsResult<()> {
            write(&ctx, "window.focus_prev()", |window, app| {
                window.focus_prev(app)
            })
        }),
    )?;
    globals.set(
        "__window_activate",
        Func::from(|ctx: Ctx<'_>| -> JsResult<()> {
            write(&ctx, "window.activate_window()", |window, _| {
                window.activate_window()
            })
        }),
    )?;
    globals.set(
        "__window_minimize",
        Func::from(|ctx: Ctx<'_>| -> JsResult<()> {
            write(&ctx, "window.minimize_window()", |window, _| {
                window.minimize_window()
            })
        }),
    )?;
    globals.set(
        "__window_zoom",
        Func::from(|ctx: Ctx<'_>| -> JsResult<()> {
            write(&ctx, "window.zoom_window()", |window, _| {
                window.zoom_window()
            })
        }),
    )?;
    globals.set(
        "__window_toggle_fullscreen",
        Func::from(|ctx: Ctx<'_>| -> JsResult<()> {
            write(&ctx, "window.toggle_fullscreen()", |window, _| {
                window.toggle_fullscreen()
            })
        }),
    )?;

    globals.set("__bind_keys", Func::from(bind_keys))?;
    globals.set(
        "__dispatch_action",
        Func::from(|ctx: Ctx<'_>, action: String| -> JsResult<()> {
            if action.is_empty() {
                return Err(Exception::throw_type(
                    &ctx,
                    "window.dispatch_action(action) expects a non-empty action name",
                ));
            }
            write(&ctx, "window.dispatch_action()", |window, app| {
                window.dispatch_action(Box::new(ShellAction::new(action)), app);
            })
        }),
    )?;

    Ok(())
}

/// Installs a list of `{ keystroke, action, context? }` bindings. Validate the
/// entire list before changing the keymap so a typo cannot leave part of it
/// installed.
///
/// `App::bind_keys` applies to all windows. The optional `context` predicate
/// matches the `key_context(...)` declared by an element.
fn bind_keys(ctx: Ctx<'_>, bindings: Vec<Object<'_>>) -> JsResult<u32> {
    let phase = scope::current_phase();
    if !phase.is_some_and(ScopePhase::allows_notify) {
        return Err(Exception::throw_type(
            &ctx,
            &format!(
                "cx.bind_keys() is not allowed during the `{}` phase; bind keys from \
                 init(), an event handler or a task",
                phase.map(ScopePhase::as_str).unwrap_or("none")
            ),
        ));
    }

    let mut parsed = Vec::with_capacity(bindings.len());
    for (index, binding) in bindings.iter().enumerate() {
        let keystroke: String = binding.get("keystroke").map_err(|_| {
            Exception::throw_type(
                &ctx,
                &format!("binding {index} needs a `keystroke`, such as \"cmd-s\""),
            )
        })?;
        let action: String = binding.get("action").map_err(|_| {
            Exception::throw_type(
                &ctx,
                &format!("binding {index} needs an `action`, such as \"save\""),
            )
        })?;
        if action.is_empty() {
            return Err(Exception::throw_type(
                &ctx,
                &format!("binding {index} has an empty `action`"),
            ));
        }
        let context: Option<String> = binding.get("context").ok();
        // Parse the keystrokes and predicate before calling `KeyBinding::new`.
        // It panics on malformed input, but the script needs an error naming
        // the binding.
        for source in keystroke.split_whitespace() {
            gpui::Keystroke::parse(source).map_err(|error| {
                Exception::throw_type(
                    &ctx,
                    &format!("binding {index} has an unparsable keystroke `{source}`: {error:?}"),
                )
            })?;
        }
        if keystroke.split_whitespace().next().is_none() {
            return Err(Exception::throw_type(
                &ctx,
                &format!("binding {index} has an empty `keystroke`"),
            ));
        }
        if let Some(context) = context.as_deref() {
            gpui::KeyBindingContextPredicate::parse(context).map_err(|error| {
                Exception::throw_type(
                    &ctx,
                    &format!("binding {index} has an unparsable `context` `{context}`: {error}"),
                )
            })?;
        }
        parsed.push((keystroke, action, context));
    }

    let installed = parsed.len() as u32;
    scope::with_current(|_, app| {
        app.bind_keys(parsed.into_iter().map(|(keystroke, action, context)| {
            gpui::KeyBinding::new(&keystroke, ShellAction::new(action), context.as_deref())
        }));
    })
    .ok_or_else(|| {
        Exception::throw_type(
            &ctx,
            "cx.bind_keys() needs a live host call; call it from init(), an event \
             handler or a task",
        )
    })?;
    Ok(installed)
}

/// Returns the viewport dimensions. Use named functions for measurements that
/// return objects so the input `Ctx` and returned `Object` share a lifetime. A
/// closure would infer two independent lifetimes.
fn viewport_size<'js>(ctx: Ctx<'js>) -> JsResult<Object<'js>> {
    let size = read(&ctx, "window.viewport_size()", |window| {
        window.viewport_size()
    })?;
    let object = Object::new(ctx)?;
    object.set("width", f32::from(size.width))?;
    object.set("height", f32::from(size.height))?;
    Ok(object)
}

fn bounds<'js>(ctx: Ctx<'js>) -> JsResult<Object<'js>> {
    let bounds = read(&ctx, "window.bounds()", |window| window.bounds())?;
    let object = Object::new(ctx)?;
    object.set("x", f32::from(bounds.origin.x))?;
    object.set("y", f32::from(bounds.origin.y))?;
    object.set("width", f32::from(bounds.size.width))?;
    object.set("height", f32::from(bounds.size.height))?;
    Ok(object)
}

fn mouse_position<'js>(ctx: Ctx<'js>) -> JsResult<Object<'js>> {
    let position = read(&ctx, "window.mouse_position()", |window| {
        window.mouse_position()
    })?;
    let object = Object::new(ctx)?;
    object.set("x", f32::from(position.x))?;
    object.set("y", f32::from(position.y))?;
    Ok(object)
}

/// Maps four platform appearances to `light` and `dark`. Vibrancy affects how
/// the platform paints behind the window. Test this mapping directly because
/// the test window always reports `Light`.
fn appearance_name(appearance: WindowAppearance) -> &'static str {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => "dark",
        WindowAppearance::Light | WindowAppearance::VibrantLight => "light",
    }
}

/// A measurement, legal from any host call including `render`.
fn read<R>(ctx: &Ctx<'_>, api: &str, body: impl FnOnce(&Window) -> R) -> JsResult<R> {
    scope::with_current(|window, _| body(window)).ok_or_else(|| {
        Exception::throw_type(
            ctx,
            &format!(
                "{api} needs a live host call; call it from render(), init(), \
                 an event handler or a task"
            ),
        )
    })
}

/// A change to the window, refused during a render pass.
fn write(ctx: &Ctx<'_>, api: &str, body: impl FnOnce(&mut Window, &mut gpui::App)) -> JsResult<()> {
    let phase = scope::current_phase();
    if !phase.is_some_and(ScopePhase::allows_notify) {
        return Err(Exception::throw_type(
            ctx,
            &format!(
                "{api} is not allowed during the `{}` phase; the window may only be \
                 changed while handling an event or a task",
                phase.map(ScopePhase::as_str).unwrap_or("none")
            ),
        ));
    }

    scope::with_current(|window, app| body(window, app)).ok_or_else(|| {
        Exception::throw_type(
            ctx,
            &format!("{api} needs a live host call; call it from an event handler or a task"),
        )
    })
}

#[cfg(test)]
mod tests {
    use gpui::WindowAppearance;

    /// Every appearance reduces, and the vibrant pair reduces the same way as
    /// the plain pair.
    #[test]
    fn every_platform_appearance_reduces_to_light_or_dark() {
        assert_eq!(super::appearance_name(WindowAppearance::Light), "light");
        assert_eq!(
            super::appearance_name(WindowAppearance::VibrantLight),
            "light",
            "vibrancy is about what the platform paints behind the window, not about \
             what the script draws on"
        );
        assert_eq!(super::appearance_name(WindowAppearance::Dark), "dark");
        assert_eq!(
            super::appearance_name(WindowAppearance::VibrantDark),
            "dark"
        );
    }
}
