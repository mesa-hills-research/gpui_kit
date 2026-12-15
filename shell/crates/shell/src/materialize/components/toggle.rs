//! The script sets `pressed(...)` and receives the next value through
//! `on_change(...)`. A screen reader announces a button in a toggled state
//! rather than a checkbox. The button is invisible without styling. Use
//! `.when(pressed, el => …)` to style the pressed state.

use std::rc::Rc;

use gpui::{AnyElement, SharedString, StyleRefinement};
use gpui_base::Toggle;

use crate::{
    engine::ShellRuntime,
    materialize::{
        Behavior, Children, StateStyles, dispatch_change, finish, tracked_focus, warn_ignored_key,
        warn_unhonoured_a11y, with_active_and_focus, with_hover, with_input_handlers,
    },
};

/// Builds a toggle button with the state supplied by the script.
pub(in crate::materialize) fn toggle(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "Toggle");
    // `Toggle::render` supplies `Role::Button`. Screen readers get the pressed
    // state from `pressed` rather than `aria_selected`.
    warn_unhonoured_a11y(
        &behavior,
        "Toggle",
        &["track_focus", "tab_index", "tab_stop"],
    );
    let mut toggle = Toggle::new(SharedString::from(id))
        .pressed(behavior.pressed)
        .disabled(behavior.disabled);

    if let Some(focus) = tracked_focus(runtime, &behavior, "Toggle") {
        toggle = toggle.track_focus(&focus);
    }
    if let Some(index) = behavior.tab_index {
        toggle = toggle.tab_index(index);
    }
    if let Some(stop) = behavior.tab_stop {
        toggle = toggle.tab_stop(stop);
    }

    if let Some(label) = behavior.accessibility_label.clone() {
        toggle = toggle.accessibility_label(label);
    }

    if let Some(callback) = behavior.on_change {
        let runtime = Rc::downgrade(runtime);
        toggle = toggle.on_change(move |pressed, _, window, cx| {
            dispatch_change(&runtime, callback, pressed, window, cx);
        });
    }

    let toggle = with_hover(toggle, &states);
    let toggle = with_active_and_focus(toggle, &states);
    let toggle = with_input_handlers(toggle, &behavior, runtime);
    finish(toggle, refinement, children)
}
