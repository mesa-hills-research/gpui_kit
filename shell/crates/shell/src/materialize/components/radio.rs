//! `Radio` represents one controlled option. The script sets `checked` on each
//! render. Base omits the click handler for checked or disabled radios.
//! `on_change` fires only for a newly selected option and always receives
//! `true`. The script must clear the selection itself.
//!
//! `set_position` lets a screen reader announce a position like “option 2 of
//! 5”. Omitting it removes that announcement without changing the appearance.

use std::rc::Rc;

use gpui::{AnyElement, SharedString, StyleRefinement};
use gpui_base::Radio;

use crate::{
    engine::ShellRuntime,
    materialize::{
        Behavior, Children, StateStyles, dispatch_change, finish, tracked_focus, warn_ignored_key,
        warn_unhonoured_a11y, with_active_and_focus, with_hover, with_input_handlers,
    },
};

/// Builds the option and connects `on_change` to the script.
pub(in crate::materialize) fn radio(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "Radio");
    // `Radio::render` announces `Role::RadioButton` and mirrors `checked` into
    // `aria_selected`, so those two would be overwritten rather than honoured.
    warn_unhonoured_a11y(
        &behavior,
        "Radio",
        &["track_focus", "tab_index", "tab_stop"],
    );
    let mut radio = Radio::new(SharedString::from(id))
        .checked(behavior.checked)
        .disabled(behavior.disabled);

    if let Some(focus) = tracked_focus(runtime, &behavior, "Radio") {
        radio = radio.track_focus(&focus);
    }
    if let Some(index) = behavior.tab_index {
        radio = radio.tab_index(index);
    }
    if let Some(stop) = behavior.tab_stop {
        radio = radio.tab_stop(stop);
    }

    if let Some(label) = behavior.accessibility_label.clone() {
        radio = radio.accessibility_label(label);
    }

    if let Some((position, size)) = behavior.position_in_set {
        radio = radio.set_position(position, size);
    }

    if let Some(callback) = behavior.on_change {
        let runtime = Rc::downgrade(runtime);
        radio = radio.on_change(move |checked, _, window, cx| {
            dispatch_change(&runtime, callback, checked, window, cx);
        });
    }

    let radio = with_hover(radio, &states);
    let radio = with_active_and_focus(radio, &states);
    let radio = with_input_handlers(radio, &behavior, runtime);
    finish(radio, refinement, children)
}
