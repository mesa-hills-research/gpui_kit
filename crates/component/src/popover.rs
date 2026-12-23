use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, Bounds, Context, DefiniteLength, Div,
    ElementId, FocusHandle, InteractiveElement as _, IntoElement, Length, MouseButton,
    ParentElement, PathBuilder, Pixels, Point, RenderOnce, SharedString, Stateful, StyleRefinement,
    Styled, Window, canvas, point, prelude::FluentBuilder as _, px,
};
use std::{cell::Cell, rc::Rc, time::Duration};

use crate::{ActiveTheme as _, ThemeStyled as _};
use crate::{
    RoleOverride, Selectable, Size, StyledExt as _,
    animation::ease_out_cubic,
    field_context::outside_field,
    styled::{popover_ring, popover_shadow},
    v_flex,
};
use gpui_base::Placement;
use gpui_base::Popover as BasePopover;
pub use gpui_base::PopoverState;
use gpui_base::TabStep;

pub(crate) fn init(_: &mut App) {}

/// How long a dropdown takes to settle into place after it opens.
///
/// Matches the 150ms duration of `animate-in` on shadcn/ui popups.
const DROPDOWN_ENTER_DURATION: Duration = Duration::from_millis(150);

/// Where a dropdown starts out, relative to where it comes to rest.
///
/// A negative offset starts above the resting position and slides the panel
/// down from the trigger's edge. In shadcn/ui this is
/// `data-[side=bottom]:slide-in-from-top-2`. The `2` means `0.5rem` or 8px at
/// the default root size.
const DROPDOWN_ENTER_OFFSET: Pixels = px(-8.);

/// The least space between a popover and the window's edge.
const WINDOW_MARGIN: Pixels = px(8.);

/// Moves the focus with Tab as long as it stays in the popup. Returns whether it did.
pub(crate) fn tab_in_popup(
    popup_focus: &FocusHandle,
    step: TabStep,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let before = window.focused(cx);
    step.go(window, cx);
    let stays = popup_focus.contains_focused(window, cx);
    if stays {
        gpui_base::tell_reached_by_tab(before, window, cx);
    }
    stays
}

/// The space between a dropdown and its trigger.
fn dropdown_gap(cx: &App) -> Pixels {
    // A joined panel touches the trigger, on either side of it.
    if cx.theme().is_connected() {
        px(0.)
    } else {
        px(6.)
    }
}

/// Limits the greatest height `max` of a list in a dropdown, so that the dropdown neither covers its
/// trigger nor leaves the window. `rest` is the height of the dropdown's other parts. One row always
/// shows, if need be over the trigger.
pub(crate) fn dropdown_list_height(
    max: Length,
    trigger: Bounds<Pixels>,
    rest: Pixels,
    size: Size,
    window: &Window,
    cx: &App,
) -> Length {
    let room = gpui_base::popup_room(trigger, dropdown_gap(cx), WINDOW_MARGIN, window).height;
    let row = match size {
        Size::Large => 3.,
        _ => 2.5,
    };
    let room = (room - rest).max(window.rem_size() * row);
    match max {
        Length::Auto => room.into(),
        Length::Definite(DefiniteLength::Absolute(max)) => {
            max.to_pixels(window.rem_size()).min(room).into()
        }
        Length::Definite(DefiniteLength::Fraction(_)) => max,
    }
}

fn dropdown_positioner(bounds: Bounds<Pixels>, cx: &App) -> gpui_base::Positioner {
    gpui_base::Positioner::side(bounds)
        .placement(gpui_base::Placement::Bottom)
        .align(gpui_base::Align::Start)
        .offset(dropdown_gap(cx))
        .margin(WINDOW_MARGIN)
}

/// Positions a dropdown surface under its trigger and animates it in.
///
/// Select, Combobox, and DatePicker share this opening animation from
/// shadcn/ui. Over 150ms the panel fades in from transparent and slides the
/// last 8px from the trigger's edge. An ease-out curve slows it as it reaches
/// its final position.
///
/// Pass the panel with [`ThemeStyled::popover_style`] as `surface`, not a
/// wrapper. GPUI derives the shadow's shape from the element that carries it. A
/// wrapper of a different size would misalign the shadow.
///
/// # Why the shadow is animated too
///
/// GPUI applies `opacity` to each primitive's alpha instead of compositing the
/// subtree and fading it as a group. The shader cuts the element out of `inset`
/// shadows only. A drop shadow is a full blurred rectangle behind the element,
/// so it can show through a translucent panel during the fade.
///
/// Scale shadow opacity by the cube of the fade progress. The shadow stays
/// faint until the panel can hide it. At rest, the panel gets the same
/// [`popover_shadow`] as other popups.
///
/// # Departures from shadcn
///
/// - shadcn also scales the panel up from 95% (`zoom-in-95`). Only images and
///   SVGs accept a `TransformationMatrix` in GPUI. We can't scale a whole
///   subtree, so we use just the fade and slide.
/// - The dropdown disappears in the same frame that `open` changes to false. An
///   exit animation would require keeping it mounted longer and changing how
///   each component tracks `open`.
/// - The panel always slides down from above. [`gpui_base::Positioner`] chooses
///   the side during layout without reporting it back. If there's too little
///   room below the trigger, the panel appears above it and slides toward it
///   instead of away. The slide still covers 8px in 150ms.
///
/// When the system requests reduced motion, GPUI applies the final animation
/// value on the first frame.
pub(crate) fn dropdown_popup(
    id: impl Into<ElementId>,
    bounds: Bounds<Pixels>,
    surface: impl IntoElement + Styled + 'static,
    cx: &App,
) -> gpui_base::Positioner {
    if cx.theme().is_connected() {
        return dropdown_positioner(bounds, cx).child(outside_field(surface));
    }
    let travel: f32 = DROPDOWN_ENTER_OFFSET.into();
    // Read this now because the animation outlives `cx`.
    let ring = popover_ring(cx);

    dropdown_positioner(bounds, cx).child(outside_field(surface.with_animation(
        id,
        Animation::new(DROPDOWN_ENTER_DURATION).with_easing(ease_out_cubic),
        move |surface, delta| {
            surface
                .top(px(travel * (1. - delta)))
                .opacity(delta)
                .shadow(popover_shadow(ring, delta * delta * delta))
        },
    )))
}

/// A popover element that can be triggered by a button or any other element.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    style: StyleRefinement,
    anchor: Anchor,
    offset: Option<Pixels>,
    arrow: bool,
    joined: bool,
    /// Where to keep the side the open popover is on.
    side: Option<Rc<Cell<Option<Placement>>>>,
    default_open: bool,
    open: Option<bool>,
    tracked_focus_handle: Option<FocusHandle>,
    trigger: Option<Box<dyn FnOnce(bool, &Window, &App) -> AnyElement + 'static>>,
    content: Option<
        Rc<
            dyn Fn(&mut PopoverState, &mut Window, &mut Context<PopoverState>) -> AnyElement
                + 'static,
        >,
    >,
    children: Vec<AnyElement>,
    /// Style for the trigger container, the element laid out in the parent
    /// and measured to anchor the popup.
    trigger_style: Option<StyleRefinement>,
    mouse_button: MouseButton,
    appearance: bool,
    overlay_closable: bool,
    role: RoleOverride,
    accessibility_label: Option<SharedString>,
    on_open_change: Option<Rc<dyn Fn(&bool, &mut Window, &mut App)>>,
}

impl Popover {
    /// Create a new Popover with `view` mode.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            anchor: Anchor::TopLeft,
            offset: None,
            arrow: false,
            joined: false,
            side: None,
            trigger: None,
            trigger_style: None,
            content: None,
            tracked_focus_handle: None,
            children: vec![],
            mouse_button: MouseButton::Left,
            appearance: true,
            overlay_closable: true,
            role: RoleOverride::default(),
            accessibility_label: None,
            default_open: false,
            open: None,
            on_open_change: None,
        }
    }

    /// Set the anchor corner of the popover, default is [`Anchor::TopLeft`].
    ///
    /// The anchor is a corner of the popover, not the trigger. `TopLeft` opens
    /// below the trigger and aligns the left edges. `BottomRight` opens above
    /// it and aligns the right edges. A popover that doesn't fit there opens on
    /// the opposite side if there's more room.
    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.anchor = anchor.into();
        self
    }

    /// Sets the gap between the trigger and the surface or arrow tip. Defaults
    /// to 0.25rem.
    pub fn offset(mut self, offset: impl Into<Pixels>) -> Self {
        self.offset = Some(offset.into());
        self
    }

    /// Show an arrow pointing toward the trigger. Default is `false`.
    /// Follows the anchor, with its base inset to avoid rounded corners.
    /// Uses the surface background, falling back to the theme's popover color.
    pub fn arrow(mut self, arrow: bool) -> Self {
        self.arrow = arrow;
        self
    }

    /// Set the mouse button to trigger the popover, default is `MouseButton::Left`.
    pub fn mouse_button(mut self, mouse_button: MouseButton) -> Self {
        self.mouse_button = mouse_button;
        self
    }

    pub(crate) fn joined(mut self, trigger_width: Pixels) -> Self {
        self.joined = true;
        self.offset(px(0.)).min_w(trigger_width)
    }

    /// Keeps the side the popover is on in `side`, and draws the window again
    /// when it changes.
    pub(crate) fn track_side(mut self, side: Rc<Cell<Option<Placement>>>) -> Self {
        self.side = Some(side);
        self
    }

    /// Set the trigger element of the popover.
    pub fn trigger<T>(self, trigger: T) -> Self
    where
        T: Selectable + IntoElement + 'static,
    {
        self.trigger_with(move |is_open, _, _| {
            let open = trigger.is_open();
            trigger.open(open || is_open).into_any_element()
        })
    }

    pub(crate) fn trigger_with(
        mut self,
        trigger: impl FnOnce(bool, &Window, &App) -> AnyElement + 'static,
    ) -> Self {
        self.trigger = Some(Box::new(trigger));
        self
    }

    /// Set the default open state of the popover, default is `false`.
    ///
    /// This is only used to initialize the open state of the popover.
    ///
    /// `open` overrides this setting.
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Force set the open state of the popover.
    ///
    /// If this is set, the popover will be controlled by this value.
    ///
    /// You must pair `open` with `on_open_change` to handle state changes.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Add a callback to be called when the open state changes.
    ///
    /// The first `&bool` parameter is the **new open state**.
    ///
    /// This is useful when using the `open` method to control the popover state.
    pub fn on_open_change<F>(mut self, callback: F) -> Self
    where
        F: Fn(&bool, &mut Window, &mut App) + 'static,
    {
        self.on_open_change = Some(Rc::new(callback));
        self
    }

    /// Set the style for the trigger container.
    ///
    /// The container is the element laid out in the parent and measured to
    /// anchor the popup, so this is where `w_full` or `flex_1` must go for the
    /// trigger to fill its slot.
    pub fn trigger_style(mut self, style: StyleRefinement) -> Self {
        self.trigger_style = Some(style);
        self
    }

    /// Sets the name a screen reader announces when the popover opens.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Sets the role of the content. `None` is for content that has its own, such as a menu.
    pub(crate) fn role(mut self, role: impl Into<RoleOverride>) -> Self {
        self.role = role.into();
        self
    }

    /// Set whether clicking outside the popover will dismiss it, default is `true`.
    pub fn overlay_closable(mut self, closable: bool) -> Self {
        self.overlay_closable = closable;
        self
    }

    /// Set the content builder for content of the Popover.
    ///
    /// This callback will called every time on render the popover.
    /// So, you should avoid creating new elements or entities in the content closure.
    pub fn content<F, E>(mut self, content: F) -> Self
    where
        E: IntoElement,
        F: Fn(&mut PopoverState, &mut Window, &mut Context<PopoverState>) -> E + 'static,
    {
        self.content = Some(Rc::new(move |state, window, cx| {
            content(state, window, cx).into_any_element()
        }));
        self
    }

    /// Set whether the popover no style, default is `false`.
    ///
    /// If no style:
    ///
    /// - The popover will not have a bg, border, shadow, or padding.
    /// - The click out of the popover will not dismiss it.
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    /// Bind the focus handle to receive focus when the popover is opened.
    /// If you not set this, a new focus handle will be created for the popover to
    ///
    /// If popover is opened, the focus will be moved to the focus handle. A screen reader hears of it
    /// only if something in the popover tracks the handle and has a role, as a list or a field does.
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.tracked_focus_handle = Some(handle.clone());
        self
    }
}

impl ParentElement for Popover {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Popover {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Popover {
    pub(crate) fn render_popover_content(
        anchor: Anchor,
        appearance: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        v_flex()
            .id("content")
            .occlude()
            .tab_group()
            .when(appearance, |this| this.popover_style(cx).p_3())
            .map(|this| match anchor {
                Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight => this.top_1(),
                Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => this.bottom_1(),
                Anchor::LeftCenter | Anchor::RightCenter => this.top_1(), // Fallback for centered
            })
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let anchor = self.anchor;
        let arrow_size = if self.arrow {
            window.rem_size() * 0.375
        } else {
            px(0.)
        };
        let offset = self.offset.unwrap_or(window.rem_size() * 0.25) + arrow_size;
        let resolved = Rc::new(Cell::new(None));
        let arrow_position = resolved.clone();
        let arrow = self.arrow;
        let joined = self.joined;
        let background = self
            .style
            .background
            .as_ref()
            .and_then(gpui::Fill::color)
            .unwrap_or_else(|| cx.theme().popover.into());
        let ring = popover_ring(cx);
        let radius = cx.theme().radius;
        let appearance = self.appearance;
        let style = self.style;
        let children = self.children;
        let content = self.content;
        let trigger_style = self.trigger_style;
        let side = self.side;
        let tracks_side = side.is_some();
        let side_changed = Rc::new(Cell::new(false));
        let redraws = side_changed.clone();

        BasePopover::new(self.id)
            .anchor(self.anchor)
            .offset(offset)
            .on_position(move |position, trigger| {
                resolved.set(position.placement.map(|side| (side, trigger)));
                if let Some(side) = &side
                    && side.replace(position.placement) != position.placement
                {
                    side_changed.set(true);
                }
            })
            .mouse_button(self.mouse_button)
            .default_open(self.default_open)
            .overlay_closable(self.overlay_closable)
            .role(self.role)
            .when_some(self.accessibility_label, |this, label| {
                this.accessibility_label(label)
            })
            .content(move |state, window, cx| {
                // A long line wraps before it leaves the window.
                let max_width =
                    gpui_base::popup_room(Bounds::default(), px(0.), WINDOW_MARGIN, window).width;
                let content = v_flex()
                    .max_w(max_width)
                    .id("content")
                    .occlude()
                    .tab_group()
                    .when(appearance, |this| this.popover_style(cx).p_3())
                    .when_some(content, |this, content| {
                        this.child((content)(state, window, cx))
                    })
                    .children(children)
                    .refine_style(&style)
                    .when(tracks_side, |this| {
                        this.child(
                            canvas(
                                |_, _, _| {},
                                move |_, _, window, _| {
                                    if redraws.get() {
                                        window.on_next_frame(|window, _| window.refresh());
                                    }
                                },
                            )
                            .absolute()
                            .size_0(),
                        )
                    })
                    .when(arrow || joined, |this| {
                        this.child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    let Some((side, trigger)) = arrow_position.get() else {
                                        return;
                                    };
                                    let target = arrow_target(anchor, side, trigger);
                                    if joined {
                                        window.paint_quad(gpui::fill(
                                            dropdown_join(bounds, trigger, side),
                                            background,
                                        ));
                                        return;
                                    }
                                    let trigger = Bounds::new(target, gpui::size(px(0.), px(0.)));
                                    let points =
                                        arrow_points(bounds, trigger, side, arrow_size, radius);
                                    let mut fill = PathBuilder::fill();
                                    fill.move_to(points[0]);
                                    fill.line_to(points[1]);
                                    fill.line_to(points[2]);
                                    fill.close();
                                    if let Ok(path) = fill.build() {
                                        window.paint_path(path, background);
                                    }
                                    // The triangle ends exactly at the surface edge.
                                    // Cover the ring and the antialiased base on both
                                    // sides of that edge before drawing its two slopes.
                                    window.paint_quad(gpui::fill(
                                        arrow_join_bounds(points, side, px(1.)),
                                        background,
                                    ));
                                    if appearance {
                                        let mut outline = PathBuilder::stroke(px(1.));
                                        outline.move_to(points[0]);
                                        outline.line_to(points[1]);
                                        outline.line_to(points[2]);
                                        if let Ok(path) = outline.build() {
                                            window.paint_path(path, ring);
                                        }
                                    }
                                },
                            )
                            .absolute()
                            .inset_0()
                            .size_full(),
                        )
                    });
                outside_field(content)
            })
            .when_some(self.trigger, |this, trigger| this.trigger_with(trigger))
            .when_some(trigger_style, |this, style| this.refine_style(&style))
            .when_some(self.open, |this, open| this.open(open))
            .when_some(self.tracked_focus_handle, |this, handle| {
                this.track_focus(&handle)
            })
            .when_some(self.on_open_change, |this, callback| {
                this.on_open_change(move |open, window, cx| callback(open, window, cx))
            })
            .into_any_element()
    }
}

/// Covers the two hairlines only where the trigger and panel meet. The rest
/// of a wider menu keeps its outline.
fn dropdown_join(
    panel: Bounds<Pixels>,
    trigger: Bounds<Pixels>,
    side: Placement,
) -> Bounds<Pixels> {
    let stroke = px(1.);
    if side.is_horizontal() {
        let x = if side == Placement::Right {
            panel.left()
        } else {
            panel.right()
        };
        Bounds::from_corners(
            point(x - stroke, panel.top().max(trigger.top()) + stroke),
            point(x + stroke, panel.bottom().min(trigger.bottom()) - stroke),
        )
    } else {
        let y = if side == Placement::Bottom {
            panel.top()
        } else {
            panel.bottom()
        };
        Bounds::from_corners(
            point(panel.left().max(trigger.left()) + stroke, y - stroke),
            point(panel.right().min(trigger.right()) - stroke, y + stroke),
        )
    }
}

/// The arrow follows the named anchor instead of always aiming at trigger center.
fn arrow_target(anchor: Anchor, side: Placement, trigger: Bounds<Pixels>) -> Point<Pixels> {
    let x = match anchor {
        Anchor::TopLeft | Anchor::BottomLeft => trigger.left(),
        Anchor::TopRight | Anchor::BottomRight => trigger.right(),
        _ => trigger.center().x,
    };
    match side {
        Placement::Bottom => point(x, trigger.bottom()),
        Placement::Top => point(x, trigger.top()),
        Placement::Right => trigger.right_center(),
        Placement::Left => trigger.left_center(),
    }
}

/// Clamp the arrow base clear of rounded corners while aiming at the trigger.
fn arrow_points(
    surface: Bounds<Pixels>,
    trigger: Bounds<Pixels>,
    side: Placement,
    depth: Pixels,
    radius: Pixels,
) -> [Point<Pixels>; 3] {
    let horizontal = side.is_horizontal();
    let (start, end, target) = if horizontal {
        (surface.top(), surface.bottom(), trigger.center().y)
    } else {
        (surface.left(), surface.right(), trigger.center().x)
    };
    let half = depth.min((end - start) * 0.5);
    let inset = (radius + half).min((end - start) * 0.5);
    let center = target.clamp(start + inset, end - inset);
    match side {
        Placement::Bottom => [
            point(center - half, surface.top()),
            point(center, surface.top() - depth),
            point(center + half, surface.top()),
        ],
        Placement::Top => [
            point(center - half, surface.bottom()),
            point(center, surface.bottom() + depth),
            point(center + half, surface.bottom()),
        ],
        Placement::Right => [
            point(surface.left(), center - half),
            point(surface.left() - depth, center),
            point(surface.left(), center + half),
        ],
        Placement::Left => [
            point(surface.right(), center - half),
            point(surface.right() + depth, center),
            point(surface.right(), center + half),
        ],
    }
}

fn arrow_join_bounds(
    points: [Point<Pixels>; 3],
    side: Placement,
    stroke: Pixels,
) -> Bounds<Pixels> {
    // Inset by the stroke width so the patch remains inside the triangle's
    // slopes at the outer edge of the ring, including on very small surfaces.
    if side.is_horizontal() {
        let inset = stroke.min((points[2].y - points[0].y) * 0.5);
        Bounds::from_corners(
            point(points[0].x - stroke, points[0].y + inset),
            point(points[2].x + stroke, points[2].y - inset),
        )
    } else {
        let inset = stroke.min((points[2].x - points[0].x) * 0.5);
        Bounds::from_corners(
            point(points[0].x + inset, points[0].y - stroke),
            point(points[2].x - inset, points[2].y + stroke),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{button::Button, h_flex, theme::Theme};
    use gpui::{Bounds, Context, MouseButton, Point, Render, div, point, px, size};
    use gpui_base::Popup as BasePopup;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn a_wider_menu_keeps_the_outline_beyond_its_trigger() {
        let panel = Bounds::new(point(px(12.), px(36.)), size(px(240.), px(100.)));
        let trigger = Bounds::new(point(px(152.), px(4.)), size(px(100.), px(32.)));
        let join = dropdown_join(panel, trigger, Placement::Bottom);
        assert_eq!(join.left(), trigger.left() + px(1.));
        assert_eq!(join.right(), panel.right() - px(1.));
        assert_eq!(join.top(), trigger.bottom() - px(1.));
        assert_eq!(join.bottom(), panel.top() + px(1.));
    }

    #[test]
    fn test_popover_builder_chaining() {
        let popover = Popover::new("test")
            .anchor(Anchor::BottomCenter)
            .mouse_button(MouseButton::Right)
            .default_open(true)
            .appearance(false)
            .overlay_closable(false);

        assert_eq!(popover.anchor, Anchor::BottomCenter);
        assert_eq!(popover.mouse_button, MouseButton::Right);
        assert!(popover.default_open);
        assert!(!popover.appearance);
        assert!(!popover.overlay_closable);
    }

    #[test]
    fn test_resolved_corner_top_positions() {
        use gpui::px;

        let bounds = Bounds {
            origin: Point {
                x: px(100.),
                y: px(100.),
            },
            size: gpui::Size {
                width: px(200.),
                height: px(50.),
            },
        };

        let pos = BasePopup::resolved_corner(Anchor::TopLeft, bounds);
        assert_eq!(pos.x, px(100.));
        assert_eq!(pos.y, px(100.));

        let pos = BasePopup::resolved_corner(Anchor::TopCenter, bounds);
        assert_eq!(pos.x, px(200.));
        assert_eq!(pos.y, px(100.));

        let pos = BasePopup::resolved_corner(Anchor::TopRight, bounds);
        assert_eq!(pos.x, px(300.));
        assert_eq!(pos.y, px(100.));

        let pos = BasePopup::resolved_corner(Anchor::BottomLeft, bounds);
        assert_eq!(pos.x, px(100.));
        assert_eq!(pos.y, px(50.));

        let pos = BasePopup::resolved_corner(Anchor::BottomCenter, bounds);
        assert_eq!(pos.x, px(200.));
        assert_eq!(pos.y, px(50.));

        let pos = BasePopup::resolved_corner(Anchor::BottomRight, bounds);
        assert_eq!(pos.x, px(300.));
        assert_eq!(pos.y, px(50.));
    }

    struct PopoverHarness {
        changes: Rc<RefCell<Vec<bool>>>,
    }

    struct AnchorHarness {
        anchor: Anchor,
        offset: Option<Pixels>,
        origin: Point<Pixels>,
        arrow: bool,
    }

    impl Render for AnchorHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .absolute()
                    .left(self.origin.x)
                    .top(self.origin.y)
                    .child(
                        Popover::new("positioned-popover")
                            .default_open(true)
                            .appearance(false)
                            .arrow(self.arrow)
                            .anchor(self.anchor)
                            .when_some(self.offset, |this, gap| this.offset(gap))
                            .trigger(Button::new("positioned-trigger").size(px(40.)))
                            .child(
                                div()
                                    .debug_selector(|| "positioned-content".into())
                                    .size(px(60.)),
                            ),
                    ),
            )
        }
    }

    #[gpui::test]
    fn anchor_and_offset_position_the_surface_on_each_trigger_edge(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let (view, window) = cx.add_window_view(|_, _| AnchorHarness {
            anchor: Anchor::TopLeft,
            offset: None,
            origin: point(px(200.), px(200.)),
            arrow: false,
        });
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.update(|window, cx| window.draw(cx).clear(cx));
        // Legacy TopLeft means below the trigger, including the default 0.25rem gap.
        let legacy = window.debug_bounds("positioned-content").unwrap();
        assert_eq!(legacy.left(), px(200.));
        assert_eq!(legacy.top(), px(244.));

        for (side, x, y) in [
            (Anchor::BottomLeft, 200., 128.),
            (Anchor::BottomCenter, 190., 128.),
            (Anchor::BottomRight, 180., 128.),
            (Anchor::TopLeft, 200., 252.),
            (Anchor::TopCenter, 190., 252.),
            (Anchor::TopRight, 180., 252.),
            (Anchor::RightCenter, 128., 190.),
            (Anchor::LeftCenter, 252., 190.),
        ] {
            window.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.anchor = side;
                    view.offset = Some(px(12.));
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
            assert_eq!(
                window.debug_bounds("positioned-content").unwrap().origin,
                point(px(x), px(y)),
                "{side:?}"
            );
        }
        // Current-frame trigger bounds must be used after the owner moves.
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.origin = point(px(260.), px(240.));
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            window.debug_bounds("positioned-content").unwrap().origin,
            point(px(312.), px(230.))
        );
    }

    struct TriggerStyleHarness {
        styled: bool,
    }

    impl Render for TriggerStyleHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // Keep the trigger clear of the popup's window margin so the
            // content origin reflects only the trigger container's bounds.
            div().size_full().child(
                h_flex()
                    .absolute()
                    .left(px(100.))
                    .top(px(100.))
                    .w(px(200.))
                    .child(
                        Popover::new("trigger-style-popover")
                            .default_open(true)
                            .appearance(false)
                            .offset(px(0.))
                            .anchor(Anchor::TopRight)
                            .when(self.styled, |this| {
                                this.trigger_style(StyleRefinement::default().w_full())
                            })
                            .trigger(Button::new("styled-trigger").size(px(40.)))
                            .child(
                                div()
                                    .debug_selector(|| "styled-content".into())
                                    .size(px(20.)),
                            ),
                    ),
            )
        }
    }

    /// `trigger_style` styles the container the parent lays out and the popup
    /// is anchored to. Applied to anything nested inside it, `w_full` would
    /// resolve against a container that only wraps its content.
    #[gpui::test]
    fn trigger_style_is_applied_to_the_trigger_container(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let (view, window) = cx.add_window_view(|_, _| TriggerStyleHarness { styled: false });
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.update(|window, cx| window.draw(cx).clear(cx));
        // Without styling, the container fits the 40px trigger. The right edges
        // of the content and trigger should meet at 140px.
        assert_eq!(
            window.debug_bounds("styled-content").unwrap().origin,
            point(px(120.), px(140.))
        );

        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.styled = true;
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        window.update(|window, cx| window.draw(cx).clear(cx));
        // `w_full` stretches the container across the 200px row, and the popup
        // follows the container's right edge at 300px.
        assert_eq!(
            window.debug_bounds("styled-content").unwrap().origin,
            point(px(280.), px(140.))
        );
    }

    #[gpui::test]
    fn arrow_reserves_space_without_changing_anchor_alignment(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let (view, window) = cx.add_window_view(|_, _| AnchorHarness {
            anchor: Anchor::TopLeft,
            offset: Some(px(12.)),
            origin: point(px(200.), px(8.)),
            arrow: true,
        });
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.update(|window, cx| window.draw(cx).clear(cx));
        // Add the 12px gap and 6px arrow depth to the bottom edge at 48px.
        assert_eq!(
            window.debug_bounds("positioned-content").unwrap().origin,
            point(px(200.), px(66.))
        );
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.anchor = Anchor::TopRight;
                view.arrow = false;
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            window.debug_bounds("positioned-content").unwrap().origin,
            point(px(180.), px(60.))
        );
    }

    #[gpui::test]
    fn a_popover_without_room_flips_with_its_gap_and_arrow(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let (_, window) = cx.add_window_view(|_, _| AnchorHarness {
            anchor: Anchor::BottomCenter,
            offset: Some(px(12.)),
            origin: point(px(200.), px(8.)),
            arrow: true,
        });
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.update(|window, cx| window.draw(cx).clear(cx));
        // 8px above the trigger can't hold it. Below, it keeps the 12px gap and the 6px arrow.
        assert_eq!(
            window.debug_bounds("positioned-content").unwrap().top(),
            px(66.)
        );
    }

    #[test]
    fn arrow_alignment_uses_the_anchor_instead_of_trigger_center() {
        let trigger = Bounds::new(point(px(120.), px(120.)), size(px(40.), px(20.)));
        for (anchor, side, target) in [
            (
                Anchor::TopLeft,
                Placement::Bottom,
                point(px(120.), px(140.)),
            ),
            (
                Anchor::TopCenter,
                Placement::Bottom,
                point(px(140.), px(140.)),
            ),
            (
                Anchor::TopRight,
                Placement::Bottom,
                point(px(160.), px(140.)),
            ),
            (
                Anchor::BottomLeft,
                Placement::Top,
                point(px(120.), px(120.)),
            ),
            (
                Anchor::BottomCenter,
                Placement::Top,
                point(px(140.), px(120.)),
            ),
            (
                Anchor::BottomRight,
                Placement::Top,
                point(px(160.), px(120.)),
            ),
            (
                Anchor::LeftCenter,
                Placement::Right,
                point(px(160.), px(130.)),
            ),
            (
                Anchor::RightCenter,
                Placement::Left,
                point(px(120.), px(130.)),
            ),
        ] {
            assert_eq!(arrow_target(anchor, side, trigger), target);
        }
    }

    #[test]
    fn arrows_point_toward_the_trigger_on_every_resolved_side() {
        let surface = Bounds::new(point(px(100.), px(100.)), size(px(80.), px(60.)));
        for (side, trigger, tip) in [
            (
                Placement::Bottom,
                Bounds::new(point(px(120.), px(50.)), size(px(40.), px(20.))),
                point(px(140.), px(94.)),
            ),
            (
                Placement::Top,
                Bounds::new(point(px(120.), px(180.)), size(px(40.), px(20.))),
                point(px(140.), px(166.)),
            ),
            (
                Placement::Right,
                Bounds::new(point(px(40.), px(120.)), size(px(40.), px(20.))),
                point(px(94.), px(130.)),
            ),
            (
                Placement::Left,
                Bounds::new(point(px(200.), px(120.)), size(px(40.), px(20.))),
                point(px(186.), px(130.)),
            ),
        ] {
            assert_eq!(arrow_points(surface, trigger, side, px(6.), px(4.))[1], tip);
        }
        let clamped = arrow_points(
            surface,
            Bounds::new(point(px(0.), px(50.)), size(px(20.), px(20.))),
            Placement::Bottom,
            px(6.),
            px(4.),
        );
        assert_eq!(clamped[0], point(px(104.), px(100.)));
        assert_eq!(clamped[1], point(px(110.), px(94.)));
    }

    #[test]
    fn arrow_join_covers_both_sides_of_the_surface_edge() {
        let surface = Bounds::new(point(px(100.), px(100.)), size(px(80.), px(60.)));
        let trigger = Bounds::new(point(px(120.), px(120.)), size(px(40.), px(20.)));
        for (side, expected) in [
            (
                Placement::Bottom,
                Bounds::new(point(px(135.), px(99.)), size(px(10.), px(2.))),
            ),
            (
                Placement::Top,
                Bounds::new(point(px(135.), px(159.)), size(px(10.), px(2.))),
            ),
            (
                Placement::Right,
                Bounds::new(point(px(99.), px(125.)), size(px(2.), px(10.))),
            ),
            (
                Placement::Left,
                Bounds::new(point(px(179.), px(125.)), size(px(2.), px(10.))),
            ),
        ] {
            let points = arrow_points(surface, trigger, side, px(6.), px(4.));
            assert_eq!(arrow_join_bounds(points, side, px(1.)), expected);
        }
    }

    impl Render for PopoverHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let changes = self.changes.clone();
            Popover::new("runtime-popover")
                .trigger(Button::new("runtime-trigger").label("Open").size(px(100.)))
                .content(|_, _, _| {
                    div()
                        .debug_selector(|| "runtime-popover-content".into())
                        .size(px(40.))
                })
                .on_open_change(move |open, _, _| changes.borrow_mut().push(*open))
        }
    }

    #[gpui::test]
    fn pointer_open_and_outside_dismiss_use_the_base_popup_host(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_base::GlobalState::init(cx);
            cx.set_global(Theme::default());
            init(cx);
        });

        let changes = Rc::new(RefCell::new(Vec::new()));
        let (_, cx) = cx.add_window_view({
            let changes = changes.clone();
            move |_, _| PopoverHarness { changes }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_click(point(px(20.), px(20.)), Default::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("runtime-popover-content").is_some());

        cx.simulate_click(point(px(300.), px(300.)), Default::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("runtime-popover-content").is_none());
        // A change callback reports state transitions, not redundant dismissal
        // requests. The base host may see both paths, but only the first closes.
        assert_eq!(&*changes.borrow(), &[true, false]);
    }

    struct DefaultOpenHarness;

    impl Render for DefaultOpenHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            Popover::new("default-open-popover")
                .default_open(true)
                .trigger(Button::new("default-open-trigger").label("Open"))
                .child(
                    div()
                        .debug_selector(|| "default-open-content".into())
                        .size(px(40.)),
                )
        }
    }

    #[gpui::test]
    fn default_open_is_forwarded_to_the_base_popover(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_base::GlobalState::init(cx);
            cx.set_global(Theme::default());
            init(cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| DefaultOpenHarness);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("default-open-content").is_some());
    }

    struct Harness {
        open: bool,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().when(self.open, |this| {
                this.child(dropdown_popup(
                    "dropdown",
                    Bounds::new(point(px(0.), px(100.)), size(px(120.), px(30.))),
                    div().debug_selector(|| "surface".into()).size(px(50.)),
                    cx,
                ))
            })
        }
    }

    /// A dropdown that reused one animation key across opens would play its
    /// enter motion the first time and then appear already settled on every
    /// open after that. That is invisible in any single frame and easy to
    /// reintroduce by giving the animation a constant id, so it is pinned here.
    #[gpui::test]
    fn the_enter_motion_starts_over_every_time_the_dropdown_opens(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);
        let (view, window) = cx.add_window_view(|_, _| Harness { open: true });

        window.update(|window, cx| window.draw(cx).clear(cx));
        let opening = window.debug_bounds("surface").unwrap().origin;

        window.executor().advance_clock(DROPDOWN_ENTER_DURATION * 2);
        window.update(|window, cx| window.draw(cx).clear(cx));
        let settled = window.debug_bounds("surface").unwrap().origin;

        assert!(
            opening.y < settled.y,
            "the surface should slide down into place, from {opening:?} to {settled:?}",
        );

        for open in [false, true] {
            window.update(|window, cx| {
                view.update(cx, |this, cx| {
                    this.open = open;
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
        }

        let reopening = window.debug_bounds("surface").unwrap().origin;
        assert!(
            reopening.y < settled.y,
            "reopening should start the motion over at {opening:?} rather than showing a \
             settled surface, but the first frame was already at {reopening:?}",
        );
    }
}
