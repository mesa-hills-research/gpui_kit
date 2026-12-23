use std::{cell::Cell, rc::Rc};

use gpui::{
    AccessibleAction, AnyElement, App, Axis, Element, ElementId, Entity, FocusHandle,
    GlobalElementId, Hitbox, HitboxBehavior, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Orientation, ParentElement as _,
    Pixels, Point, Render, Role, SharedString, StatefulInteractiveElement, Styled as _, Window,
    accesskit::ActionData, div, prelude::FluentBuilder as _, px,
};

use crate::{AxisExt as _, TestSupportExt as _, theme::ActiveTheme as _};

pub(crate) const HANDLE_PADDING: Pixels = px(4.);
pub(crate) const HANDLE_SIZE: Pixels = px(1.);

/// Create a resize handle for a resizable panel.
#[doc(hidden)]
pub fn resize_handle<T: 'static, E: 'static + Render>(
    id: impl Into<ElementId>,
    axis: Axis,
) -> ResizeHandle<T, E> {
    ResizeHandle::new(id, axis)
}

/// Draws the visible part of a resize handle.
///
/// Returning `None` keeps the built-in line, so a renderer can override some
/// handles and leave the rest alone.
pub type ResizeHandleRenderer =
    Rc<dyn Fn(&ResizeHandleContext, &mut Window, &mut App) -> Option<AnyElement>>;

/// What a [`ResizeHandleRenderer`] is told about the handle it is drawing.
///
/// The handle controls the hit area, cursor, and drag behavior. The renderer
/// draws only the contents.
pub struct ResizeHandleContext {
    axis: Axis,
    edge: Option<HandleEdge>,
    state: ResizeHandleState,
    is_focus_visible: bool,
}

impl ResizeHandleContext {
    /// Returns the resize axis. A vertical divider between side-by-side panels
    /// uses `Horizontal`.
    pub fn axis(&self) -> Axis {
        self.axis
    }

    /// The edge of its container this handle hugs, or `None` for a handle
    /// straddling the boundary it resizes.
    ///
    /// At a container edge, the line occupies the outermost pixel. Anything
    /// centred on that line crosses the boundary. See [`HandleEdge`] for how
    /// the container handles the overlap.
    pub fn edge(&self) -> Option<HandleEdge> {
        self.edge
    }

    /// Whether the pointer currently owns this handle.
    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    /// Whether the handle has the focus and shows it, because a key brought it there.
    pub fn is_focus_visible(&self) -> bool {
        self.is_focus_visible
    }

    /// How far the pointer has gone with this handle.
    pub fn state(&self) -> ResizeHandleState {
        self.state
    }
}

/// How far the pointer has gone with a resize handle.
///
/// A drag takes the pointer out of the handle's own band within a pixel or
/// two, so GPUI's hover reads false for most of a drag and cannot stand in for
/// `Dragging`. Base tracks the progression instead, and a renderer reads it
/// through [`ResizeHandleContext::state`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResizeHandleState {
    /// The pointer is somewhere else.
    #[default]
    Idle,
    /// The pointer is over the handle's band.
    Hovered,
    /// The pointer went down on the handle and has not moved since.
    Pressed,
    /// The handle is being dragged.
    Dragging,
}

impl ResizeHandleState {
    /// Whether the pointer owns the handle -- pressed on it, or dragging it.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Pressed | Self::Dragging)
    }
}

/// Which edge of its own container a handle hugs.
///
/// By default, half the handle's drag area lies on each side of the boundary.
/// This works for a divider between panels in a group. At a dock edge,
/// [`dock_frame`] clips both painting and hit-testing to the dock. The outer
/// half of the handle would be invisible and unreachable. Specifying the edge
/// puts the whole drag area inside the dock.
///
/// The hairline stays on the boundary in the container's outermost pixel, next
/// to the neighbouring content. Moving it even one pixel inward would expose
/// the container beyond the line on one side or leave a gap on the other.
///
/// A thicker indicator centred on the hairline extends past the boundary. The
/// container clips the outer half unless the renderer defers that part. Defer
/// only the overhang. Deferred elements paint after the entire tree and no
/// priority guarantees a position beneath the application's own deferred
/// content. Deferring the whole line could draw it across a default-priority
/// popover from an earlier panel.
///
/// Use [`ResizeHandleContext::edge`] to find the edge being drawn.
///
/// [`dock_frame`]: crate::dock::dock_frame
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleEdge {
    /// The start of the axis. This is the container's left edge for a
    /// horizontal handle or top edge for a vertical handle.
    Leading,
    /// Where the axis ends.
    Trailing,
}

#[doc(hidden)]
pub struct ResizeHandle<T: 'static, E: 'static + Render> {
    id: ElementId,
    axis: Axis,
    drag_value: Option<Rc<T>>,
    edge: Option<HandleEdge>,
    on_drag: Option<Rc<dyn Fn(&Point<Pixels>, &mut Window, &mut App) -> Entity<E>>>,
    appearance: Option<ResizeHandleRenderer>,
    separator: Option<HandleSeparator>,
}

/// What lets the keyboard and screen readers move a handle between two panels.
#[doc(hidden)]
pub struct HandleSeparator {
    pub focus_handle: FocusHandle,
    pub label: SharedString,
    /// Where it is, and the ends of its way, in percent of the group.
    pub reach: [f64; 3],
    pub on_key: Rc<dyn Fn(HandleKey, &mut Window, &mut App)>,
}

/// What a key or a screen reader does with a handle.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HandleKey {
    /// To the left or up.
    Back,
    /// To the right or down.
    On,
    ToStart,
    ToEnd,
    /// The key is up again.
    Released,
}

impl HandleKey {
    fn new(event: &KeyDownEvent, axis: Axis) -> Option<Self> {
        if event.keystroke.modifiers.modified() {
            return None;
        }
        Some(match (event.keystroke.key.as_str(), axis) {
            ("left", Axis::Horizontal) | ("up", Axis::Vertical) => Self::Back,
            ("right", Axis::Horizontal) | ("down", Axis::Vertical) => Self::On,
            ("home", _) => Self::ToStart,
            ("end", _) => Self::ToEnd,
            _ => return None,
        })
    }
}

impl<T: 'static, E: 'static + Render> ResizeHandle<T, E> {
    fn new(id: impl Into<ElementId>, axis: Axis) -> Self {
        let id = id.into();
        Self {
            id: id.clone(),
            on_drag: None,
            drag_value: None,
            edge: None,
            appearance: None,
            separator: None,
            axis,
        }
    }

    /// Hand the painted part of this handle to `appearance`.
    pub fn with_appearance(mut self, appearance: ResizeHandleRenderer) -> Self {
        self.appearance = Some(appearance);
        self
    }

    /// Makes the handle a tab stop that the arrows, Home, and End move, and says where it is.
    pub fn separator(mut self, separator: HandleSeparator) -> Self {
        self.separator = Some(separator);
        self
    }

    /// Starts a drag with `value`. `f` hears where in the window the press was.
    pub fn on_drag(
        mut self,
        value: T,
        f: impl Fn(Rc<T>, &Point<Pixels>, &mut Window, &mut App) -> Entity<E> + 'static,
    ) -> Self {
        let value = Rc::new(value);
        self.drag_value = Some(value.clone());
        self.on_drag = Some(Rc::new(move |p, window, cx| {
            f(value.clone(), p, window, cx)
        }));
        self
    }

    /// Keep the whole handle inside its container, hugging `edge`, instead of
    /// straddling the boundary it resizes.
    pub fn inside(mut self, edge: HandleEdge) -> Self {
        self.edge = Some(edge);
        self
    }
}

/// One handle's [`ResizeHandleState`], shared between the element and the
/// mouse listeners it registers.
///
/// `with_element_state` returns a clone. Cloning a bare `Cell` would give the
/// listener a private copy, leaving the stored state `Idle` and `is_active`
/// false. Share the cell through `Rc`.
#[derive(Default, Debug, Clone)]
struct SharedHandleState {
    state: Rc<Cell<ResizeHandleState>>,
    /// Where the last press was. A drag begins a little later, when the pointer has moved.
    pressed_at: Rc<Cell<Point<Pixels>>>,
}

impl SharedHandleState {
    fn get(&self) -> ResizeHandleState {
        self.state.get()
    }

    /// Reports whether the state actually changed, so a listener repaints the
    /// window only when there is something new to paint.
    fn set(&self, state: ResizeHandleState) -> bool {
        let changed = self.state.get() != state;
        self.state.set(state);
        changed
    }
}

impl<T: 'static, E: 'static + Render> IntoElement for ResizeHandle<T, E> {
    type Element = ResizeHandle<T, E>;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl<T: 'static, E: 'static + Render> Element for ResizeHandle<T, E> {
    type RequestLayoutState = AnyElement;
    /// The band's own hitbox, so the listeners in `paint` can ask whether the
    /// pointer is really on the handle rather than merely within its bounds.
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let neg_offset = -HANDLE_PADDING;
        let axis = self.axis;
        let edge = self.edge;
        // Include the padding in the band's extent. With border-box sizing,
        // omitting it leaves no room for the hairline and pushes the line into
        // the padding.
        let hug_extent = HANDLE_SIZE + HANDLE_PADDING;
        let straddle_extent = HANDLE_SIZE + HANDLE_PADDING * 2.;

        window.with_element_state(id.unwrap(), |state, window| {
            let state: SharedHandleState = state.unwrap_or_default();

            let is_focus_visible = self.separator.as_ref().is_some_and(|separator| {
                crate::last_press_was_key(window, cx) && separator.focus_handle.is_focused(window)
            });
            let bg_color = handle_color(&cx.theme(), state.get().is_active() || is_focus_visible);

            let mut el = div()
                .id(self.id.clone())
                .test_support()
                .when_some(self.separator.take(), |this, separator| {
                    separate(this, axis, separator)
                })
                .occlude()
                .absolute()
                .flex_shrink_0()
                .group("handle")
                .when_some(self.on_drag.clone(), |this, on_drag| {
                    let pressed_at = state.pressed_at.clone();
                    this.on_drag(self.drag_value.clone().unwrap(), move |_, _, window, cx| {
                        crate::drag_adjusts(cx);
                        on_drag(&pressed_at.get(), window, cx)
                    })
                })
                .map(|this| match (edge, axis) {
                    // Keep the whole band inside the container. Padding only
                    // the inner side puts the hairline on the outermost pixel
                    // at the seam.
                    // FIXME: Allow `px(HANDLE_PADDING)` for the scrollbar.
                    (Some(HandleEdge::Trailing), Axis::Horizontal) => this
                        .cursor_col_resize()
                        .top_0()
                        .right_0()
                        .h_full()
                        .w(hug_extent)
                        .pl(HANDLE_PADDING),
                    (Some(HandleEdge::Leading), Axis::Horizontal) => this
                        .cursor_col_resize()
                        .top_0()
                        .left_0()
                        .h_full()
                        .w(hug_extent)
                        .pr(HANDLE_PADDING),
                    (Some(HandleEdge::Trailing), Axis::Vertical) => this
                        .cursor_row_resize()
                        .bottom_0()
                        .left_0()
                        .w_full()
                        .h(hug_extent)
                        .pt(HANDLE_PADDING),
                    (Some(HandleEdge::Leading), Axis::Vertical) => this
                        .cursor_row_resize()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(hug_extent)
                        .pb(HANDLE_PADDING),
                    // Place half the band on each side of the boundary.
                    (None, Axis::Horizontal) => this
                        .cursor_col_resize()
                        .top_0()
                        .left(neg_offset)
                        .h_full()
                        .w(straddle_extent)
                        .px(HANDLE_PADDING),
                    (None, Axis::Vertical) => this
                        .cursor_row_resize()
                        .top(neg_offset)
                        .left_0()
                        .w_full()
                        .h(straddle_extent)
                        .py(HANDLE_PADDING),
                })
                .child(
                    // Use the built-in line if the renderer is absent or
                    // declines to draw this handle. Callers can override
                    // individual handles. Paint in tree order under the
                    // container's mask so overlays cover the divider along with
                    // its panel.
                    self.appearance
                        .as_ref()
                        .and_then(|appearance| {
                            appearance(
                                &ResizeHandleContext {
                                    axis,
                                    edge,
                                    state: state.get(),
                                    is_focus_visible,
                                },
                                window,
                                cx,
                            )
                        })
                        .unwrap_or_else(|| {
                            div()
                                // The line exactly fills the content box. A
                                // shrinkable child would collapse with the
                                // handle.
                                .flex_none()
                                .bg(bg_color)
                                .group_hover("handle", |this| this.bg(bg_color))
                                .when(axis.is_horizontal(), |this| this.h_full().w(HANDLE_SIZE))
                                .when(axis.is_vertical(), |this| this.w_full().h(HANDLE_SIZE))
                                .into_any_element()
                        }),
                )
                .into_any_element();

            let layout_id = el.request_layout(window, cx);

            ((layout_id, el), state)
        })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        request_layout.prepaint(window, cx);
        // Insert the hitbox after the child. Hit testing stops at the first
        // occluding hitbox, so the band's own div would hide a hitbox inserted
        // earlier. Here `is_hovered_at` sees the handle above the band but
        // below anything painted later, like a sheet or toast.
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        request_layout.paint(window, cx);

        // Use the hitbox for hover and press. A bounds check would accept
        // events through a sheet covering the handle.
        let hitbox = hitbox.clone();

        window.with_element_state(id.unwrap(), |state: Option<SharedHandleState>, window| {
            let state = state.unwrap_or_default();

            window.on_mouse_event({
                let state = state.clone();
                let hitbox = hitbox.clone();
                move |ev: &MouseDownEvent, phase, window, _| {
                    if phase.bubble() && hitbox.is_hovered_at(ev.position, window) {
                        state.pressed_at.set(ev.position);
                        if state.set(ResizeHandleState::Pressed) {
                            window.refresh();
                        }
                    }
                }
            });

            window.on_mouse_event({
                let state = state.clone();
                let hitbox = hitbox.clone();
                move |ev: &MouseMoveEvent, phase, window, _| {
                    if !phase.bubble() {
                        return;
                    }

                    // Once the pointer moves during a press, keep dragging
                    // until release. It can leave this nine-pixel band by the
                    // second frame.
                    let next = match state.get() {
                        engaged if engaged.is_active() => ResizeHandleState::Dragging,
                        _ if hitbox.is_hovered_at(ev.position, window) => {
                            ResizeHandleState::Hovered
                        }
                        _ => ResizeHandleState::Idle,
                    };
                    if state.set(next) {
                        window.refresh();
                    }
                }
            });

            window.on_mouse_event({
                let state = state.clone();
                let hitbox = hitbox.clone();
                move |ev: &MouseUpEvent, _, window, _| {
                    if !state.get().is_active() {
                        return;
                    }

                    // Releasing over the handle leaves it hovered. Going
                    // straight to idle there would drop the indicator for one
                    // frame and bring it back under a pointer that never left.
                    let next = if hitbox.is_hovered_at(ev.position, window) {
                        ResizeHandleState::Hovered
                    } else {
                        ResizeHandleState::Idle
                    };
                    if state.set(next) {
                        window.refresh();
                    }
                }
            });

            ((), state)
        });
    }
}

fn separate<D: InteractiveElement + StatefulInteractiveElement>(
    handle: D,
    axis: Axis,
    separator: HandleSeparator,
) -> D {
    let HandleSeparator {
        focus_handle,
        label,
        reach: [now, min, max],
        on_key,
    } = separator;
    let (on_down, on_up) = (on_key.clone(), on_key.clone());
    let step = |key: HandleKey| {
        let on_key = on_key.clone();
        move |_: Option<&ActionData>, window: &mut Window, cx: &mut App| {
            on_key(key, window, cx);
            on_key(HandleKey::Released, window, cx);
        }
    };
    let (back, on) = (step(HandleKey::Back), step(HandleKey::On));
    handle
        .track_focus(&focus_handle)
        .role(Role::Splitter)
        .aria_label(label)
        // The line stands across the way that it moves.
        .aria_orientation(match axis {
            Axis::Horizontal => Orientation::Vertical,
            Axis::Vertical => Orientation::Horizontal,
        })
        .aria_numeric_value(now.round())
        .aria_min_numeric_value(min.round())
        .aria_max_numeric_value(max.round())
        .on_a11y_action(AccessibleAction::Decrement, move |data, window, cx| {
            back(data, window, cx)
        })
        .on_a11y_action(AccessibleAction::Increment, move |data, window, cx| {
            on(data, window, cx)
        })
        // The focus stays where the person is working.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_key_down(move |event, window, cx| {
            if let Some(key) = HandleKey::new(event, axis) {
                cx.stop_propagation();
                on_down(key, window, cx);
            }
        })
        .on_key_up(move |_, window, cx| on_up(HandleKey::Released, window, cx))
}

/// Returns the projected handle color if set. Otherwise uses `border` for an
/// idle divider and `ring` for an active one.
pub(crate) fn handle_color(theme: &crate::Theme, active: bool) -> gpui::Hsla {
    if active {
        theme
            .resizable
            .active_handle
            .unwrap_or(theme.tokens.colors.ring)
    } else {
        theme.resizable.handle.unwrap_or(theme.tokens.colors.border)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui::{
        AnyElement, App, Axis, Bounds, Context, Empty, IntoElement, ParentElement as _, Pixels,
        Render, Styled as _, TestAppContext, Window, deferred, div, hsla,
        prelude::FluentBuilder as _, px,
    };

    use super::{
        HandleEdge, ResizeHandleContext, ResizeHandleState, SharedHandleState, handle_color,
        resize_handle,
    };
    use crate::{ElementExt as _, ResizableTheme, Theme};

    /// The inputs and output of an edge handle's renderer. Records the paint
    /// mask and the draw order relative to a popover deferred from a panel
    /// before the dock.
    #[derive(Default)]
    struct Probe {
        edge: Cell<Option<Option<HandleEdge>>>,
        line: Cell<Option<Bounds<Pixels>>>,
        mask: Cell<Option<Bounds<Pixels>>>,
        /// Ticked by every prepaint hook below, in the order the frame reaches
        /// them.
        prepaints: Cell<usize>,
        line_prepainted: Cell<Option<usize>>,
        popover_prepainted: Cell<Option<usize>>,
    }

    impl Probe {
        fn tick(&self) -> usize {
            let n = self.prepaints.get();
            self.prepaints.set(n + 1);
            n
        }
    }

    /// A hairline filling the handle's content box, the way a styled divider
    /// rests.
    fn hairline(axis: Axis, probe: Rc<Probe>) -> AnyElement {
        div()
            .flex_none()
            .map(|line| match axis {
                Axis::Horizontal => line.w(px(1.)).h_full(),
                Axis::Vertical => line.h(px(1.)).w_full(),
            })
            .on_prepaint(move |bounds, window, _| {
                probe.line.set(Some(bounds));
                probe.mask.set(Some(window.content_mask().bounds));
                probe.line_prepainted.set(Some(probe.tick()));
            })
            .into_any_element()
    }

    /// A drag payload for a handle nobody drags in these tests.
    struct NoDrag;

    impl Render for NoDrag {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            Empty
        }
    }

    /// A 200px box clipped like `dock_frame`. Two 100px neighbors give it a
    /// seam on each side. The handle hugs one seam.
    ///
    /// The first neighbour floats a popover across both seams, deferred at the
    /// default priority the way an application's own `deferred(anchored())`
    /// is -- a panel drawn before the dock, opening something over it.
    struct HuggingHarness {
        axis: Axis,
        edge: HandleEdge,
        probe: Rc<Probe>,
    }

    impl Render for HuggingHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let axis = self.axis;
            let probe = self.probe.clone();
            let neighbour = || match axis {
                Axis::Horizontal => div().w(px(100.)).h_full(),
                Axis::Vertical => div().h(px(100.)).w_full(),
            };
            let popover = div()
                .absolute()
                .map(|popover| match axis {
                    Axis::Horizontal => popover.top_0().left(px(50.)).w(px(300.)).h_full(),
                    Axis::Vertical => popover.left_0().top(px(50.)).h(px(300.)).w_full(),
                })
                .on_prepaint({
                    let probe = probe.clone();
                    move |_, _, _| probe.popover_prepainted.set(Some(probe.tick()))
                });
            div()
                .flex()
                .map(|row| match axis {
                    Axis::Horizontal => row.flex_row().w(px(400.)).h(px(100.)),
                    Axis::Vertical => row.flex_col().h(px(400.)).w(px(100.)),
                })
                .child(neighbour().child(deferred(popover)))
                .child(
                    div()
                        .relative()
                        .overflow_hidden()
                        .map(|dock| match axis {
                            Axis::Horizontal => dock.w(px(200.)).h_full(),
                            Axis::Vertical => dock.h(px(200.)).w_full(),
                        })
                        .child(
                            resize_handle::<(), NoDrag>("hugging", axis)
                                .inside(self.edge)
                                .with_appearance(Rc::new(
                                    move |handle: &ResizeHandleContext,
                                          _: &mut Window,
                                          _: &mut App| {
                                        probe.edge.set(Some(handle.edge()));
                                        Some(hairline(handle.axis(), probe.clone()))
                                    },
                                )),
                        ),
                )
                .child(neighbour())
        }
    }

    fn draw_hugging(cx: &mut TestAppContext, axis: Axis, edge: HandleEdge) -> Rc<Probe> {
        let probe = Rc::new(Probe::default());
        let (_, cx) = cx.add_window_view({
            let probe = probe.clone();
            move |_, _| HuggingHarness { axis, edge, probe }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        probe
    }

    /// The seam a hugging handle marks, along its axis.
    ///
    /// The dock spans 100..300 in the harness, so its leading seam is at 100
    /// and its trailing one at 300.
    fn seam(edge: HandleEdge) -> Pixels {
        match edge {
            HandleEdge::Leading => px(100.),
            HandleEdge::Trailing => px(300.),
        }
    }

    fn along(axis: Axis, bounds: Bounds<Pixels>) -> (Pixels, Pixels) {
        match axis {
            Axis::Horizontal => (bounds.left(), bounds.right()),
            Axis::Vertical => (bounds.top(), bounds.bottom()),
        }
    }

    /// A hugging handle's hairline is the container's outermost pixel.
    ///
    /// A one-pixel inset to accommodate an overhanging indicator would expose a
    /// strip of dock beyond the line on one side and leave a gap before it on
    /// the other.
    #[gpui::test]
    fn a_hugging_handle_draws_its_line_on_the_seam(cx: &mut TestAppContext) {
        for axis in [Axis::Horizontal, Axis::Vertical] {
            for edge in [HandleEdge::Leading, HandleEdge::Trailing] {
                let probe = draw_hugging(cx, axis, edge);
                let line = probe.line.get().expect("the renderer was asked to draw");
                let (start, end) = along(axis, line);
                let expected = match edge {
                    HandleEdge::Leading => (seam(edge), seam(edge) + px(1.)),
                    HandleEdge::Trailing => (seam(edge) - px(1.), seam(edge)),
                };
                assert_eq!(
                    (start, end),
                    expected,
                    "{axis:?} {edge:?}: the hairline has to be the pixel against the seam"
                );
            }
        }
    }

    /// A hugging handle's appearance is painted in tree order, under its
    /// container's mask -- beneath whatever the application floats over the
    /// panels around it.
    ///
    /// Deferring the divider to keep an indicator's overhang visible would
    /// paint it after the whole tree at default priority or higher. A panel
    /// before the dock can defer a popover at the default priority with
    /// `deferred(anchored())`. The divider would then paint over the popover.
    #[gpui::test]
    fn a_hugging_handle_paints_beneath_a_popover_deferred_before_it(cx: &mut TestAppContext) {
        for axis in [Axis::Horizontal, Axis::Vertical] {
            for edge in [HandleEdge::Leading, HandleEdge::Trailing] {
                let probe = draw_hugging(cx, axis, edge);
                let line = probe
                    .line_prepainted
                    .get()
                    .expect("the line was prepainted");
                let popover = probe
                    .popover_prepainted
                    .get()
                    .expect("the popover was prepainted");
                assert!(
                    line < popover,
                    "{axis:?} {edge:?}: the line (prepaint #{line}) has to go down before \
                     the popover (#{popover}), or it is painted over it"
                );

                // The dock spans 100..300 along the axis; a deferred line would
                // have been prepainted under the window's mask instead.
                let mask = probe.mask.get().expect("the line was prepainted");
                assert_eq!(
                    along(axis, mask),
                    (px(100.), px(300.)),
                    "{axis:?} {edge:?}: the line is painted under its container's clip"
                );
            }
        }
    }

    /// A renderer is told which edge the handle hugs, so it can keep what it
    /// centres on the line clear of the container's clip itself.
    #[gpui::test]
    fn a_renderer_is_told_the_edge_a_handle_hugs(cx: &mut TestAppContext) {
        for axis in [Axis::Horizontal, Axis::Vertical] {
            for edge in [HandleEdge::Leading, HandleEdge::Trailing] {
                let probe = draw_hugging(cx, axis, edge);
                assert_eq!(probe.edge.get(), Some(Some(edge)), "{axis:?} {edge:?}");
            }
        }
    }

    #[test]
    fn a_listener_writes_its_progress_back_into_the_stored_state() {
        let stored = SharedHandleState::default();
        // What `paint` hands each mouse listener.
        let listener = stored.clone();

        assert!(listener.set(ResizeHandleState::Pressed));

        // The regression this pins down: the state used to be a bare `Cell`,
        // which clones by value, so a listener wrote into a copy that died
        // with the event and the handle never left `Idle`.
        assert_eq!(stored.get(), ResizeHandleState::Pressed);
        assert!(stored.get().is_active());
    }

    #[test]
    fn setting_the_state_it_already_has_asks_for_no_repaint() {
        let state = SharedHandleState::default();

        assert!(state.set(ResizeHandleState::Hovered));
        assert!(!state.set(ResizeHandleState::Hovered));
    }

    #[test]
    fn only_a_held_handle_is_active() {
        assert!(!ResizeHandleState::Idle.is_active());
        assert!(!ResizeHandleState::Hovered.is_active());
        assert!(ResizeHandleState::Pressed.is_active());
        assert!(ResizeHandleState::Dragging.is_active());
    }

    #[gpui::test]
    fn an_unprojected_handle_resolves_from_the_theme_tokens(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let border = hsla(0., 0., 0.5, 1.0);
            let ring = hsla(0.6, 0.5, 0.5, 1.0);
            let theme = Theme::global_mut(cx);
            theme.tokens.colors.border = border;
            theme.tokens.colors.ring = ring;
            theme.resizable = ResizableTheme::default();

            let theme = Theme::global(cx);
            assert_eq!(handle_color(&theme, false), border);
            assert_eq!(handle_color(&theme, true), ring);
            // The point of the change: the default used to be transparent, so
            // a divider with nothing projected onto it was not drawn at all.
            assert_ne!(handle_color(&theme, false), gpui::Hsla::default());
        });
    }

    #[gpui::test]
    fn a_projected_handle_still_wins(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let projected = hsla(0.3, 0.4, 0.5, 1.0);
            let active = hsla(0.9, 0.4, 0.5, 1.0);
            let theme = Theme::global_mut(cx);
            theme.tokens.colors.border = hsla(0., 0., 0.5, 1.0);
            theme.resizable = ResizableTheme {
                handle: Some(projected),
                active_handle: Some(active),
            };

            let theme = Theme::global(cx);
            assert_eq!(handle_color(&theme, false), projected);
            assert_eq!(handle_color(&theme, true), active);
        });
    }
}
