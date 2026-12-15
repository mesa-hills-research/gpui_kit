//! The global `window` object controls dialogs, the sheet, and toasts. Scripts
//! supply the content. [`ShellRoot`] manages the stacking order, focus trap,
//! Escape key, and backdrop presses across all overlays in a window.
//!
//! A dialog belongs to the window rather than the view that opened it. Use
//! `cx.notify()` to refresh the view and `window.open_dialog()` to change what
//! the window displays. `window` uses the current host call instead of
//! retaining a generation token from an earlier one.
//!
//! # When an overlay can change
//!
//! Opening or closing an overlay mutates the window. During `Render` or
//! `Layout` the shell is reading it. Check the phase in [`crate::scope`]
//! before changing the window (design doc §16.2). Script calls in either phase
//! throw a `TypeError` naming the phase. [`ShellRoot`] logs and ignores
//! invalid calls from host code.
//!
//! # Script API
//!
//! Use `window` without an import:
//!
//! ```js
//!
//! import { v_flex } from "gpui-base";
//!
//! const depth = window.open_dialog(() => v_flex().child("Delete?"), {
//!   escape_dismissable: false,
//!   backdrop_dismissable: false,
//! });
//! window.close_dialog();       // Returns true if a dialog closed.
//! window.close_all_dialogs();  // Returns the number closed.
//! window.has_active_dialog();
//!
//! window.open_sheet(() => filters());          // Defaults to the right.
//! window.open_sheet_at("left", () => nav());
//! window.close_sheet();        // Returns true if the sheet closed.
//! window.has_active_sheet();
//!
//! window.push_toast({ title: "Saved", description: "3 files", level: "success",
//!                     timeout: 4000, id: "save" });
//! window.remove_toast("save");
//! window.clear_toasts();
//! ```
//!
//! # Dialog content
//!
//! `open_dialog` takes a function returning an element. Each element belongs
//! to the arena of the render pass that built it, but a dialog outlives the
//! call that opened it. The dialog calls the function again each time it
//! renders.
//!
//! A content function can capture another view's state. `open_dialog` returns
//! the stack depth rather than a view handle, so use `window.refresh()` when
//! that state changes. The root redraws and asks the script to rebuild the
//! overlay.

use std::time::Duration;

use gpui::{AnyView, App, AppContext as _, Context, Window};
use gpui_base::Placement;
use rquickjs::{
    Ctx, Exception, FromJs, Object, Persistent, Result as JsResult, Value,
    function::{Func, Opt},
};

use crate::{
    materialize::{ANCHOR_NAMES, anchor_from_name},
    root::{DialogOptions, FpsHudRequest, ShellRoot, ToastLevel, ToastRequest},
    scope::{self, ScopePhase},
    view::ScriptView,
};

use super::{ShellRuntime, ViewObject};

/// Script API names for error messages.
const OPEN_DIALOG: &str = "window.open_dialog(content, options)";
const CLOSE_DIALOG: &str = "window.close_dialog()";
const CLOSE_ALL_DIALOGS: &str = "window.close_all_dialogs()";
const OPEN_SHEET: &str = "window.open_sheet(content)";
const OPEN_SHEET_AT: &str = "window.open_sheet_at(placement, content)";
const CLOSE_SHEET: &str = "window.close_sheet()";
const PUSH_TOAST: &str = "window.push_toast(options)";
const REMOVE_TOAST: &str = "window.remove_toast(id)";
const CLEAR_TOASTS: &str = "window.clear_toasts()";
const SHOW_FPS_MONITOR: &str = "show_fps_monitor(options)";
const HIDE_FPS_MONITOR: &str = "hide_fps_monitor()";
const FPS_MONITOR_VISIBLE: &str = "fps_monitor_visible()";

/// Installs the functions behind `window`. The prelude wraps the script's
/// content function in a `{ render }` view instance before passing it here.
///
/// Use the context from the target object for `Object::set`. The `Ctx` and
/// `Object` lifetimes are invariant. The separate context argument keeps the
/// signature consistent with other installers.
pub fn install(_ctx: &Ctx<'_>, globals: &Object<'_>) -> JsResult<()> {
    // Return the new stack depth so a script can close dialogs back to a known
    // level. The root closes dialogs by position, not by handle.
    globals.set(
        "__open_dialog",
        Func::from(
            |ctx: Ctx<'_>, content: ViewInstance, options: Opt<DialogRequest>| -> JsResult<u32> {
                guard(&ctx, OPEN_DIALOG)?;
                let options = options.0.unwrap_or_default().options;

                with_root(&ctx, OPEN_DIALOG, |root, window, cx| {
                    let view = mount(&ctx, content.0, cx)?;
                    root.open_dialog_with(view, options, window, cx);
                    Ok(root.dialog_count() as u32)
                })
            },
        ),
    )?;

    globals.set(
        "__close_dialog",
        Func::from(|ctx: Ctx<'_>| -> JsResult<bool> {
            guard(&ctx, CLOSE_DIALOG)?;
            with_root(&ctx, CLOSE_DIALOG, |root, window, cx| {
                Ok(root.close_dialog(window, cx))
            })
        }),
    )?;

    globals.set(
        "__close_all_dialogs",
        Func::from(|ctx: Ctx<'_>| -> JsResult<u32> {
            guard(&ctx, CLOSE_ALL_DIALOGS)?;
            with_root(&ctx, CLOSE_ALL_DIALOGS, |root, window, cx| {
                // Read the count first because `close_all_dialogs` doesn't
                // return it.
                let closed = root.dialog_count() as u32;
                root.close_all_dialogs(window, cx);
                Ok(closed)
            })
        }),
    )?;

    // A view can query the dialog stack during `render` because the query
    // doesn't change the window.
    globals.set(
        "__has_active_dialog",
        Func::from(|ctx: Ctx<'_>| -> JsResult<bool> {
            with_root(&ctx, "window.has_active_dialog()", |root, _, _| {
                Ok(root.dialog_count() > 0)
            })
        }),
    )?;

    globals.set(
        "__open_sheet",
        Func::from(
            |ctx: Ctx<'_>, placement: Opt<String>, content: ViewInstance| -> JsResult<()> {
                let api = if placement.0.is_some() {
                    OPEN_SHEET_AT
                } else {
                    OPEN_SHEET
                };
                guard(&ctx, api)?;
                let placement = match placement.0 {
                    Some(name) => parse_placement(&ctx, &name)?,
                    None => Placement::Right,
                };

                with_root(&ctx, api, |root, window, cx| {
                    let view = mount(&ctx, content.0, cx)?;
                    root.open_sheet(placement, view, window, cx);
                    Ok(())
                })
            },
        ),
    )?;

    globals.set(
        "__close_sheet",
        Func::from(|ctx: Ctx<'_>| -> JsResult<bool> {
            guard(&ctx, CLOSE_SHEET)?;
            with_root(&ctx, CLOSE_SHEET, |root, window, cx| {
                Ok(root.close_sheet(window, cx))
            })
        }),
    )?;

    globals.set(
        "__has_active_sheet",
        Func::from(|ctx: Ctx<'_>| -> JsResult<bool> {
            with_root(&ctx, "window.has_active_sheet()", |root, _, _| {
                Ok(root.sheet().is_some())
            })
        }),
    )?;

    // A toast needs only an options object. It has no script view to render.
    globals.set(
        "__push_toast",
        Func::from(|ctx: Ctx<'_>, toast: ToastArgument| -> JsResult<()> {
            guard(&ctx, PUSH_TOAST)?;
            with_root(&ctx, PUSH_TOAST, |root, window, cx| {
                root.push_toast(toast.0, window, cx);
                Ok(())
            })
        }),
    )?;

    globals.set(
        "__remove_toast",
        Func::from(|ctx: Ctx<'_>, id: String| -> JsResult<bool> {
            guard(&ctx, REMOVE_TOAST)?;
            with_root(&ctx, REMOVE_TOAST, |root, _, cx| {
                Ok(root.remove_toast(id, cx))
            })
        }),
    )?;

    globals.set(
        "__clear_toasts",
        Func::from(|ctx: Ctx<'_>| -> JsResult<()> {
            guard(&ctx, CLEAR_TOASTS)?;
            with_root(&ctx, CLEAR_TOASTS, |root, _, cx| {
                root.clear_toasts(cx);
                Ok(())
            })
        }),
    )?;

    // The script controls visibility and placement. The root draws the FPS
    // display above other layers and keeps its history while hidden.
    globals.set(
        "__show_fps_monitor",
        Func::from(
            |ctx: Ctx<'_>, options: Opt<FpsHudArgument>| -> JsResult<()> {
                guard(&ctx, SHOW_FPS_MONITOR)?;
                let request = options.0.map(|argument| argument.0).unwrap_or_default();
                with_root(&ctx, SHOW_FPS_MONITOR, |root, _, cx| {
                    root.show_fps_monitor(request, cx);
                    Ok(())
                })
            },
        ),
    )?;

    globals.set(
        "__hide_fps_monitor",
        Func::from(|ctx: Ctx<'_>| -> JsResult<bool> {
            guard(&ctx, HIDE_FPS_MONITOR)?;
            with_root(&ctx, HIDE_FPS_MONITOR, |root, _, cx| {
                Ok(root.hide_fps_monitor(cx))
            })
        }),
    )?;

    globals.set(
        "__fps_monitor_visible",
        Func::from(|ctx: Ctx<'_>| -> JsResult<bool> {
            with_root(&ctx, FPS_MONITOR_VISIBLE, |root, _, _| {
                Ok(root.fps_monitor_visible())
            })
        }),
    )
}

/// Allows overlay changes only in events and tasks. Without a live host call
/// there is no window, so report the phase as `none`.
fn guard(ctx: &Ctx<'_>, api: &str) -> JsResult<()> {
    let phase = scope::current_phase();
    if phase.is_some_and(ScopePhase::allows_notify) {
        return Ok(());
    }

    Err(Exception::throw_type(
        ctx,
        &format!(
            "{api} is not allowed during the `{}` phase; overlays may only be opened or \
             closed while handling an event or a task",
            phase.map(ScopePhase::as_str).unwrap_or("none")
        ),
    ))
}

/// Runs `body` with the overlay host for the current window. Distinguish a
/// script call outside a host scope from a host that opened the window without
/// a [`ShellRoot`].
fn with_root<R>(
    ctx: &Ctx<'_>,
    api: &str,
    body: impl FnOnce(&mut ShellRoot, &mut Window, &mut Context<ShellRoot>) -> JsResult<R>,
) -> JsResult<R> {
    let Some(reached) = scope::with_current(|window, app| ShellRoot::update(window, app, body))
    else {
        return Err(Exception::throw_type(
            ctx,
            &format!(
                "{api} needs a live host call; call it from init(), an event handler or a task"
            ),
        ));
    };

    reached.unwrap_or_else(|| {
        Err(Exception::throw_type(
            ctx,
            &format!(
                "{api} needs a ShellRoot as the window's first view; this window was \
                 opened with another view"
            ),
        ))
    })
}

/// Wraps a freshly constructed script instance as a view the root can mount.
fn mount(ctx: &Ctx<'_>, object: ViewObject, cx: &mut App) -> JsResult<AnyView> {
    let Some(runtime) = scope::current_runtime().or_else(|| ShellRuntime::global(cx)) else {
        return Err(Exception::throw_type(
            ctx,
            "the shell runtime is not installed on this application",
        ));
    };
    let policy = scope::policy();
    Ok(cx
        .new(|_| ScriptView::with_policy(runtime, object, policy))
        .into())
}

/// A view instance retained during argument conversion. A closure infers
/// independent lifetimes for `Ctx` and `Value`. Convert in [`FromJs`] while
/// both share a lifetime.
struct ViewInstance(ViewObject);

impl<'js> FromJs<'js> for ViewInstance {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        // The prelude wraps the script's function in a view object. Report a
        // missing wrapper before trying to call `render`.
        let Some(object) = value.into_object() else {
            return Err(Exception::throw_type(
                ctx,
                "expected a function returning an element; open_dialog and open_sheet take \
                 a function, not an element and not a view class",
            ));
        };
        Ok(Self(ViewObject::unscoped(Persistent::save(ctx, object))))
    }
}

/// The `escape_dismissable` and `backdrop_dismissable` options. A dialog takes
/// its initial state from the content closure rather than a `props` option.
#[derive(Default)]
struct DialogRequest {
    options: DialogOptions,
}

const DIALOG_KEYS: &[&str] = &["escape_dismissable", "backdrop_dismissable"];

impl<'js> FromJs<'js> for DialogRequest {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        let Some(object) = options_object(ctx, &value, OPEN_DIALOG)? else {
            return Ok(Self::default());
        };
        reject_unknown_keys(ctx, object, DIALOG_KEYS, OPEN_DIALOG)?;

        let mut options = DialogOptions::default();
        if let Some(dismissable) = object.get::<_, Option<bool>>("escape_dismissable")? {
            options = options.escape_dismissable(dismissable);
        }
        if let Some(dismissable) = object.get::<_, Option<bool>>("backdrop_dismissable")? {
            options = options.backdrop_dismissable(dismissable);
        }

        Ok(Self { options })
    }
}

/// Optional `anchor` and `frame_budget` settings. `undefined` and `null` both
/// select the default HUD.
struct FpsHudArgument(FpsHudRequest);

const FPS_HUD_KEYS: &[&str] = &["anchor", "frame_budget"];

impl<'js> FromJs<'js> for FpsHudArgument {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        if value.is_undefined() || value.is_null() {
            return Ok(Self(FpsHudRequest::default()));
        }
        let Some(object) = value.as_object() else {
            return Err(Exception::throw_type(
                ctx,
                &format!(
                    "{SHOW_FPS_MONITOR} expects an object, such as {{ anchor: \"bottom_left\" }}"
                ),
            ));
        };
        reject_unknown_keys(ctx, object, FPS_HUD_KEYS, SHOW_FPS_MONITOR)?;

        let mut request = FpsHudRequest::default();
        if let Some(anchor) = object.get::<_, Option<String>>("anchor")? {
            request.anchor = anchor_from_name(&anchor).ok_or_else(|| {
                Exception::throw_type(
                    ctx,
                    &format!(
                        "{SHOW_FPS_MONITOR}: unknown anchor `{anchor}`; expected one of {}",
                        ANCHOR_NAMES.join(", ")
                    ),
                )
            })?;
        }
        if let Some(millis) = object.get::<_, Option<f64>>("frame_budget")? {
            if !(millis.is_finite() && millis > 0.) {
                return Err(Exception::throw_type(
                    ctx,
                    &format!(
                        "{SHOW_FPS_MONITOR}: frame_budget must be a positive number of milliseconds"
                    ),
                ));
            }
            request.frame_budget = Some(std::time::Duration::from_secs_f64(millis / 1000.));
        }
        Ok(Self(request))
    }
}

/// `{ title, description, level, timeout, id }`.
struct ToastArgument(ToastRequest);

const TOAST_KEYS: &[&str] = &["title", "description", "level", "timeout", "id"];

impl<'js> FromJs<'js> for ToastArgument {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        let Some(object) = value.as_object() else {
            return Err(Exception::throw_type(
                ctx,
                &format!("{PUSH_TOAST} expects an object, such as {{ title: \"Saved\" }}"),
            ));
        };
        reject_unknown_keys(ctx, object, TOAST_KEYS, PUSH_TOAST)?;

        let Some(title) = object.get::<_, Option<String>>("title")? else {
            return Err(Exception::throw_type(
                ctx,
                &format!("{PUSH_TOAST} requires a `title`; it is the sentence the user reads"),
            ));
        };

        let mut toast = ToastRequest::new(title);
        if let Some(description) = object.get::<_, Option<String>>("description")? {
            toast = toast.with_description(description);
        }
        if let Some(level) = object.get::<_, Option<String>>("level")? {
            toast = toast.with_level(parse_level(ctx, &level)?);
        }
        if let Some(id) = object.get::<_, Option<String>>("id")? {
            toast = toast.with_id(id);
        }

        // An omitted `timeout` keeps the default. Explicit `null` keeps the
        // toast visible until dismissal.
        let timeout: Value = object.get("timeout")?;
        if !timeout.is_undefined() {
            toast = toast.with_timeout(parse_timeout(ctx, &timeout)?);
        }

        Ok(Self(toast))
    }
}

/// Parses a trailing options object. Use defaults for an omitted argument,
/// `null`, or `undefined`. Reject any other non-object.
fn options_object<'a, 'js>(
    ctx: &Ctx<'js>,
    value: &'a Value<'js>,
    api: &str,
) -> JsResult<Option<&'a Object<'js>>> {
    if value.is_undefined() || value.is_null() {
        return Ok(None);
    }
    match value.as_object() {
        Some(object) => Ok(Some(object)),
        None => Err(Exception::throw_type(
            ctx,
            &format!("{api} expects an options object"),
        )),
    }
}

/// The supported sheet placements. Use the same list in errors for unknown
/// placements.
const SHEET_PLACEMENTS: [Placement; 4] = [
    Placement::Left,
    Placement::Right,
    Placement::Top,
    Placement::Bottom,
];

const TOAST_LEVELS: [ToastLevel; 4] = [
    ToastLevel::Info,
    ToastLevel::Success,
    ToastLevel::Warning,
    ToastLevel::Error,
];

fn parse_placement(ctx: &Ctx<'_>, name: &str) -> JsResult<Placement> {
    let placement = match name {
        "left" => Some(Placement::Left),
        "right" => Some(Placement::Right),
        "top" => Some(Placement::Top),
        "bottom" => Some(Placement::Bottom),
        _ => None,
    };
    placement.ok_or_else(|| {
        Exception::throw_type(
            ctx,
            &format!(
                "unknown sheet placement `{name}`; expected {}",
                listed_by(&SHEET_PLACEMENTS, placement_name)
            ),
        )
    })
}

fn placement_name(placement: Placement) -> &'static str {
    match placement {
        Placement::Left => "left",
        Placement::Right => "right",
        Placement::Top => "top",
        Placement::Bottom => "bottom",
    }
}

fn parse_level(ctx: &Ctx<'_>, name: &str) -> JsResult<ToastLevel> {
    ToastLevel::from_name(name).ok_or_else(|| {
        Exception::throw_type(
            ctx,
            &format!(
                "unknown toast level `{name}`; expected {}",
                listed_by(&TOAST_LEVELS, ToastLevel::as_str)
            ),
        )
    })
}
/// Rejects unknown option names and lists the valid ones so a typo cannot
/// silently disable a setting.
fn reject_unknown_keys(
    ctx: &Ctx<'_>,
    object: &Object<'_>,
    known: &[&str],
    api: &str,
) -> JsResult<()> {
    for key in object.keys::<String>() {
        let key = key?;
        if !known.contains(&key.as_str()) {
            return Err(Exception::throw_type(
                ctx,
                &format!(
                    "unknown option `{key}` for {api}; expected {}",
                    listed(known)
                ),
            ));
        }
    }
    Ok(())
}

/// Parses a timeout in milliseconds. `null` keeps the toast open.
fn parse_timeout(ctx: &Ctx<'_>, value: &Value<'_>) -> JsResult<Option<Duration>> {
    if value.is_null() {
        return Ok(None);
    }

    let refused = || {
        Exception::throw_type(
            ctx,
            &format!(
                "{PUSH_TOAST} expects `timeout` to be a number of milliseconds, or null to keep \
                 the toast until it is dismissed"
            ),
        )
    };

    let ms = value.as_number().ok_or_else(refused)?;
    if !ms.is_finite() || ms < 0. {
        return Err(refused());
    }
    Ok(Some(Duration::from_millis(ms as u64)))
}

fn listed(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

fn listed_by<T: Copy>(values: &[T], name: fn(T) -> &'static str) -> String {
    listed(&values.iter().map(|value| name(*value)).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::quickjs::context_object;
    use gpui::{Entity, IntoElement, Render, TestAppContext, VisualTestContext, div};
    use std::rc::Rc;

    struct Empty;

    impl Render for Empty {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn shell(
        cx: &mut TestAppContext,
    ) -> (Rc<ShellRuntime>, Entity<ShellRoot>, &mut VisualTestContext) {
        cx.update(crate::init);

        let runtime = cx.update(ShellRuntime::new).expect("runtime");
        // Keep the runtime alive through test teardown. GPUI controls when it
        // drops the views. Releasing their `Persistent` values after the
        // runtime would abort the process.
        std::mem::forget(runtime.clone());

        let (root, cx) = cx.add_window_view(|window, cx| {
            let content = cx.new(|_| Empty).into();
            ShellRoot::new(content, window, cx)
        });
        (runtime, root, cx)
    }

    /// Evaluates `source` with a fresh `cx` in the requested phase so overlay
    /// calls can check the current scope.
    fn eval<T>(
        runtime: &Rc<ShellRuntime>,
        cx: &mut VisualTestContext,
        phase: ScopePhase,
        source: &str,
    ) -> anyhow::Result<T>
    where
        T: for<'js> FromJs<'js> + 'static,
    {
        cx.update(|window, app| {
            let (_guard, generation) = scope::enter_runtime(runtime, window, app, phase, None);
            runtime.with_js(|ctx| {
                ctx.globals().set(
                    "cx",
                    context_object(
                        ctx,
                        crate::engine::quickjs::ContextBinding::Call(generation),
                    )?,
                )?;
                ctx.eval::<T, _>(source)
            })
        })
    }

    #[gpui::test]
    fn a_script_opens_a_dialog_on_the_root(cx: &mut TestAppContext) {
        let (runtime, root, cx) = shell(cx);

        let depth: u32 = eval(
            &runtime,
            cx,
            ScopePhase::Event,
            "window.open_dialog(() => __gpui.text('confirm'))",
        )
        .expect("open_dialog");

        assert_eq!(depth, 1);
        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 1);

        // Opening a second dialog leaves the first one underneath it. Closing
        // it should return `true`.
        let depth: u32 = eval(
            &runtime,
            cx,
            ScopePhase::Event,
            "window.open_dialog(() => __gpui.text('detail'), { escape_dismissable: false })",
        )
        .expect("open_dialog");
        assert_eq!(depth, 2);

        let closed: bool =
            eval(&runtime, cx, ScopePhase::Event, "window.close_dialog()").expect("close_dialog");
        assert!(closed);
        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 1);
    }

    #[gpui::test]
    fn an_isolated_runtime_owns_the_overlay_view_it_constructs(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let default = cx.update(ShellRuntime::new).expect("default runtime");
        let isolated = ShellRuntime::new_isolated().expect("isolated runtime");
        std::mem::forget(default);
        std::mem::forget(isolated.clone());

        let (root, cx) = cx.add_window_view(|window, cx| {
            let content = cx.new(|_| Empty).into();
            ShellRoot::new(content, window, cx)
        });
        eval::<u32>(
            &isolated,
            cx,
            ScopePhase::Event,
            "window.open_dialog(() => __gpui.text('isolated'))",
        )
        .expect("open dialog from isolated runtime");

        let mounted_runtime = root.read_with(cx, |root, cx| {
            let view = root
                .topmost_dialog()
                .expect("dialog")
                .clone()
                .downcast::<ScriptView>()
                .expect("script dialog");
            view.read(cx).runtime()
        });
        assert!(Rc::ptr_eq(&mounted_runtime, &isolated));
    }

    #[gpui::test]
    fn closing_a_dialog_reports_when_none_was_open(cx: &mut TestAppContext) {
        let (runtime, root, cx) = shell(cx);

        let closed: bool =
            eval(&runtime, cx, ScopePhase::Event, "window.close_dialog()").expect("close_dialog");

        assert!(!closed);
        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 0);
    }

    /// A dialog's content function can capture its initial state directly.
    #[gpui::test]
    fn the_content_function_closes_over_what_the_dialog_shows(cx: &mut TestAppContext) {
        let (runtime, _root, cx) = shell(cx);

        let name: String = eval(
            &runtime,
            cx,
            ScopePhase::Event,
            r#"
            const name = "notes.md";
            window.open_dialog(() => { globalThis.__seen = name; return __gpui.text(name); });
            globalThis.__seen ?? ""
            "#,
        )
        .expect("open_dialog");

        // Opening the dialog doesn't call the function. It builds the element
        // when the dialog draws.
        assert_eq!(name, "");
    }

    #[gpui::test]
    fn an_unknown_sheet_placement_names_the_valid_ones(cx: &mut TestAppContext) {
        let (runtime, root, cx) = shell(cx);

        let error = eval::<()>(
            &runtime,
            cx,
            ScopePhase::Event,
            r#"window.open_sheet_at("middle", () => __gpui.text("filters"))"#,
        )
        .expect_err("an unknown placement must be refused");

        let message = error.to_string();
        assert!(message.contains("middle"), "{message}");
        assert!(message.contains("left, right, top or bottom"), "{message}");
        assert!(root.read_with(cx, |root, _| root.sheet().is_none()));
    }

    #[gpui::test]
    fn an_unknown_toast_level_names_the_valid_ones(cx: &mut TestAppContext) {
        let (runtime, root, cx) = shell(cx);

        let error = eval::<()>(
            &runtime,
            cx,
            ScopePhase::Event,
            r#"window.push_toast({ title: "Gone", level: "fatal" })"#,
        )
        .expect_err("an unknown level must be refused");

        let message = error.to_string();
        assert!(message.contains("fatal"), "{message}");
        assert!(
            message.contains("info, success, warning or error"),
            "{message}"
        );
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 0);
    }

    #[gpui::test]
    fn a_toast_reaches_the_stack_and_can_be_dismissed_by_id(cx: &mut TestAppContext) {
        let (runtime, root, cx) = shell(cx);

        eval::<()>(
            &runtime,
            cx,
            ScopePhase::Event,
            r#"window.push_toast({ title: "Saved", description: "3 files",
                                       level: "success", timeout: 4000, id: "save" })"#,
        )
        .expect("toast");
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 1);

        let dismissed: bool = eval(
            &runtime,
            cx,
            ScopePhase::Event,
            r#"window.remove_toast("save")"#,
        )
        .expect("remove_toast");
        assert!(dismissed);
    }

    #[gpui::test]
    fn a_script_puts_the_performance_hud_on_the_root_and_takes_it_down(cx: &mut TestAppContext) {
        let (runtime, root, cx) = shell(cx);
        assert!(!root.read_with(cx, |root, _| root.fps_monitor_visible()));

        eval::<()>(
            &runtime,
            cx,
            ScopePhase::Event,
            r#"__show_fps_monitor({ anchor: "bottom_left", frame_budget: 8.33 })"#,
        )
        .expect("show");
        assert!(root.read_with(cx, |root, _| root.fps_monitor_visible()));
        let visible: bool =
            eval(&runtime, cx, ScopePhase::Event, "__fps_monitor_visible()").expect("visible");
        assert!(visible);

        // The root draws the HUD independently of the script's element tree.
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let hidden: bool =
            eval(&runtime, cx, ScopePhase::Event, "__hide_fps_monitor()").expect("hide");
        assert!(hidden);
        assert!(!root.read_with(cx, |root, _| root.fps_monitor_visible()));
        let hidden_again: bool =
            eval(&runtime, cx, ScopePhase::Event, "__hide_fps_monitor()").expect("hide again");
        assert!(!hidden_again, "nothing was up to take down");
    }

    #[gpui::test]
    fn an_unknown_hud_anchor_names_the_valid_ones(cx: &mut TestAppContext) {
        let (runtime, root, cx) = shell(cx);

        let error = eval::<()>(
            &runtime,
            cx,
            ScopePhase::Event,
            r#"__show_fps_monitor({ anchor: "middle" })"#,
        )
        .expect_err("an unknown anchor must be refused");
        let message = error.to_string();
        assert!(
            message.contains("middle") && message.contains("bottom_left"),
            "{message}"
        );
        assert!(!root.read_with(cx, |root, _| root.fps_monitor_visible()));
    }

    /// Opening an overlay would change the window while the render pass is
    /// reading it. Reject the call immediately and name the phase in the
    /// error.
    #[gpui::test]
    fn overlays_are_refused_during_a_render(cx: &mut TestAppContext) {
        let (runtime, root, cx) = shell(cx);

        let error = eval::<u32>(
            &runtime,
            cx,
            ScopePhase::Render,
            "window.open_dialog(() => __gpui.text('confirm'))",
        )
        .expect_err("a render pass must not open a dialog");

        let message = error.to_string();
        assert!(message.contains("`render` phase"), "{message}");
        assert!(message.contains("event"), "{message}");
        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 0);
    }

    /// Report the misspelled option and suggest the correct name.
    #[gpui::test]
    fn a_misspelled_option_is_refused(cx: &mut TestAppContext) {
        let (runtime, _root, cx) = shell(cx);

        let error = eval::<u32>(
            &runtime,
            cx,
            ScopePhase::Event,
            "window.open_dialog(() => __gpui.text('x'), { escapeDismissable: false })",
        )
        .expect_err("an unknown option must be refused");

        let message = error.to_string();
        assert!(message.contains("escapeDismissable"), "{message}");
        assert!(message.contains("escape_dismissable"), "{message}");
    }
}
