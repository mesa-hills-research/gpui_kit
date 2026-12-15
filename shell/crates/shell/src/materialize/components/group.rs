//! `RadioGroup` and `ToggleGroup` group controls for accessibility. The script
//! tracks the selection, sets `checked(...)` on each radio or `pressed(...)`
//! on each toggle, and handles changes on the children.
//!
//! `axis` sets the orientation a screen reader announces. By default a radio
//! group is vertical and a toggle group is horizontal. Set layout separately
//! with `.flex().flex_row()` or `.flex().flex_col()`. Without layout styles
//! the group remains a block. A toolbar can wrap across rows while still
//! announcing a horizontal orientation.

use gpui::{AnyElement, SharedString, StyleRefinement};
use gpui_base::{RadioGroup, ToggleGroup};

use crate::materialize::{
    Behavior, Children, StateStyles, finish, warn_ignored_key, warn_unhonoured_a11y,
    with_active_and_focus, with_hover,
};

/// Builds a radio group with the id from `new(id)`. Ignores `id()`.
pub(in crate::materialize) fn radio_group(
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "RadioGroup");
    warn_unhonoured_a11y(&behavior, "RadioGroup", &[]);
    let mut group = RadioGroup::new(SharedString::from(id));
    if let Some(axis) = behavior.axis {
        group = group.axis(axis);
    }

    let group = with_hover(group, &states);
    let group = with_active_and_focus(group, &states);
    finish(group, refinement, children)
}

/// A set of toggles, announced as a toolbar. Identified by `new(id)`.
pub(in crate::materialize) fn toggle_group(
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "ToggleGroup");
    warn_unhonoured_a11y(&behavior, "ToggleGroup", &[]);
    let mut group = ToggleGroup::new(SharedString::from(id));
    if let Some(axis) = behavior.axis {
        group = group.axis(axis);
    }

    let group = with_hover(group, &states);
    let group = with_active_and_focus(group, &states);
    finish(group, refinement, children)
}
