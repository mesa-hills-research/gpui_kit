//! `Popup` measures its trigger and anchors the content to its bounds. It
//! paints the content above the rest of the window in a deferred layer and
//! keeps it clear of the edges. Use `Popup` when another control already
//! manages the open state. A `Select` with its own `Popover` would have two
//! handlers competing for Escape.
//!
//! `Popover` adds open state and a press handler. `HoverCard` opens when the
//! pointer rests on the trigger. Neither implements `Styled` or
//! `ParentElement`. Style the `trigger` and `content` elements directly. The
//! shell reports styles on the root because they would have no effect.
//!
//! # Content slots
//!
//! A dialog opened from an event outlives the render that opened it. The
//! window owns the dialog until it closes, so `window.open_dialog` takes a
//! function to build the view.
//!
//! A popover belongs to the same description tree as its trigger. Its slot
//! takes an element so one `cx.notify()` updates both. A separate view would
//! need separate invalidation. Otherwise a count outside a menu could update
//! while the same count inside it stayed stale.
//!
//! [`materialize_node`](crate::materialize) skips the content of a `Popover`
//! explicitly set to `open(false)`. For an uncontrolled popover or a hover
//! card, Base owns the open state. The shell moves the finished `AnyElement`
//! into a `FnOnce` even when the surface is closed. Base drops it unused in
//! that case.

use std::rc::Rc;

use gpui::{
    AnyElement, InteractiveElement as _, IntoElement as _, ParentElement as _, Refineable as _,
    SharedString, StyleRefinement, Styled as _, div, prelude::FluentBuilder as _,
};
use gpui_base::{HoverCard, Popover, Popup};

use crate::{
    engine::ShellRuntime,
    materialize::{
        Behavior, Children, Slots, StateStyles, dispatch_change, take_slot, tracked_focus,
        warn_ignored_key, warn_unhonoured_a11y, warn_unread_slots, warn_unsupported,
        warn_without_surface, with_active_and_focus, with_aria, with_gpui_focus, with_hover,
    },
};

/// Builds an anchored surface without its own open state. Fill the `content`
/// slot to open it and leave the slot empty to close it. For example, use
/// `.when(this.open, el => el.content(...))`.
pub(in crate::materialize) fn popup(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    mut slots: Slots,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "Popup");
    warn_unsupported(
        "Popup",
        &[
            // Named first because it is the one a script arrives expecting,
            // having met it on a `Popover` a page earlier.
            ("open", behavior.open.is_some()),
            ("default_open", behavior.default_open),
            ("overlay_closable", behavior.overlay_closable.is_some()),
            ("mouse_button", behavior.mouse_button.is_some()),
            ("open_delay", behavior.open_delay.is_some()),
            ("close_delay", behavior.close_delay.is_some()),
            ("on_open_change", behavior.on_open_change.is_some()),
            ("disabled", behavior.disabled),
        ],
    );

    let trigger = take_slot(&mut slots, "trigger");
    let content = take_slot(&mut slots, "content");
    warn_unread_slots(&slots, "Popup");
    if !children.is_empty() {
        tracing::warn!(
            "a Popup renders its trigger and its `content` slot and nothing else, so the {} \
             ordinary children given to it are dropped",
            children.len()
        );
    }

    // `Popup` wraps the trigger in a box and anchors the content to its
    // bounds. The box keeps the supplied interactivity, so it supports state
    // styles, focus, and accessibility settings.
    let mut popup = Popup::new(
        SharedString::from(id),
        trigger.unwrap_or_else(|| div().into_any_element()),
    )
    .when_some(behavior.anchor, |popup, anchor| popup.anchor(anchor))
    .when_some(content, |popup, content| popup.content(content));
    popup.style().refine(&refinement);

    let focus = tracked_focus(runtime, &behavior, "Popup");
    let popup = with_gpui_focus(popup, &behavior, focus.as_ref());
    let popup = with_aria(popup, &behavior);
    let popup = with_hover(popup, &states);
    with_active_and_focus(popup, &states).into_any_element()
}

/// Builds a popover that opens on a press. A script can control it with `open`
/// and `on_open_change`.
pub(in crate::materialize) fn popover(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    mut slots: Slots,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "Popover");
    // Base focuses the tracked handle on open. This lets a form put focus in
    // its first field.
    warn_unhonoured_a11y(&behavior, "Popover", &["track_focus"]);
    warn_without_surface("Popover", &refinement, &states, &children);
    warn_unsupported(
        "Popover",
        &[
            ("open_delay", behavior.open_delay.is_some()),
            ("close_delay", behavior.close_delay.is_some()),
        ],
    );

    let trigger = take_slot(&mut slots, "trigger");
    let content = take_slot(&mut slots, "content");
    warn_unread_slots(&slots, "Popover");
    if trigger.is_none() {
        tracing::warn!(
            "a Popover with no `trigger` renders nothing: the trigger is the whole of what is \
             on screen while the surface is closed"
        );
    }

    Popover::new(SharedString::from(id))
        .default_open(behavior.default_open)
        .when_some(trigger, |popover, trigger| {
            // `trigger` requires `Selectable`, but the slot is already an
            // `AnyElement`. Use `trigger_with` and ignore the open state it
            // supplies. A script controlling the popover can style its own
            // trigger from that state.
            popover.trigger_with(move |_, _, _| trigger)
        })
        .when_some(behavior.open, |popover, open| popover.open(open))
        .when_some(behavior.anchor, |popover, anchor| popover.anchor(anchor))
        .when_some(behavior.mouse_button, |popover, button| {
            popover.mouse_button(button)
        })
        .when_some(behavior.overlay_closable, |popover, closable| {
            popover.overlay_closable(closable)
        })
        .when_some(
            tracked_focus(runtime, &behavior, "Popover"),
            |popover, focus| popover.track_focus(&focus),
        )
        .when_some(content, |popover, content| {
            popover.content(move |_, _, _| content)
        })
        .when_some(behavior.on_open_change, |popover, callback| {
            let runtime = Rc::downgrade(runtime);
            popover.on_open_change(move |open, window, cx| {
                dispatch_change(&runtime, callback, *open, window, cx);
            })
        })
        .into_any_element()
}

/// Builds a hover card. It manages its own open state and pointer events. The
/// script sets the opening and closing delays.
pub(in crate::materialize) fn hover_card(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    mut slots: Slots,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "HoverCard");
    warn_unhonoured_a11y(&behavior, "HoverCard", &[]);
    warn_without_surface("HoverCard", &refinement, &states, &children);
    warn_unsupported(
        "HoverCard",
        &[
            ("open", behavior.open.is_some()),
            ("default_open", behavior.default_open),
            ("overlay_closable", behavior.overlay_closable.is_some()),
            ("mouse_button", behavior.mouse_button.is_some()),
        ],
    );

    let trigger = take_slot(&mut slots, "trigger");
    let content = take_slot(&mut slots, "content");
    warn_unread_slots(&slots, "HoverCard");
    if trigger.is_none() {
        tracing::warn!(
            "a HoverCard with no `trigger` renders nothing, and there is nothing to hover"
        );
    }

    HoverCard::new(SharedString::from(id))
        .when_some(trigger, |card, trigger| card.trigger(trigger))
        .when_some(behavior.anchor, |card, anchor| card.anchor(anchor))
        .when_some(behavior.open_delay, |card, delay| card.open_delay(delay))
        .when_some(behavior.close_delay, |card, delay| card.close_delay(delay))
        .when_some(content, |card, content| {
            // Base needs a `Stateful<Div>` to keep the card open while the
            // pointer is inside it. The wrapper provides the hover region and
            // the script's element keeps its own styles.
            card.content(move |_, _, _| div().id("content").child(content))
        })
        .when_some(behavior.on_open_change, |card, callback| {
            let runtime = Rc::downgrade(runtime);
            card.on_open_change(move |open, window, cx| {
                // The delay timers call `HoverCardState::set_open` inside
                // `update_in`. Calling the script while the card is still
                // mutably borrowed could panic if the handler updates the same
                // card. Defer dispatch until the next effect flush, after the
                // borrow ends.
                let runtime = runtime.clone();
                let open = *open;
                window.defer(cx, move |window, cx| {
                    dispatch_change(&runtime, callback, open, window, cx);
                });
            })
        })
        .into_any_element()
}
