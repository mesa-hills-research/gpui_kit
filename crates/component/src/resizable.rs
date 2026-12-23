//! Draws the resize indicator inside a handle.
//!
//! `gpui_base` handles the hit area, cursor, and drag. This module draws a
//! hairline divider at rest. A pill appears on hover and grows longer and more
//! opaque as the user presses and drags the handle.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, ElementId, IntoElement, ParentElement as _, Pixels, Styled as _, Window,
    deferred, div, prelude::FluentBuilder as _, px,
};
use rust_i18n::t;

use gpui_base::{
    ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, Transition, transition,
};

pub use gpui_base::{
    ResizablePanel, ResizablePanelEvent, ResizablePanelGroup, ResizableState, resizable_panel,
};

use crate::theme::ActiveTheme as _;

/// How thick the indicator is across the divider it sits on.
const INDICATOR_THICKNESS: Pixels = px(3.);

/// How thick the line is while the handle has the keyboard focus.
const FOCUS_THICKNESS: Pixels = px(3.);

/// Create a [`ResizablePanelGroup`] with horizontal resizing.
pub fn h_resizable(id: impl Into<ElementId>) -> ResizablePanelGroup {
    with_handles(gpui_base::h_resizable(id))
}

/// Create a [`ResizablePanelGroup`] with vertical resizing.
pub fn v_resizable(id: impl Into<ElementId>) -> ResizablePanelGroup {
    with_handles(gpui_base::v_resizable(id))
}

fn with_handles(group: ResizablePanelGroup) -> ResizablePanelGroup {
    group
        .handle_label(t!("Resizable.handle"))
        .with_handle_appearance(resize_handle_appearance())
}

/// Return the divider renderer for a dock edge or a custom resize handle that
/// doesn't get one from `gpui_base`.
pub fn resize_handle_appearance() -> ResizeHandleRenderer {
    Rc::new(|handle, window, cx| Some(render_resize_handle(handle, window, cx)))
}

/// How long the indicator is at each level of engagement, and how solid.
///
/// Idle draws nothing. The hairline is the resting appearance of a divider, and
/// a pill on every divider all the time would be noise in a dock that has a
/// dozen of them.
fn indicator(state: ResizeHandleState) -> (Pixels, f32) {
    match state {
        ResizeHandleState::Idle => (px(0.), 0.),
        ResizeHandleState::Hovered => (px(20.), 0.35),
        ResizeHandleState::Pressed => (px(28.), 0.6),
        ResizeHandleState::Dragging => (px(44.), 0.9),
    }
}

/// The hairline, and the indicator riding on it.
pub(crate) fn render_resize_handle(
    handle: &ResizeHandleContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let axis = handle.axis();
    let (target_length, target_opacity) = indicator(handle.state());
    let motion = cx.theme().motion_tokens();
    let policy = Transition::new(motion.duration_fast).easing(motion.easing_move.clone());

    // Sample length and opacity on every frame, even when the pill is hidden.
    // Otherwise the next hover starts from the values saved when the pill
    // disappeared. Only active transitions request another frame.
    let length = transition(
        "resizable-handle-indicator-length",
        target_length,
        policy.clone(),
        window,
        cx,
    );
    let opacity = transition(
        "resizable-handle-indicator-opacity",
        target_opacity,
        policy,
        window,
        cx,
    );

    div()
        // The hairline fills the handle. Letting it shrink would collapse the
        // divider.
        .flex_none()
        .flex()
        .bg(cx.theme().border)
        // Flex alignment can center the short pill along the hairline. Across
        // the hairline, the pill overflows and `justify_center` falls back to
        // the start. Offset the pill by hand on that axis.
        .map(|line| match axis {
            Axis::Horizontal => line.w(px(1.)).h_full().items_center(),
            _ => line.h(px(1.)).w_full().items_start().justify_center(),
        })
        // A key brought the focus here, and the arrows move the line.
        .when(handle.is_focus_visible(), |line| {
            let ring = div().absolute().bg(cx.theme().ring);
            let overhang = (px(1.) - FOCUS_THICKNESS) / 2.;
            line.relative().child(match axis {
                Axis::Horizontal => ring.top_0().bottom_0().left(overhang).w(FOCUS_THICKNESS),
                _ => ring.left_0().right_0().top(overhang).h(FOCUS_THICKNESS),
            })
        })
        .when(length > px(0.5), |line| {
            let pill = div()
                // `flex_none` keeps the one-pixel line from squashing it.
                .flex_none()
                .rounded(cx.theme().radius_full())
                .bg(cx.theme().muted_foreground)
                .opacity(opacity)
                // Half the overhang, pulled back so the pill straddles the
                // hairline evenly.
                .map(|pill| match axis {
                    Axis::Horizontal => pill
                        .w(INDICATOR_THICKNESS)
                        .h(length)
                        .ml((INDICATOR_THICKNESS - px(1.)) * -0.5),
                    _ => pill
                        .h(INDICATOR_THICKNESS)
                        .w(length)
                        .mt((INDICATOR_THICKNESS - px(1.)) * -0.5),
                });
            // At a dock edge, the hairline occupies the last pixel inside the
            // dock. The pill extends one pixel farther. Defer it while visible
            // so it paints under the window's mask and the dock doesn't clip
            // that pixel. Keep the hairline in tree order so it can't paint
            // over deferred content like a popover from the next panel.
            line.child(match handle.edge() {
                Some(_) => deferred(pill).into_any_element(),
                None => pill.into_any_element(),
            })
        })
        .into_any_element()
}
