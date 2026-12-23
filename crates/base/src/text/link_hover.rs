//! The tooltip of a link in a document, which says where it leads.

use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, AnyView, App, Bounds, Element, ElementId, Entity, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, Pixels, Point, SharedString, Window,
};

use super::{
    TextViewDefaults,
    link_target::{is_told_by, link_target},
    node::LinkMark,
};
use crate::{TooltipOverlay, TooltipRequest, TooltipTrigger};

pub(crate) type LinkTargetFn = dyn Fn(&SharedString) -> Option<SharedString> + Send + Sync;

/// How the application draws the tooltips of links. See [`TextViewDefaults::with_link_tooltip`].
#[derive(Clone)]
pub(super) struct LinkTooltip {
    pub(super) overlay: Rc<dyn Fn(&Window, &App) -> Option<Entity<TooltipOverlay>>>,
    pub(super) build: Rc<dyn Fn(SharedString, &mut Window, &mut App) -> AnyView>,
}

/// Where `link` leads, or `None` when its text already says so.
pub(super) fn untold_target(
    link: &LinkMark,
    link_target_fn: Option<&LinkTargetFn>,
) -> Option<SharedString> {
    if let Some(target) = link_target_fn {
        return target(&link.url).filter(|target| *target != link.text);
    }
    if is_told_by(&link.text, &link.url) {
        return None;
    }
    link_target(&link.url)
}

/// A link at a point, with the range of the text that it takes and the bounds of that range's line there.
pub(super) type LinkAtPoint = (Range<usize>, Bounds<Pixels>, LinkMark);

/// The link under the pointer in one text, kept between frames.
#[derive(Clone, Default)]
pub(super) struct LinkHover(Rc<RefCell<Option<HoveredLink>>>);

struct HoveredLink {
    range: Range<usize>,
    /// The tooltip belongs to it. A link whose text says where it leads has none.
    trigger: Option<TooltipTrigger>,
}

impl LinkHover {
    /// The one that the text with this `id` had in the last frame. Call it once in each frame's prepaint.
    ///
    /// The tooltip stays on the link while `link_at` finds it under the pointer, and hides by itself when the
    /// text has moved away.
    pub(super) fn prepaint(
        id: ElementId,
        link_at: impl FnOnce(Point<Pixels>) -> Option<LinkAtPoint>,
        window: &mut Window,
    ) -> Self {
        let hover = window.with_global_id(id, |id, window| {
            window.with_element_state::<Self, _>(id, |hover, _| {
                let hover = hover.unwrap_or_default();
                (hover.clone(), hover)
            })
        });
        let mut hovered = hover.0.borrow_mut();
        if let Some(link) = hovered.as_ref() {
            match link_at(window.mouse_position()).filter(|(range, ..)| *range == link.range) {
                Some((_, bounds, _)) => {
                    if let Some(trigger) = &link.trigger {
                        trigger.prepaint_kept(bounds, window);
                    }
                }
                None => *hovered = None,
            }
        }
        drop(hovered);
        hover
    }

    /// Shows and hides the tooltip as the pointer moves. Call it in each frame's paint.
    pub(super) fn paint(
        &self,
        hitbox: &Hitbox,
        link_at: impl Fn(Point<Pixels>) -> Option<LinkAtPoint> + 'static,
        link_target_fn: Option<Arc<LinkTargetFn>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Something opened over the text while the pointer rested on it.
        if self.0.borrow().is_some() && !hitbox.is_hovered(window) {
            let hover = self.clone();
            window.defer(cx, move |window, cx| {
                hover.moved(None, |_| None, window, cx)
            });
        }
        window.on_mouse_event({
            let (hover, hitbox) = (self.clone(), hitbox.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                let link = hitbox
                    .is_hovered(window)
                    .then(|| link_at(event.position))
                    .flatten();
                let target = |link: &LinkMark| {
                    let is_dragging = event.pressed_button.is_some();
                    (!is_dragging).then(|| untold_target(link, link_target_fn.as_deref()))?
                };
                hover.moved(link, target, window, cx);
            }
        });
        window.on_mouse_event({
            let hover = self.clone();
            move |_: &MouseExitEvent, phase, window, cx| {
                if phase.bubble() {
                    hover.moved(None, |_| None, window, cx);
                }
            }
        });
        window.on_mouse_event({
            let hover = self.clone();
            move |_: &MouseDownEvent, phase, window, cx| {
                if phase.capture() && hover.has_tooltip() {
                    update_overlay(window, cx, |overlay, _, _, cx| overlay.hide(cx));
                }
            }
        });
    }

    fn has_tooltip(&self) -> bool {
        let hovered = self.0.borrow();
        hovered.as_ref().is_some_and(|link| link.trigger.is_some())
    }

    /// The pointer is on `link` now, or on none.
    fn moved(
        &self,
        link: Option<LinkAtPoint>,
        target: impl FnOnce(&LinkMark) -> Option<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let is_same = match (&*self.0.borrow(), &link) {
            (Some(hovered), Some((range, ..))) => hovered.range == *range,
            (None, None) => true,
            _ => false,
        };
        if is_same {
            return;
        }
        let left = self.0.take().and_then(|hovered| hovered.trigger);
        let entered = link.and_then(|(range, bounds, link)| {
            let tooltip = target(&link).map(|target| (target, TooltipTrigger::at(bounds)));
            *self.0.borrow_mut() = Some(HoveredLink {
                range,
                trigger: tooltip.as_ref().map(|(_, trigger)| trigger.clone()),
            });
            tooltip
        });
        if left.is_none() && entered.is_none() {
            return;
        }
        update_overlay(window, cx, |overlay, tooltip, window, cx| {
            if let Some((target, trigger)) = entered {
                let build = tooltip.build.clone();
                let request = TooltipRequest::for_trigger(&trigger, move |window, cx| {
                    build(target.clone(), window, cx)
                });
                overlay.request_show(request, window, cx);
            }
            if let Some(left) = left {
                overlay.request_hide_for(&left, window, cx);
            }
        });
    }
}

fn update_overlay(
    window: &mut Window,
    cx: &mut App,
    update: impl FnOnce(
        &mut TooltipOverlay,
        &LinkTooltip,
        &mut Window,
        &mut gpui::Context<TooltipOverlay>,
    ),
) {
    let Some(tooltip) = cx
        .try_global::<TextViewDefaults>()
        .and_then(|defaults| defaults.link_tooltip().cloned())
    else {
        return;
    };
    if let Some(overlay) = (tooltip.overlay)(window, cx) {
        overlay.update(cx, |overlay, cx| update(overlay, &tooltip, window, cx));
    }
}

/// An element that is a link as a whole, such as an image. It adds no layout node.
pub(super) struct WholeLink {
    id: ElementId,
    link: LinkMark,
    link_target_fn: Option<Arc<LinkTargetFn>>,
    child: AnyElement,
}

impl WholeLink {
    /// `child` as it is, or as a link. `ix` tells it from the others in the paragraph.
    pub(super) fn wrap(
        child: AnyElement,
        ix: usize,
        link: Option<LinkMark>,
        link_target_fn: Option<Arc<LinkTargetFn>>,
    ) -> AnyElement {
        let Some(link) = link else {
            return child;
        };
        Self {
            id: ("whole-link", ix).into(),
            link,
            link_target_fn,
            child,
        }
        .into_any_element()
    }
}

impl IntoElement for WholeLink {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for WholeLink {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, LinkHover);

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
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.child.prepaint(window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let link_at = whole_link_at(bounds, self.link.clone());
        (
            hitbox,
            LinkHover::prepaint(self.id.clone(), link_at, window),
        )
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (hitbox, hover): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        let link_at = whole_link_at(bounds, self.link.clone());
        hover.paint(hitbox, link_at, self.link_target_fn.take(), window, cx);
    }
}

/// Finds `link` everywhere in `bounds`.
pub(super) fn whole_link_at(
    bounds: Bounds<Pixels>,
    link: LinkMark,
) -> impl Fn(Point<Pixels>) -> Option<LinkAtPoint> {
    move |position| {
        bounds
            .contains(&position)
            .then(|| (0..1, bounds, link.clone()))
    }
}
