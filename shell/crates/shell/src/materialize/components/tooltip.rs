//! `tooltip(text)` connects a trigger to the tooltip layer in
//! [`crate::root::ShellRoot`]. The component crate provides a trigger for its
//! own `Root`, so the shell needs a separate one.
//!
//! [`gpui_base::Tooltip`] provides the tooltip role. The per-window
//! [`gpui_base::TooltipOverlay`] handles the delay, grace period between
//! triggers, deferred painting above other layers, and window edges.
//!
//! Three listeners share a [`TooltipTrigger`]:
//!
//! * Prepaint records the bounds. The overlay is a sibling of the content tree
//!   and cannot find the trigger's position itself.
//! * Hover requests a show or hide by trigger id. GPUI may report entry into
//!   the next trigger before exit from this one.
//! * A press dismisses the tooltip.
//!
//! # Content
//!
//! The overlay calls the `TooltipRequest` builder on every visible frame. A
//! script closure would therefore enter the VM on each frame. Instead the
//! shell creates a [`TooltipLabel`] from the text on pointer entry and clones
//! the view handle for subsequent frames.
//!
//! # Placement
//!
//! `TooltipPositioner` uses a 4px window margin. `TooltipRequest` supports
//! `placement` but not `align` or `offset`. The script API does not expose
//! placement.

use gpui::{
    AppContext as _, Context, IntoElement, MouseButton, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled as _, Window,
};
use gpui_base::{ElementExt as _, Theme, Tooltip, TooltipRequest, TooltipTrigger};

use crate::{materialize::Behavior, root::ShellRoot, spec::Component};

/// The view for a text tooltip. Base supplies the role. The shell sets the
/// box, colors, and spacing. Read the theme tokens during `render` so a
/// visible tooltip updates when the theme changes.
struct TooltipLabel {
    text: SharedString,
}

impl Render for TooltipLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = Theme::global(cx).tokens;
        let (colors, radius, spacing) = (tokens.colors, tokens.radius, tokens.spacing);

        Tooltip::new("shell-tooltip")
            // The positioner places the box against the trigger. Add the gap
            // to the content.
            .m(spacing.xs)
            .px(spacing.sm)
            .py(spacing.xxs)
            .bg(colors.surface)
            .text_color(colors.surface_foreground)
            .border_1()
            .border_color(colors.border)
            .rounded(radius.md)
            .text_sm()
            .child(self.text.clone())
    }
}

/// Installs the hover trigger if [`Behavior`] includes tooltip text. Otherwise
/// skip the listeners, prepaint canvas, and trigger.
pub(in crate::materialize) fn with_tooltip<E>(element: E, behavior: &Behavior) -> E
where
    E: StatefulInteractiveElement + ParentElement,
{
    let Some(text) = behavior.tooltip.clone() else {
        return element;
    };

    // Written during prepaint and read when the pointer arrives, some frames
    // later.
    let trigger = TooltipTrigger::new();

    element
        .on_prepaint({
            let trigger = trigger.clone();
            move |bounds, window, _| trigger.prepaint(bounds, window)
        })
        .on_hover(move |hovered, window, cx| {
            let Some(overlay) = ShellRoot::tooltip_overlay(window, cx) else {
                // The host hasn't mounted a `ShellRoot` as the window root.
                return;
            };
            if !*hovered {
                overlay.update(cx, |overlay, cx| {
                    overlay.request_hide_for(&trigger, window, cx)
                });
                return;
            }

            // Create one label on hover. The overlay calls its builder on
            // every frame, so creating the view inside it would allocate a new
            // entity each time.
            let label = cx.new(|_| TooltipLabel { text: text.clone() });
            let request = TooltipRequest::for_trigger(&trigger, move |_, _| label.clone().into());
            overlay.update(cx, |overlay, cx| overlay.request_show(request, window, cx));
        })
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            if let Some(overlay) = ShellRoot::tooltip_overlay(window, cx) {
                // Hide immediately on press. The grace period in
                // `request_hide` prevents flicker when moving between
                // triggers.
                overlay.update(cx, |overlay, cx| overlay.hide(cx));
            }
        })
}

/// Warns about unsupported tooltips in
/// [`materialize_node`](crate::materialize) while the component and its
/// behavior are both available.
pub(in crate::materialize) fn warn_unhonoured_tooltip(component: &Component, behavior: &Behavior) {
    if behavior.tooltip.is_none() || honours_tooltip(component) {
        return;
    }
    tracing::warn!(
        "`tooltip` is not wired on a {}: it needs an element the shell owns the hover \
         listeners of, which today is a plain `div`, `h_flex` or `v_flex` and a `Button`. \
         Wrap it and write `tooltip` on the wrapper",
        component.name()
    );
}

/// Returns whether the shell calls [`with_tooltip`] for this component. Use a
/// `Button` for an icon-only control or a plain wrapper for other elements.
fn honours_tooltip(component: &Component) -> bool {
    matches!(
        component,
        Component::Div | Component::HFlex | Component::VFlex | Component::Button(_)
    )
}
