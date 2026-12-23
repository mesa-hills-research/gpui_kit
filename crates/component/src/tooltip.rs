use crate::root::WindowState;
use std::{rc::Rc, time::Duration};

use gpui::{
    AbsoluteLength, Action, AnyElement, AnyView, App, AppContext, AvailableSpace, Bounds,
    ContentMask, Context, Edges, EdgesRefinement, Element, ElementId, Entity, FocusHandle,
    GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, LayoutId, MouseButton,
    ParentElement, Pixels, Refineable as _, Render, SharedString, StatefulInteractiveElement,
    Style, StyleRefinement, Styled, Window, div, point, prelude::FluentBuilder, px,
    transparent_black,
};
use gpui_base::{
    Interpolate as _, Sequence, Tooltip as BaseTooltip, TooltipOverlay as BaseTooltipOverlay,
    TooltipRequest as BaseTooltipRequest, TooltipTransition as BaseTooltipTransition,
    TooltipTrigger, Transition,
};

use crate::{
    ActiveTheme, Placement, StyledExt,
    animation::{EffectTransition, ease_out_cubic},
    kbd::Kbd,
    text::Text,
};

pub(crate) fn init(_cx: &mut App) {
    // `Root` installs a `TooltipOverlay` per window, so there's nothing to
    // initialize app-wide.
}

// ── Tooltip view (unchanged API) ────────────────────────────────────────────

enum TooltipContext {
    Text(Text),
    Element(Box<dyn Fn(&mut Window, &mut App) -> AnyElement>),
}

/// A tooltip with text or custom content and an optional keyboard shortcut.
pub struct Tooltip {
    style: StyleRefinement,
    content: TooltipContext,
    key_binding: Option<Kbd>,
    action: Option<(Box<dyn Action>, Option<SharedString>)>,
    /// Whether the overlay draws the box instead of the tooltip.
    in_overlay: bool,
}

impl Tooltip {
    /// Creates a text tooltip.
    pub fn new(text: impl Into<Text>) -> Self {
        Self {
            style: StyleRefinement::default(),
            content: TooltipContext::Text(text.into()),
            key_binding: None,
            action: None,
            in_overlay: false,
        }
    }

    /// Creates a tooltip from a custom element.
    pub fn element<E, F>(builder: F) -> Self
    where
        E: IntoElement,
        F: Fn(&mut Window, &mut App) -> E + 'static,
    {
        Self {
            style: StyleRefinement::default(),
            key_binding: None,
            action: None,
            in_overlay: false,
            content: TooltipContext::Element(Box::new(move |window, cx| {
                builder(window, cx).into_any_element()
            })),
        }
    }

    /// Shows the keyboard shortcut for `action` if one exists.
    pub fn action(mut self, action: &dyn Action, context: Option<&str>) -> Self {
        self.action = Some((action.boxed_clone(), context.map(SharedString::new)));
        self
    }

    /// Sets the keyboard shortcut to display in the tooltip.
    pub fn key_binding(mut self, key_binding: Option<Kbd>) -> Self {
        self.key_binding = key_binding;
        self
    }

    /// Build the tooltip and return it as an `AnyView`.
    pub fn build(self, _: &mut Window, cx: &mut App) -> AnyView {
        cx.new(|_| self).into()
    }

    /// Returns the style the overlay uses to draw the tooltip box.
    fn box_style(&self, cx: &App) -> Style {
        let mut element = tooltip_box(div(), cx).refine_style(&self.style);
        let mut style = Style::default();
        style.refine(element.style());
        style
    }
}

/// The tooltip box includes padding, background, border, shadow, and rounded
/// corners.
fn tooltip_box<E: Styled>(element: E, cx: &App) -> E {
    element
        .py_0p5()
        .px_2()
        .bg(cx.theme().tokens.popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_md()
        .rounded(cx.theme().radius)
}

impl FluentBuilder for Tooltip {}
impl Styled for Tooltip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let key_binding = if let Some(key_binding) = &self.key_binding {
            Some(key_binding.clone())
        } else {
            if let Some((action, context)) = &self.action {
                Kbd::binding_for_action(
                    action.as_ref(),
                    context.as_ref().map(|s| s.as_ref()),
                    window,
                )
            } else {
                None
            }
        };

        let popup = tooltip_box(BaseTooltip::new("tooltip-popup"), cx)
            .h_flex()
            .font_family(cx.theme().font_family.clone())
            .when(!self.in_overlay, |this| this.m_3())
            .text_color(cx.theme().popover_foreground)
            .justify_between()
            .text_sm()
            .gap_3()
            .refine_style(&self.style)
            .when(self.in_overlay, |this| {
                this.bg(transparent_black())
                    .border_color(transparent_black())
                    .shadow(Vec::new())
            })
            .map(|this| {
                // Text wraps in a tooltip with a `max_w`.
                this.child(div().min_w_0().map(|this| match self.content {
                    TooltipContext::Text(ref text) => this.child(text.clone()),
                    TooltipContext::Element(ref builder) => this.child(builder(window, cx)),
                }))
            })
            .when_some(key_binding, |this, kbd| {
                this.child(
                    div()
                        .text_xs()
                        .flex_shrink_0()
                        .text_color(cx.theme().muted_foreground)
                        .child(kbd),
                )
            });
        if self.in_overlay {
            popup.into_any_element()
        } else {
            // Wrap in a child, to ensure the left margin is applied to the tooltip
            div().child(popup).into_any_element()
        }
    }
}

// ── Managed tooltip system ──────────────────────────────────────────────────

/// Duration of the slide-down enter animation.
const ENTER_DURATION: Duration = Duration::from_millis(150);
/// Duration of the transition between tooltips in a row. Keep it shorter than
/// the theme's fast duration because users can't read the new text until the
/// moving box reveals it.
const SWITCH_DURATION: Duration = Duration::from_millis(80);

pub(crate) fn render_tooltip(
    content_view: AnyView,
    transition: BaseTooltipTransition,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    // The selector lets tests see whether a tooltip was painted.
    div()
        .debug_selector(|| "tooltip".into())
        .map(|this| match content_view.downcast::<Tooltip>() {
            Ok(tooltip) => this
                .p_3()
                .child(TooltipBox::new(tooltip, transition, window, cx)),
            Err(view) => this.child(view),
        })
        .map(|element| match transition {
            BaseTooltipTransition::Switch { .. } => element.into_any_element(),
            BaseTooltipTransition::Enter { epoch } => EffectTransition::new(ENTER_DURATION)
                .ease(ease_out_cubic)
                .slide_y(px(4.), px(0.))
                .fade(0.0, 1.0)
                .apply(
                    element,
                    ElementId::NamedInteger("tooltip-enter".into(), epoch as u64),
                )
                .into_any_element(),
        })
}

/// The previous tooltip's state at the start of a switch.
#[derive(Default)]
struct Handover {
    epoch: usize,
    /// The view drawn last frame and its box as laid out.
    drawn: Option<(AnyView, Bounds<Pixels>)>,
    /// The bounds painted in the last frame. The next transition starts here.
    painted: Option<Bounds<Pixels>>,
    /// The tooltip being replaced and the box it was laid out in.
    outgoing: Option<(AnyView, Bounds<Pixels>)>,
    /// The box the switch moves from.
    from: Option<Bounds<Pixels>>,
}

/// Draw the kit's tooltip box in the overlay.
///
/// When switching tooltips along a row, move and resize the box between the two
/// positions in whole device pixels. Keep the text stationary. Leave the old
/// text in place for the first frame while the new tooltip is laid out. Then
/// draw the entire new text at its final position and let the moving box reveal
/// it by clipping.
struct TooltipBox {
    tooltip: Entity<Tooltip>,
    content: AnyElement,
    outgoing: Option<(AnyElement, Bounds<Pixels>)>,
    from: Option<Bounds<Pixels>>,
    progress: f32,
    handover: Entity<Handover>,
    painted: Bounds<Pixels>,
}

impl TooltipBox {
    fn new(
        tooltip: Entity<Tooltip>,
        transition: BaseTooltipTransition,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        tooltip.update(cx, |tooltip, _| tooltip.in_overlay = true);
        let (epoch, same_row) = match transition {
            BaseTooltipTransition::Enter { epoch } => (epoch, false),
            BaseTooltipTransition::Switch {
                epoch,
                previous,
                current,
            } => (
                epoch,
                (current.origin.y - previous.origin.y).abs() < px(10.),
            ),
        };
        let handover = window.use_keyed_state("tooltip-handover", cx, |_, _| Handover::default());
        handover.update(cx, |handover, _| {
            if handover.epoch != epoch {
                handover.epoch = epoch;
                handover.outgoing = handover.drawn.take().filter(|_| same_row);
                handover.from = handover.painted.filter(|_| same_row);
            }
        });
        let (outgoing, from, to) = {
            let handover = handover.read(cx);
            let to = handover.drawn.as_ref().map(|(_, bounds)| *bounds);
            (handover.outgoing.clone(), handover.from, to)
        };
        let progress = match from {
            Some(_) => Sequence::new(
                ElementId::NamedInteger("tooltip-switch".into(), epoch as u64),
                0.0,
            )
            // The box eases with `ease_out_cubic` as it is painted.
            .with_step(1.0, Transition::new(SWITCH_DURATION).ease(|t| t))
            .sample(window, cx)
            .into_value(),
            None => 1.0,
        };
        // The old text stays for the switch's first frame, and the new one
        // shows from the second on, once it has been laid out.
        let laid_out = progress >= 1.0 || to.is_some();
        Self {
            content: div()
                .opacity(if laid_out { 1.0 } else { 0.0 })
                .child(tooltip.clone())
                .into_any_element(),
            outgoing: outgoing
                .filter(|_| !laid_out)
                .map(|(view, bounds)| (div().child(view).into_any_element(), bounds)),
            from: from.filter(|_| progress < 1.0),
            tooltip,
            progress,
            handover,
            painted: Bounds::default(),
        }
    }
}

impl IntoElement for TooltipBox {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TooltipBox {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.content.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.content.prepaint(window, cx);
        let shown = self.from.map_or(bounds, |from| {
            from.interpolate(&bounds, ease_out_cubic(self.progress))
        });
        // Whole device pixels keep the box's edges crisp while it moves.
        let scale = window.scale_factor();
        let snap = |value: Pixels| px((f32::from(value) * scale).round() / scale);
        self.painted = Bounds::from_corners(
            point(snap(shown.left()), snap(shown.top())),
            point(snap(shown.right()), snap(shown.bottom())),
        );
        if let Some((outgoing, laid_out)) = &mut self.outgoing {
            window.with_element_namespace("outgoing", |window| {
                outgoing.prepaint_as_root(
                    laid_out.origin,
                    laid_out.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
            });
        }
        let (view, painted) = (AnyView::from(self.tooltip.clone()), self.painted);
        self.handover.update(cx, |handover, _| {
            handover.drawn = Some((view, bounds));
            handover.painted = Some(painted);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let style = self.tooltip.read(cx).box_style(cx);
        style.paint(self.painted, window, cx, |_, _| {});
        let mask = ContentMask {
            bounds: self.painted,
        };
        window.with_content_mask(Some(mask), |window| {
            if let Some((outgoing, _)) = &mut self.outgoing {
                window.with_element_namespace("outgoing", |window| outgoing.paint(window, cx));
            }
            self.content.paint(window, cx);
        });
    }
}

// ── Extension trait for managed tooltips ─────────────────────────────────────

// ── Shared tooltip state for components ─────────────────────────────────────

/// Embed this shared state to support `.tooltip()` on components like Button,
/// Switch, Checkbox, and Radio.
#[derive(Default)]
pub(crate) struct ComponentTooltip {
    pub text: Option<(
        SharedString,
        Option<(Rc<Box<dyn Action>>, Option<SharedString>)>,
    )>,
    pub builder: Option<Rc<dyn Fn(&mut Window, &mut App) -> AnyView>>,
}

impl ComponentTooltip {
    /// Adds this tooltip to a control. It shows while the pointer rests on `el`, and when Tab or an
    /// arrow key moves the focus to `focus`.
    pub fn apply<E: ManagedTooltipExt + Styled>(self, el: E, focus: &FocusHandle) -> E {
        if let Some(builder) = self.builder {
            control_tooltip(el, focus, None, move |window, cx| builder(window, cx))
        } else if let Some((text, action)) = self.text {
            control_tooltip(el, focus, None, move |window, cx| {
                Tooltip::new(text.clone())
                    .when_some(action.clone(), |this, (action, context)| {
                        this.action(
                            action.boxed_clone().as_ref(),
                            context.as_ref().map(|c| c.as_ref()),
                        )
                    })
                    .build(window, cx)
            })
        } else {
            el
        }
    }
}

/// Kit-managed tooltips for any stateful interactive element, including a `div` with an id.
///
/// These tooltips share the window's timing, placement, and lifecycle rules. They hide
/// while their trigger's menu or popover is open and are disabled on mobile platforms.
/// GPUI's `InteractiveElement::tooltip` uses a separate tooltip system.
pub trait ManagedTooltipExt: StatefulInteractiveElement + crate::ElementExt + Sized {
    /// Show a tooltip on hover, with placement chosen to fit the window.
    fn managed_tooltip(
        self,
        build_tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    ) -> Self {
        self.managed_tooltip_with_placement(None, build_tooltip)
    }

    /// Show a tooltip on hover, preferring `placement` when it fits the window.
    fn managed_tooltip_at(
        self,
        placement: Placement,
        build_tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    ) -> Self {
        self.managed_tooltip_with_placement(Some(placement), build_tooltip)
    }

    /// Show a tooltip with an optional preferred placement. `None` chooses automatically.
    fn managed_tooltip_with_placement(
        mut self,
        preferred_placement: Option<Placement>,
        build_tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    ) -> Self {
        let border = self.interactivity().base_style.border_widths.clone();
        attach_tooltip(self, None, border, preferred_placement, build_tooltip)
    }
}

/// Adds a managed tooltip to a control that keeps its style to itself until it renders. Call it once
/// the border is set.
pub(crate) fn control_tooltip<E: ManagedTooltipExt + Styled>(
    mut control: E,
    focus: &FocusHandle,
    preferred_placement: Option<Placement>,
    build_tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
) -> E {
    let border = control.style().border_widths.clone();
    let focus = Some(focus.clone());
    attach_tooltip(control, focus, border, preferred_placement, build_tooltip)
}

fn attach_tooltip<E: ManagedTooltipExt>(
    element: E,
    focus: Option<FocusHandle>,
    border: EdgesRefinement<AbsoluteLength>,
    preferred_placement: Option<Placement>,
    build_tooltip: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
) -> E {
    let build_tooltip = Rc::new(build_tooltip);
    let trigger = TooltipTrigger::new();
    let request = {
        let trigger = trigger.clone();
        move || {
            let build = build_tooltip.clone();
            let request =
                BaseTooltipRequest::for_trigger(&trigger, move |window, cx| build(window, cx));
            match preferred_placement {
                Some(placement) => request.placement(placement),
                None => request,
            }
        }
    };

    element
        .on_prepaint({
            let trigger = trigger.clone();
            let request = request.clone();
            move |bounds, window, cx| {
                // These are the bounds inside the border, and the tooltip keeps its distance from
                // the outside.
                let rem_size = window.rem_size();
                let width = |edge: Option<AbsoluteLength>| {
                    edge.map_or(Pixels::ZERO, |width| width.to_pixels(rem_size))
                };
                let bounds = bounds.extend(Edges {
                    top: width(border.top),
                    right: width(border.right),
                    bottom: width(border.bottom),
                    left: width(border.left),
                });
                trigger.prepaint(bounds, window);
                let Some(focus) =
                    focus.filter(|focus| trigger.is_reached_by_key(focus, window, cx))
                else {
                    return;
                };
                window.defer(cx, move |window, cx| {
                    if let Some(overlay) = WindowState::tooltip_overlay(window, cx) {
                        overlay.update(cx, |overlay, cx| {
                            overlay.show_for_focus(request(), &focus, window, cx)
                        });
                    }
                });
            }
        })
        .on_hover(move |hovered, window, cx| {
            if let Some(overlay) = WindowState::tooltip_overlay(window, cx) {
                overlay.update(cx, |overlay: &mut BaseTooltipOverlay, cx| {
                    if *hovered {
                        overlay.request_show(request(), window, cx);
                    } else {
                        overlay.request_hide_for(&trigger, window, cx);
                    }
                });
            }
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            if let Some(overlay) = WindowState::tooltip_overlay(window, cx) {
                overlay.update(cx, |overlay, cx| {
                    overlay.hide(cx);
                });
            }
        })
}

impl<E: StatefulInteractiveElement + crate::ElementExt> ManagedTooltipExt for E {}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{
        App, AppContext as _, Context, Entity, InputEvent as _, InteractiveElement as _,
        IntoElement, Modifiers, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement as _,
        Pixels, Point, Render, Styled as _, TestAppContext, VisualTestContext, Window, div, point,
        prelude::FluentBuilder as _, px, size,
    };

    use crate::{
        IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem},
        popover::Popover,
    };

    /// Longer than any show delay or grace period.
    const LONG: Duration = Duration::from_secs(2);

    /// A page with a close button, like a settings page that closes itself.
    struct Page {
        open: bool,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let page = cx.entity();
            div().size_full().p(px(20.)).when(self.open, |this| {
                this.child(
                    Button::new("close")
                        .debug_selector(|| "close".into())
                        .label("Close")
                        .tooltip("Close Settings")
                        .on_click(move |_, _, cx| {
                            page.update(cx, |page, cx| {
                                page.open = false;
                                cx.notify();
                            })
                        }),
                )
            })
        }
    }

    fn window(cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let mut page = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| Page { open: true });
            page = Some(view.clone());
            crate::Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(400.), px(300.)));
        draw(cx);
        (page.unwrap(), cx)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn wait(cx: &mut VisualTestContext, duration: Duration) {
        cx.executor().advance_clock(duration);
        draw(cx);
    }

    fn painted(cx: &mut VisualTestContext) -> bool {
        cx.debug_bounds("tooltip").is_some()
    }

    fn button_center(cx: &mut VisualTestContext) -> Point<Pixels> {
        cx.debug_bounds("close")
            .expect("the close button is painted")
            .center()
    }

    /// Rests the pointer on the close button until its tooltip shows.
    fn hover_until_shown(cx: &mut VisualTestContext) -> Point<Pixels> {
        let center = button_center(cx);
        cx.simulate_mouse_move(center, None, Modifiers::default());
        draw(cx);
        assert!(!painted(cx), "a tooltip waits for the show delay");
        wait(cx, LONG);
        assert!(painted(cx), "a resting pointer shows the tooltip");
        center
    }

    /// The tooltip's own margin is the space between it and the button, border included.
    #[gpui::test]
    fn a_tooltip_starts_at_the_buttons_border(cx: &mut TestAppContext) {
        let (_, cx) = window(cx);
        hover_until_shown(cx);
        let button = cx.debug_bounds("close").unwrap();
        let tooltip = cx.debug_bounds("tooltip").unwrap();
        assert_eq!(tooltip.top(), button.bottom());
    }

    fn close(page: &Entity<Page>, cx: &mut VisualTestContext) {
        cx.update(|_, cx| {
            page.update(cx, |page, cx| {
                page.open = false;
                cx.notify();
            })
        });
    }

    fn assert_gone_for_good(cx: &mut VisualTestContext) {
        assert!(
            cx.debug_bounds("close").is_none(),
            "the button left the window"
        );
        assert!(
            !painted(cx),
            "the tooltip disappears with the frame that drops its button"
        );
        wait(cx, LONG);
        assert!(!painted(cx), "and does not come back");
    }

    /// Simulates a click that removes a button on Windows. Capturing the mouse
    /// on press and releasing it on mouse-up each generate a move at the same
    /// position. The second move arrives before the frame that removes the
    /// button.
    #[gpui::test]
    fn clicking_a_button_that_closes_its_page_takes_the_tooltip_with_it(cx: &mut TestAppContext) {
        let (_, cx) = window(cx);
        let position = hover_until_shown(cx);

        cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(position, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| {
            window.dispatch_event(
                MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }
                .to_platform_input(),
                cx,
            );
        });
        draw(cx);

        assert_gone_for_good(cx);
    }

    /// A shortcut can close the page while the pointer rests on the button.
    #[gpui::test]
    fn a_shown_tooltip_disappears_when_its_button_is_removed(cx: &mut TestAppContext) {
        let (page, cx) = window(cx);
        hover_until_shown(cx);

        close(&page, cx);
        draw(cx);

        assert_gone_for_good(cx);
    }

    #[gpui::test]
    fn a_pending_tooltip_never_shows_once_its_button_is_removed(cx: &mut TestAppContext) {
        let (page, cx) = window(cx);
        let center = button_center(cx);
        cx.simulate_mouse_move(center, None, Modifiers::default());
        draw(cx);
        wait(cx, Duration::from_millis(100));
        assert!(!painted(cx));

        close(&page, cx);
        draw(cx);

        assert_gone_for_good(cx);
    }

    /// The show timer can fire after the update that removes the button and
    /// before the frame that drops it.
    #[gpui::test]
    fn a_tooltip_shown_after_its_button_was_removed_is_never_painted(cx: &mut TestAppContext) {
        let (page, cx) = window(cx);
        let center = button_center(cx);
        cx.simulate_mouse_move(center, None, Modifiers::default());
        draw(cx);

        cx.update(|_, cx| {
            page.update(cx, |page, _| page.open = false);
        });
        cx.executor().advance_clock(LONG);
        draw(cx);

        assert_gone_for_good(cx);
    }

    /// A window with a cached page. When only the surrounding window renders
    /// again, GPUI reuses the page from the last frame.
    struct Shell {
        page: Entity<Page>,
    }

    impl Render for Shell {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                self.page
                    .clone()
                    .cached(gpui::StyleRefinement::default().size_full()),
            )
        }
    }

    #[gpui::test]
    fn a_tooltip_stays_while_its_button_is_reused_from_the_last_frame(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let mut shell = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let page = cx.new(|_| Page { open: true });
            let view = cx.new(|_| Shell { page });
            shell = Some(view.clone());
            crate::Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(400.), px(300.)));
        draw(cx);
        let shell = shell.unwrap();
        hover_until_shown(cx);

        for _ in 0..3 {
            cx.update(|_, cx| shell.update(cx, |_, cx| cx.notify()));
            draw(cx);
            assert!(painted(cx), "the reused button keeps its tooltip");
        }
        wait(cx, LONG);
        assert!(painted(cx), "for as long as the pointer rests on it");
    }

    /// Two buttons with tooltips, a pointer's skim apart.
    struct Pair;

    impl Render for Pair {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .p(px(20.))
                .flex()
                .gap(px(80.))
                .child(
                    Button::new("a")
                        .debug_selector(|| "a".into())
                        .label("Alpha")
                        .tooltip("Tip A"),
                )
                .child(
                    Button::new("b")
                        .debug_selector(|| "b".into())
                        .label("Beta")
                        .tooltip("Tip B"),
                )
        }
    }

    /// A window with the pair in a view GPUI reuses from the last frame.
    struct CachedPair {
        pair: Entity<Pair>,
    }

    impl Render for CachedPair {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                self.pair
                    .clone()
                    .cached(gpui::StyleRefinement::default().size_full()),
            )
        }
    }

    /// Moves between two buttons in a cached view while activity elsewhere (for
    /// example, streaming text) redraws the window. The first tooltip should
    /// stay visible through its grace period until the second replaces it.
    #[gpui::test]
    fn a_redraw_elsewhere_keeps_a_reused_buttons_tooltip_through_its_grace(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let mut window_view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let pair = cx.new(|_| Pair);
            let view = cx.new(|_| CachedPair { pair });
            window_view = Some(view.clone());
            crate::Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(500.), px(200.)));
        draw(cx);
        let window_view = window_view.unwrap();
        let a = cx.debug_bounds("a").expect("a").center();
        let b = cx.debug_bounds("b").expect("b").center();
        let gap = point((a.x + b.x) / 2., a.y + px(60.));

        cx.simulate_mouse_move(a, None, Modifiers::default());
        draw(cx);
        wait(cx, LONG);
        assert!(painted(cx), "A's tooltip shows");

        cx.simulate_mouse_move(gap, None, Modifiers::default());
        draw(cx);
        cx.update(|_, cx| window_view.update(cx, |_, cx| cx.notify()));
        draw(cx);
        assert!(painted(cx), "a redraw elsewhere keeps it through its grace");

        wait(cx, Duration::from_millis(50));
        cx.simulate_mouse_move(b, None, Modifiers::default());
        draw(cx);
        cx.update(|_, cx| window_view.update(cx, |_, cx| cx.notify()));
        draw(cx);
        assert!(painted(cx), "A's tooltip stays until B's replaces it");
        wait(cx, LONG);
        assert!(
            shows_tooltip_of("b", cx),
            "B's shows and stays while the pointer rests on B"
        );
    }

    /// Icon buttons side by side, as under a message.
    struct Actions;

    impl Render for Actions {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().p(px(20.)).pl(px(200.)).flex().children(
                ["Edit", "Branch", "Copy"].map(|name| {
                    Button::new(name)
                        .debug_selector(move || name.into())
                        .ghost()
                        .xsmall()
                        .icon(IconName::Copy)
                        .tooltip(name)
                }),
            )
        }
    }

    /// Whether the tooltip painted is the one of the button named `name`.
    fn shows_tooltip_of(name: &'static str, cx: &mut VisualTestContext) -> bool {
        let button = cx.debug_bounds(name).expect("the button is painted");
        cx.debug_bounds("tooltip")
            .is_some_and(|tooltip| (tooltip.center().x - button.center().x).abs() < px(1.))
    }

    /// A window with the icon buttons, and motion as `reduce_motion` says.
    fn actions(cx: &mut TestAppContext, reduce_motion: bool) -> &mut VisualTestContext {
        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(reduce_motion);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| Actions);
            crate::Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(500.), px(200.)));
        draw(cx);
        cx
    }

    /// Moves the pointer onto the middle of the button named `name`.
    fn point_at(name: &'static str, cx: &mut VisualTestContext) -> Point<Pixels> {
        let center = cx
            .debug_bounds(name)
            .expect("the button is painted")
            .center();
        cx.simulate_mouse_move(center, None, Modifiers::default());
        draw(cx);
        center
    }

    fn press(key: &str, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes(key);
        draw(cx);
        draw(cx);
    }

    /// The keyboard has no pointer to rest, so the tooltip doesn't wait.
    #[gpui::test]
    fn a_button_that_tab_reaches_shows_its_tooltip(cx: &mut TestAppContext) {
        let cx = actions(cx, true);
        // GPUI reports focus changes only in the active window.
        cx.update(|window, _| window.activate_window());
        draw(cx);
        for (key, name) in [("tab", "Edit"), ("tab", "Branch"), ("shift-tab", "Edit")] {
            press(key, cx);
            assert!(shows_tooltip_of(name, cx), "{key} reaches {name}");
        }
        press("escape", cx);
        assert!(!painted(cx), "Escape hides it");
        press("a", cx);
        assert!(!painted(cx), "and it stays hidden");

        press("tab", cx);
        assert!(shows_tooltip_of("Branch", cx));
        cx.update(|window, cx| window.blur(cx));
        draw(cx);
        draw(cx);
        assert!(!painted(cx), "it goes with the focus");
    }

    #[gpui::test]
    fn escape_hides_a_tooltip_that_the_pointer_showed(cx: &mut TestAppContext) {
        let (_, cx) = window(cx);
        hover_until_shown(cx);
        press("escape", cx);
        assert!(!painted(cx));
        wait(cx, LONG);
        assert!(!painted(cx), "until the pointer comes again");
    }

    /// Closing a menu gives the focus back to its button. The user has just used that button, and a
    /// tooltip would cover what's around it.
    #[gpui::test]
    fn the_focus_a_menu_gives_back_shows_no_tooltip(cx: &mut TestAppContext) {
        let cx = triggers(cx);
        press("tab", cx);
        assert!(shows_tooltip_of("menu", cx));
        for close in ["escape", "enter"] {
            press("enter", cx);
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
            });
            draw(cx);
            assert!(cx.debug_bounds("item").is_some(), "the menu opens");
            assert!(!painted(cx), "its button's tooltip is gone");
            press("down", cx);
            press(close, cx);
            assert!(cx.debug_bounds("item").is_none(), "{close} closes the menu");
            wait(cx, LONG);
            assert!(!painted(cx), "after {close}");
        }
    }

    /// GPUI reports the pointer entering the next button before it reports the
    /// pointer leaving the last one when the pointer moves right.
    #[gpui::test]
    fn moving_along_adjacent_buttons_shows_each_ones_tooltip(cx: &mut TestAppContext) {
        let cx = actions(cx, true);

        for name in ["Edit", "Branch", "Copy", "Branch", "Edit"] {
            point_at(name, cx);
            wait(cx, LONG);
            assert!(
                shows_tooltip_of(name, cx),
                "{name}'s tooltip shows while the pointer rests on it"
            );
        }
    }

    /// Hiding never waits for the switch's animation.
    #[gpui::test]
    fn a_click_during_a_switch_hides_the_tooltip_at_once(cx: &mut TestAppContext) {
        let cx = actions(cx, false);
        point_at("Edit", cx);
        wait(cx, LONG);
        let branch = point_at("Branch", cx);
        // The switch delay, then partway through the switch.
        wait(cx, Duration::from_millis(100));
        wait(cx, Duration::from_millis(30));
        assert!(painted(cx), "the tooltip is switching");

        cx.simulate_mouse_down(branch, MouseButton::Left, Modifiers::default());
        draw(cx);
        assert!(!painted(cx), "the next frame has no tooltip");
    }

    #[gpui::test]
    fn a_tooltip_hides_after_the_pointer_leaves(cx: &mut TestAppContext) {
        let (_, cx) = window(cx);
        hover_until_shown(cx);

        cx.simulate_mouse_move(point(px(390.), px(290.)), None, Modifiers::default());
        draw(cx);
        assert!(painted(cx), "the tooltip outlasts the pointer briefly");
        wait(cx, LONG);
        assert!(!painted(cx), "then hides");
    }

    /// Buttons with tooltips that open a menu, a popover, and a context menu.
    struct Triggers;

    impl Render for Triggers {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let item = |_: &mut Window, _: &mut App| {
                div().debug_selector(|| "item".into()).child("Stop all")
            };
            // Stay away from the left edge so it doesn't push the tooltip off
            // center.
            div()
                .size_full()
                .p(px(20.))
                .pl(px(200.))
                .flex()
                .gap(px(80.))
                .child(
                    Button::new("menu")
                        .debug_selector(|| "menu".into())
                        .icon(IconName::Ellipsis)
                        .tooltip("More")
                        .dropdown_menu(move |menu, _, _| menu.item(PopupMenuItem::element(item))),
                )
                .child(
                    Popover::new("popover")
                        .trigger(
                            Button::new("usage")
                                .debug_selector(|| "usage".into())
                                .label("Usage")
                                .tooltip("Usage"),
                        )
                        .content(|_, _, _| {
                            Button::new("inside")
                                .debug_selector(|| "inside".into())
                                .label("Inside")
                                .tooltip("Inside")
                        }),
                )
                .child(
                    Button::new("row")
                        .debug_selector(|| "row".into())
                        .label("Row")
                        .tooltip("Row")
                        .context_menu(move |menu, _, _| menu.item(PopupMenuItem::element(item))),
                )
        }
    }

    fn triggers(cx: &mut TestAppContext) -> &mut VisualTestContext {
        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| Triggers);
            crate::Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(600.), px(300.)));
        draw(cx);
        cx
    }

    /// Moves the pointer off all triggers and back to the top-left corner of
    /// `name`, away from a context menu at its center. Pauses after each move
    /// long enough for a tooltip to appear.
    fn leave_and_return(name: &'static str, cx: &mut VisualTestContext) {
        cx.simulate_mouse_move(point(px(590.), px(290.)), None, Modifiers::default());
        draw(cx);
        wait(cx, LONG);
        let corner = cx
            .debug_bounds(name)
            .expect("the trigger is painted")
            .origin;
        cx.simulate_mouse_move(corner + point(px(3.), px(3.)), None, Modifiers::default());
        draw(cx);
        wait(cx, LONG);
    }

    /// Opens the popup of the trigger named `name` with `open`, moves the
    /// pointer away and back, closes it, and does the same again. The popup
    /// is open while an element named `surface` is painted.
    fn assert_no_tooltip_while_open(
        name: &'static str,
        surface: &'static str,
        open: impl FnOnce(Point<Pixels>, &mut VisualTestContext),
        cx: &mut VisualTestContext,
    ) {
        let center = point_at(name, cx);
        wait(cx, LONG);
        assert!(
            shows_tooltip_of(name, cx),
            "a closed trigger shows its tooltip"
        );

        open(center, cx);
        draw(cx);
        assert!(cx.debug_bounds(surface).is_some(), "the popup opens");
        assert!(!painted(cx), "opening the popup hides the tooltip");

        leave_and_return(name, cx);
        assert!(cx.debug_bounds(surface).is_some(), "the popup stays open");
        assert!(
            !painted(cx),
            "the pointer coming back to the trigger shows no tooltip over its popup"
        );

        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(
            cx.debug_bounds(surface).is_none(),
            "escape closes the popup"
        );

        leave_and_return(name, cx);
        assert!(
            shows_tooltip_of(name, cx),
            "once closed, the trigger shows its tooltip again"
        );
    }

    #[gpui::test]
    fn a_button_shows_no_tooltip_while_its_dropdown_menu_is_open(cx: &mut TestAppContext) {
        let cx = triggers(cx);
        assert_no_tooltip_while_open(
            "menu",
            "item",
            |center, cx| cx.simulate_click(center, Modifiers::default()),
            cx,
        );
    }

    #[gpui::test]
    fn a_button_shows_no_tooltip_while_its_popover_is_open(cx: &mut TestAppContext) {
        let cx = triggers(cx);
        assert_no_tooltip_while_open(
            "usage",
            "inside",
            |center, cx| cx.simulate_click(center, Modifiers::default()),
            cx,
        );
    }

    /// A right click leaves the tooltip up until the menu opens.
    #[gpui::test]
    fn an_element_shows_no_tooltip_while_its_context_menu_is_open(cx: &mut TestAppContext) {
        let cx = triggers(cx);
        assert_no_tooltip_while_open(
            "row",
            "item",
            |center, cx| {
                cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
                cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
                draw(cx);
            },
            cx,
        );
    }

    #[gpui::test]
    fn tooltips_inside_an_open_popover_still_show(cx: &mut TestAppContext) {
        let cx = triggers(cx);
        let usage = point_at("usage", cx);
        cx.simulate_click(usage, Modifiers::default());
        draw(cx);

        point_at("inside", cx);
        wait(cx, LONG);
        assert!(shows_tooltip_of("inside", cx));
    }
}
