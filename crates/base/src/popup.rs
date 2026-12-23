use std::{any::TypeId, cell::Cell, rc::Rc};

use gpui::{
    Anchor, AnyElement, App, Bounds, DispatchPhase, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, InteractiveElement, Interactivity, IntoElement, KeyContext, LayoutId,
    ParentElement, Pixels, Point, RenderOnce, StatefulInteractiveElement, StyleRefinement, Styled,
    Window, canvas, deferred, div, px,
};

use crate::{
    Align, Placement, Positioner, ResolvedPosition, StyledExt as _, actions::Confirm,
    prepaint_popup_trigger,
};

/// Distance kept between a popup and the window edge.
const WINDOW_MARGIN: Pixels = px(8.);

/// Deferred paint priority for interactive surfaces that must appear above dialogs.
pub const POPUP_PRIORITY: usize = 100;

#[derive(Default)]
struct PopupAnchorState {
    captured: bool,
    /// The side the open popup is on, and the anchor that put it there. It stays there while it
    /// fits, so a popup whose content shrinks doesn't jump across its trigger.
    side: Rc<Cell<Option<(Anchor, Placement)>>>,
}

/// An unstyled trigger and anchored popup host.
///
/// `Popup` owns trigger measurement, positioning, first-frame synchronization,
/// deferred rendering, and window-edge snapping. A popup that doesn't fit on the
/// anchor's side of the trigger goes to the opposite side if there's more room.
/// Callers own open state, interaction, popup content, appearance, and motion.
#[derive(IntoElement)]
pub struct Popup {
    id: ElementId,
    base: gpui::Stateful<Div>,
    style: StyleRefinement,
    anchor: Anchor,
    offset: Pixels,
    on_position: Option<Box<dyn Fn(ResolvedPosition, Bounds<Pixels>)>>,
    trigger: AnyElement,
    trigger_keys: Option<TriggerKeys>,
    content: Option<AnyElement>,
}

/// What the keyboard does on a popup's trigger.
struct TriggerKeys {
    context: KeyContext,
    on_confirm: Box<dyn Fn(&mut Window, &mut App)>,
}

impl Popup {
    pub fn new(id: impl Into<ElementId>, trigger: impl IntoElement) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()),
            id,
            style: StyleRefinement::default(),
            anchor: Anchor::TopLeft,
            offset: px(0.),
            on_position: None,
            trigger: trigger.into_any_element(),
            trigger_keys: None,
            content: None,
        }
    }

    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.anchor = anchor.into();
        self
    }

    /// Gap from the trigger along the anchor's outward direction, zero by default.
    pub fn offset(mut self, offset: Pixels) -> Self {
        self.offset = offset;
        self
    }

    /// Observe resolved popup and trigger bounds before content prepaint.
    pub fn on_position(
        mut self,
        callback: impl Fn(ResolvedPosition, Bounds<Pixels>) + 'static,
    ) -> Self {
        self.on_position = Some(Box::new(callback));
        self
    }

    /// Handles [`Confirm`] on the trigger, with `context` for its key bindings. Keys pressed in the
    /// popup's content don't come here, as they would through the popup's own key context.
    pub(crate) fn on_trigger_confirm(
        mut self,
        context: KeyContext,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.trigger_keys = Some(TriggerKeys {
            context,
            on_confirm: Box::new(handler),
        });
        self
    }

    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }

    /// The side of the trigger that `anchor` asks for.
    #[doc(hidden)]
    pub fn side(anchor: Anchor) -> Placement {
        side_of(anchor).0
    }

    pub fn resolved_corner(anchor: Anchor, trigger_bounds: Bounds<Pixels>) -> Point<Pixels> {
        match anchor {
            Anchor::TopLeft => trigger_bounds.origin,
            Anchor::TopCenter => trigger_bounds.top_center(),
            Anchor::TopRight => trigger_bounds.top_right(),
            Anchor::BottomLeft => Point {
                x: trigger_bounds.origin.x,
                y: trigger_bounds.origin.y - trigger_bounds.size.height,
            },
            Anchor::BottomCenter => Point {
                x: trigger_bounds.top_center().x,
                y: trigger_bounds.origin.y - trigger_bounds.size.height,
            },
            Anchor::BottomRight => Point {
                x: trigger_bounds.top_right().x,
                y: trigger_bounds.origin.y - trigger_bounds.size.height,
            },
            Anchor::LeftCenter | Anchor::RightCenter => trigger_bounds.origin,
        }
    }
}

/// The side of the trigger that `anchor` puts the popup on, and how it lines up there. The popup's
/// top edge is next to the trigger's bottom edge, for example.
fn side_of(anchor: Anchor) -> (Placement, Align) {
    match anchor {
        Anchor::TopLeft => (Placement::Bottom, Align::Start),
        Anchor::TopCenter => (Placement::Bottom, Align::Center),
        Anchor::TopRight => (Placement::Bottom, Align::End),
        Anchor::BottomLeft => (Placement::Top, Align::Start),
        Anchor::BottomCenter => (Placement::Top, Align::Center),
        Anchor::BottomRight => (Placement::Top, Align::End),
        Anchor::LeftCenter => (Placement::Right, Align::Center),
        Anchor::RightCenter => (Placement::Left, Align::Center),
    }
}

impl Styled for Popup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl InteractiveElement for Popup {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Popup {}

impl RenderOnce for Popup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state =
            window.use_keyed_state((self.id, "anchor"), cx, |_, _| PopupAnchorState::default());
        let side = state.read(cx).side.clone();
        let trigger_bounds = Rc::new(Cell::new(Bounds::default()));

        let root = self
            .base
            .child(PopupTrigger {
                open: self.content.is_some(),
                trigger: self.trigger,
                keys: self.trigger_keys,
            })
            .child(
                canvas(
                    {
                        let state = state.clone();
                        let trigger_bounds = trigger_bounds.clone();
                        move |bounds, window, cx| {
                            trigger_bounds.set(bounds);
                            let captured = state.update(cx, |state, _| {
                                std::mem::replace(&mut state.captured, true)
                            });
                            if !captured {
                                window.request_animation_frame();
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full()
                .top_0()
                .left_0(),
            )
            .refine_style(&self.style);

        let Some(content) = self.content else {
            side.set(None);
            return root;
        };
        if !state.read(cx).captured {
            return root;
        }

        let anchor = self.anchor;
        let (preferred, align) = side_of(anchor);
        let current = side.get().filter(|(from, _)| *from == anchor);
        let on_position = self.on_position;
        let positioner = Positioner::side(trigger_bounds.get())
            .track_trigger(trigger_bounds.clone())
            .placement(current.map_or(preferred, |(_, side)| side))
            .align(align)
            .offset(self.offset)
            .on_position(move |position| {
                side.set(position.placement.map(|side| (anchor, side)));
                if let Some(callback) = &on_position {
                    callback(position, trigger_bounds.get());
                }
            });
        root.child(
            deferred(
                positioner
                    .margin(WINDOW_MARGIN)
                    // The host blocks mouse input to anything under the popup.
                    .occlude()
                    .child(content),
            )
            .with_priority(POPUP_PRIORITY),
        )
    }
}

/// The trigger of a [`Popup`], which shows no tooltips while the popup is
/// open. See [`prepaint_popup_trigger`].
struct PopupTrigger {
    open: bool,
    trigger: AnyElement,
    keys: Option<TriggerKeys>,
}

impl IntoElement for PopupTrigger {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for PopupTrigger {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.trigger.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        prepaint_popup_trigger(self.open, || self.trigger.prepaint(window, cx));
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
        if let Some(TriggerKeys {
            context,
            on_confirm,
        }) = self.keys.take()
        {
            window.set_key_context(context);
            window.on_action(TypeId::of::<Confirm>(), move |_, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    on_confirm(window, cx);
                }
            });
        }
        self.trigger.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render, px};

    #[test]
    fn resolved_corner_preserves_existing_anchor_math() {
        let bounds = Bounds {
            origin: Point::new(px(100.), px(100.)),
            size: gpui::Size::new(px(200.), px(50.)),
        };
        assert_eq!(
            Popup::resolved_corner(Anchor::TopCenter, bounds),
            Point::new(px(200.), px(100.))
        );
        assert_eq!(
            Popup::resolved_corner(Anchor::BottomRight, bounds),
            Point::new(px(300.), px(50.))
        );
    }

    struct Harness;

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            Popup::new(
                "popup",
                div()
                    .debug_selector(|| "popup-trigger".into())
                    .size(px(100.)),
            )
            .content(
                div()
                    .debug_selector(|| "popup-content".into())
                    .size(px(20.)),
            )
        }
    }

    struct EdgeHarness {
        top: Pixels,
        height: Pixels,
        is_open: bool,
    }

    impl Render for EdgeHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let popup = Popup::new(
                "popup",
                div().debug_selector(|| "trigger".into()).size(px(20.)),
            )
            .offset(px(4.));
            div()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .top(self.top)
                        .left(px(100.))
                        .child(if self.is_open {
                            popup.content(
                                div()
                                    .debug_selector(|| "content".into())
                                    .w(px(40.))
                                    .h(self.height),
                            )
                        } else {
                            popup
                        }),
                )
        }
    }

    /// The popup opens on the other side when it doesn't fit, and stays there while its content
    /// shrinks, as when a search leaves fewer results.
    #[gpui::test]
    fn a_popup_without_room_opens_on_the_other_side_and_stays(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| EdgeHarness {
            top: px(100.),
            height: px(100.),
            is_open: true,
        });
        cx.simulate_resize(gpui::size(px(300.), px(300.)));
        let mut place = |top: f32, height: f32, is_open: bool| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    (view.top, view.height, view.is_open) = (px(top), px(height), is_open);
                    cx.notify();
                });
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            let trigger = cx.debug_bounds("trigger").unwrap();
            cx.debug_bounds("content").map(|content| {
                (
                    content.top() - trigger.bottom(),
                    trigger.top() - content.bottom(),
                )
            })
        };
        let gap = px(4.);
        let below = |place: Option<(Pixels, Pixels)>| place.is_some_and(|(below, _)| below == gap);
        let above = |place: Option<(Pixels, Pixels)>| place.is_some_and(|(_, above)| above == gap);

        assert!(below(place(100., 100., true)));
        assert!(above(place(200., 100., true)));
        // It would fit below now.
        assert!(above(place(200., 20., true)));
        assert!(place(200., 20., false).is_none());
        assert!(below(place(200., 20., true)));
    }

    /// A caller that styles its own surface — a hover card, a dropdown — does
    /// not have to remember to block the mouse. The host does it, so the panel
    /// a popup covers stops reacting to a pointer that is over the popup.
    struct OcclusionHarness {
        background_hovered: Rc<Cell<bool>>,
        content_hovered: Rc<Cell<bool>>,
    }

    impl Render for OcclusionHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let background = self.background_hovered.clone();
            let content = self.content_hovered.clone();
            div()
                .relative()
                .size(px(200.))
                .child(
                    div()
                        .id("background")
                        .absolute()
                        .size_full()
                        .on_mouse_move(move |_, _, _| background.set(true)),
                )
                .child(
                    Popup::new("popup", div().size(px(100.))).content(
                        div()
                            .id("content")
                            .size(px(40.))
                            .on_mouse_move(move |_, _, _| content.set(true)),
                    ),
                )
        }
    }

    #[gpui::test]
    fn the_popup_surface_blocks_the_panel_it_covers(cx: &mut gpui::TestAppContext) {
        let background_hovered = Rc::new(Cell::new(false));
        let content_hovered = Rc::new(Cell::new(false));
        let (_, window) = cx.add_window_view({
            let background_hovered = background_hovered.clone();
            let content_hovered = content_hovered.clone();
            move |_, _| OcclusionHarness {
                background_hovered,
                content_hovered,
            }
        });
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.update(|window, cx| window.draw(cx).clear(cx));

        window.simulate_mouse_move(
            gpui::point(px(20.), px(110.)),
            None,
            gpui::Modifiers::default(),
        );
        assert!(!background_hovered.get());
        // The surface blocks what is behind it, not its own content: the
        // hitbox goes in ahead of the children, never over them.
        assert!(content_hovered.get());

        // The same pointer outside the surface still reaches the panel, so the
        // assertion above is about occlusion and not a dead listener.
        window.simulate_mouse_move(
            gpui::point(px(150.), px(180.)),
            None,
            gpui::Modifiers::default(),
        );
        assert!(background_hovered.get());
    }

    #[gpui::test]
    fn trigger_capture_enables_deferred_content_on_the_next_frame(cx: &mut gpui::TestAppContext) {
        let (_, window) = cx.add_window_view(|_, _| Harness);
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.update(|window, cx| window.draw(cx).clear(cx));

        assert_eq!(
            window.debug_bounds("popup-trigger").unwrap().size,
            gpui::Size::new(px(100.), px(100.))
        );
        assert_eq!(
            window.debug_bounds("popup-content").unwrap().size,
            gpui::Size::new(px(20.), px(20.))
        );
    }
}
