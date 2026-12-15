//! `Collapsible` always renders its ordinary children, including any header or
//! trigger. It renders the `content` slot only when `open` is true.
//! [`SpecOp::Slot`](crate::spec::SpecOp::Slot) keeps that content separate
//! from the children.
//!
//! The root is a plain `div` without a role or an expanded state. The script
//! provides the button, behavior, styling, and transitions.

use gpui::{
    AnyElement, IntoElement as _, ParentElement as _, Refineable as _, StyleRefinement,
    Styled as _, prelude::FluentBuilder as _,
};
use gpui_base::Collapsible;

use crate::materialize::{
    Behavior, Children, Slots, StateStyles, take_slot, warn_unhonoured_a11y, warn_unread_slots,
};

/// Builds the collapsible root. Unlike components with a `new(id)`
/// constructor, it uses `id()` for motion. The root has no interaction state.
pub(in crate::materialize) fn collapsible(
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    mut slots: Slots,
    children: Children,
) -> AnyElement {
    let content = take_slot(&mut slots, "content");
    warn_unread_slots(&slots, "Collapsible");
    warn_unhonoured_a11y(&behavior, "Collapsible", &[]);

    // `Collapsible` renders a plain `div`. It supports styles and children but
    // has no interactive target for hover, active, or focus styles.
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a Collapsible are ignored; put them on the element around it"
        );
    }

    // Base renders in insertion order. Put visible children such as the header
    // above the collapsible content. The script controls `open`, which
    // defaults to `false`.
    let mut element = Collapsible::new().open(behavior.open.unwrap_or(false));
    element.style().refine(&refinement);
    element.extend(children);
    element
        .when_some(content, |collapsible, content| collapsible.content(content))
        .into_any_element()
}
