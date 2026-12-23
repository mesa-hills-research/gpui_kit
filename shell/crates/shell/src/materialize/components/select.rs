//! `Select`, `Combobox`, and `DatePicker` provide the combobox role and
//! announce the controlled `open` state. The script owns the value, options,
//! and date. It builds the trigger and content as ordinary children. Use a
//! [`Popup`](super::popover::popup) to float the content above the layout.
//!
//! # Keyboard navigation
//!
//! Base opens `Select` and `Combobox` on Up, Down, or Enter. It can transfer
//! focus from the trigger to `content_focus_handle` and propagate arrow key
//! events to the content. It returns focus to the trigger on dismissal.
//!
//! The shell supports pointer interaction and keyboard opening and dismissal.
//! As described in `sitka-gpui.d.ts`, a script must supply keyboard navigation
//! within the open list. Use `on_key_down` on the content or bind Up and Down
//! to actions under its `key_context` (§10.5 and §10.6). A script can use
//! `handle.is_focused()` to draw a highlight.
//!
//! `DatePicker` handles Confirm and Cancel but sets no key context for the
//! scoped bindings. The component crate provides its own context and bindings.
//! The shell does not, so the default keys do not invoke `on_open_change`.
//! Open the picker on a trigger press. The trigger remains in the Tab order.
//!
//! # Active option
//!
//! GPUI marks the option itself as active. Call `aria_active_descendant()` on
//! the highlighted option. The root cannot do this because it never sees the
//! options.

use std::rc::Rc;

use gpui::{
    AnyElement, App, FocusHandle, IntoElement, ParentElement, SharedString, StyleRefinement,
    Styled, Window, div, prelude::FluentBuilder as _,
};
use gpui_base::{Combobox, DatePicker, Select};

use crate::{
    engine::ShellRuntime,
    entities::EntityHandle,
    materialize::{
        Behavior, Children, StateStyles, content_focus, dispatch_change, dispatch_signal, finish,
        tracked_focus, warn_ignored_key, warn_unhonoured_a11y, warn_unsupported,
        with_active_and_focus, with_hover,
    },
};

/// The builders shared by `Select` and `Combobox`. Base forwards the
/// `Combobox` fields to a `Select` with a different key context. Keep the
/// builder chain in one place.
trait ComboboxRoot: Sized {
    fn open(self, open: bool) -> Self;
    fn disabled(self, disabled: bool) -> Self;
    fn focus_handle(self, focus_handle: &FocusHandle) -> Self;
    fn content_focus_handle(self, focus_handle: &FocusHandle) -> Self;
    fn on_open_change(self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self;
    fn on_confirm(self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self;
    fn on_dismiss(self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self;
}

/// Forwards the shared methods to the inherent builders on each root.
macro_rules! combobox_root {
    ($root:ty) => {
        impl ComboboxRoot for $root {
            fn open(self, open: bool) -> Self {
                <$root>::open(self, open)
            }
            fn disabled(self, disabled: bool) -> Self {
                <$root>::disabled(self, disabled)
            }
            fn focus_handle(self, focus_handle: &FocusHandle) -> Self {
                <$root>::focus_handle(self, focus_handle)
            }
            fn content_focus_handle(self, focus_handle: &FocusHandle) -> Self {
                <$root>::content_focus_handle(self, focus_handle)
            }
            fn on_open_change(
                self,
                handler: impl Fn(bool, &mut Window, &mut App) + 'static,
            ) -> Self {
                <$root>::on_open_change(self, handler)
            }
            fn on_confirm(self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
                <$root>::on_confirm(self, handler)
            }
            fn on_dismiss(self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
                <$root>::on_dismiss(self, handler)
            }
        }
    };
}

combobox_root!(Select);
combobox_root!(Combobox);

/// Builds the `Select` root. Unlike `Combobox`, it accepts an accessible name.
pub(in crate::materialize) fn select(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    let root = Select::new(SharedString::from(id))
        .when_some(behavior.accessibility_label.clone(), |root, label| {
            root.accessibility_label(label)
        });
    combobox_root(
        runtime, root, "Select", true, refinement, behavior, states, children,
    )
}

/// Builds a `Select` with the combobox key context.
pub(in crate::materialize) fn combobox(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    combobox_root(
        runtime,
        Combobox::new(SharedString::from(id)),
        "Combobox",
        false,
        refinement,
        behavior,
        states,
        children,
    )
}

/// Applies the styles and behavior shared by `Select` and `Combobox`.
#[allow(clippy::too_many_arguments)]
fn combobox_root<R>(
    runtime: &Rc<ShellRuntime>,
    root: R,
    component: &'static str,
    names_itself: bool,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement
where
    R: ComboboxRoot + Styled + ParentElement + IntoElement + 'static,
{
    warn_ignored_key(&behavior, component);
    // The root supplies the combobox role and expanded state. It includes the
    // trigger in tab order. Map `track_focus` to Base's `focus_handle(...)`
    // and allow the content its own handle.
    warn_unhonoured_a11y(
        &behavior,
        component,
        &["track_focus", "content_focus_handle"],
    );
    warn_unsupported(
        component,
        &[
            (
                "accessibility_label",
                !names_itself && behavior.accessibility_label.is_some(),
            ),
            ("default_open", behavior.default_open),
            ("overlay_closable", behavior.overlay_closable.is_some()),
            ("anchor", behavior.anchor.is_some()),
            ("mouse_button", behavior.mouse_button.is_some()),
            ("open_delay", behavior.open_delay.is_some()),
            ("close_delay", behavior.close_delay.is_some()),
        ],
    );
    // The root renders a plain `div`. It accepts styling but has no
    // interactivity for hover or pressed styles.
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a {component} are ignored; put them on the element you drew as its \
             trigger"
        );
    }

    let trigger = tracked_focus(runtime, &behavior, component);
    let content = content_focus(runtime, &behavior, component);
    if trigger.is_none() {
        tracing::warn!(
            "a {component} with no `track_focus` handle never takes the keyboard, so Escape, \
             Enter and the arrow keys reach nothing. Give it a FocusHandle and put the same \
             handle on the element you drew as its trigger"
        );
    }

    // The script controls the open state. Without a value, the root starts
    // closed.
    let root = root
        .open(behavior.open.unwrap_or(false))
        .disabled(behavior.disabled)
        .when_some(trigger, |root, trigger| root.focus_handle(&trigger))
        .when_some(content, |root, content| root.content_focus_handle(&content))
        .when_some(behavior.on_open_change, |root, callback| {
            let runtime = Rc::downgrade(runtime);
            root.on_open_change(move |open, window, cx| {
                dispatch_change(&runtime, callback, open, window, cx);
            })
        })
        .when_some(behavior.on_confirm, |root, callback| {
            let runtime = Rc::downgrade(runtime);
            root.on_confirm(move |window, cx| {
                dispatch_signal(&runtime, callback, window, cx);
            })
        })
        .when_some(behavior.on_dismiss, |root, callback| {
            let runtime = Rc::downgrade(runtime);
            root.on_dismiss(move |window, cx| {
                dispatch_signal(&runtime, callback, window, cx);
            })
        });

    finish(root, refinement, children)
}

/// Builds the date picker with its trigger focus handle. `DatePicker::new`
/// requires the handle because the keyboard needs a focus target. There is no
/// `track_focus` builder to set it later.
pub(in crate::materialize) fn date_picker(
    runtime: &Rc<ShellRuntime>,
    id: String,
    focus: EntityHandle,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "DatePicker");
    // The picker sets its own combobox role and tracks the constructor's
    // handle during rendering. It would overwrite any settings applied here.
    warn_unhonoured_a11y(&behavior, "DatePicker", &[]);
    warn_unsupported(
        "DatePicker",
        &[
            (
                "accessibility_label",
                behavior.accessibility_label.is_some(),
            ),
            ("on_confirm", behavior.on_confirm.is_some()),
            ("on_dismiss", behavior.on_dismiss.is_some()),
            ("default_open", behavior.default_open),
            ("overlay_closable", behavior.overlay_closable.is_some()),
            ("anchor", behavior.anchor.is_some()),
            ("mouse_button", behavior.mouse_button.is_some()),
        ],
    );

    let Some(focus) = runtime.entities().focus(focus) else {
        tracing::error!(
            "the focus handle given to DatePicker.new(\"{id}\", handle) has been released, so \
             there is no trigger left for the keyboard to reach and the picker is not rendered"
        );
        return div().into_any_element();
    };

    let picker = DatePicker::new(SharedString::from(id), &focus)
        .open(behavior.open.unwrap_or(false))
        .disabled(behavior.disabled);
    // Unlike the other two roots this one is a `Stateful<Div>` underneath and
    // implements both interactive traits, so the state styles land.
    let picker = with_hover(picker, &states);
    let picker = with_active_and_focus(picker, &states).when_some(
        behavior.on_open_change,
        |picker, callback| {
            let runtime = Rc::downgrade(runtime);
            picker.on_open_change(move |open, window, cx| {
                dispatch_change(&runtime, callback, open, window, cx);
            })
        },
    );

    finish(picker, refinement, children)
}
