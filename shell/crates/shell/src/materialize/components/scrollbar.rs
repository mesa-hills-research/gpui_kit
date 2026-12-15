//! Use an explicit `Scrollbar` to put the bar beside a fixed header, across
//! two panes, or next to a `VirtualList`. `overflow_y_scrollbar()` paints only
//! along the edges of its own element. Base's `VirtualList` paints no
//! scrollbar.
//!
//! Give the bar and scroll area the same name. For example,
//! `v_flex().id("watchlist").overflow_y_scroll()` and
//! `Scrollbar.vertical("watchlist")` share a [`ScrollHandle`] in window
//! element state under `ElementId::Name("watchlist")`. The shell warns if it
//! finds no matching scroll area.
//!
//! `use_keyed_state` includes the path of ancestor ids in its key. Both
//! lookups must happen during `materialize` so they share that path. Looking
//! up the handle in an element's own `render`, as
//! [`crate::scroll::Scrollable`] does, would include extra ancestors and reach
//! a different slot.

use gpui::{
    AnyElement, App, Bounds, ElementId, IntoElement, ListState, ParentElement, Pixels, Point,
    Refineable as _, ScrollHandle, SharedString, Size, StatefulInteractiveElement, StyleRefinement,
    Styled, UniformListScrollHandle, Window, div, px,
};
use gpui_base::{Scrollbar, ScrollbarAxis, ScrollbarHandle};

use crate::materialize::{Behavior, Children, StateStyles, warn_ignored_key, warn_unhonoured_a11y};

/// Builds a bar for the target named in the constructor. Ignores `id()`.
pub(in crate::materialize) fn scrollbar(
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    warn_ignored_key(&behavior, "Scrollbar");
    // `Scrollbar` paints the bar without a focus handle, role, or
    // `Interactivity`.
    warn_unhonoured_a11y(&behavior, "Scrollbar", &[]);
    // The theme supplies scrollbar colors. The wrapper only positions the bar.
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a Scrollbar are ignored; the bar's own colors come from the \
             theme's scrollbar tokens, and the element around it only positions it"
        );
    }

    let target = SharedString::from(id);
    let handle = shared_scroll_position(&ElementId::Name(target.clone()), window, cx)
        .read(cx)
        .clone();
    warn_if_unclaimed(&target, &handle, window, cx);

    // `Scrollbar.new` uses both axes. `Scrollbar.horizontal` and
    // `Scrollbar.vertical` select one through `axis`.
    let axis = behavior
        .axis
        .map_or(ScrollbarAxis::Both, ScrollbarAxis::from);
    let mut bar = Scrollbar::new(&handle)
        // The default ID comes from the constructor's call site, so all bars
        // would share hover, drag, and fade state. Include the axis because
        // one area can have two bars.
        .id((ElementId::Name(target), axis_name(axis)))
        .axis(axis);

    if let Some(mode) = behavior.scrollbar_mode {
        bar = bar.mode(mode);
    }
    if let Some(scroll_size) = behavior.scroll_size {
        bar = bar.scroll_size(scroll_size);
    }
    if behavior.viewport_from_layout {
        bar = bar.viewport_from_layout();
    }

    // The bar fills its parent with absolute positioning and doesn't implement
    // `Styled`. Put position and width on the wrapper, along with any children
    // such as a corner button.
    let mut frame = div();
    frame.style().refine(&refinement);
    frame.extend(children);
    frame.child(bar).into_any_element()
}

/// Connects a scroll area to the position read by an explicit [`Scrollbar`].
/// `flex_element` calls this for each `overflow_*_scroll` element.
pub(in crate::materialize) fn track_scroll_position<E: StatefulInteractiveElement>(
    element: E,
    identity: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> E {
    element.track_scroll(&scroll_position(identity, window, cx))
}

/// Returns the position of a scroll area and shares it with bars targeting the
/// same id. A [`ScrollHandle`] is not an entity, so it belongs in window
/// element state rather than the runtime's entity store.
fn scroll_position(identity: &ElementId, window: &mut Window, cx: &mut App) -> ScrollHandle {
    // Keep the area's position under a separate key. A lazy list with the same
    // name overwrites the shared slot each frame. Reading the handle from that
    // slot would reset the area's scroll position.
    let handle = window
        .use_keyed_state((identity.clone(), "scroll-area"), cx, |_, _| {
            ScrollHandle::default()
        })
        .read(cx)
        .clone();
    let shared = shared_scroll_position(identity, window, cx);
    if !matches!(shared.read(cx), SharedScroll::Handle(_)) {
        warn_about_two_scrollers(identity, window, cx);
    }
    // If two areas share a name, the scrollbar follows the last one.
    shared.update(cx, |shared, _| {
        *shared = SharedScroll::Handle(handle.clone())
    });
    handle
}

/// Warns once per name when two targets need different scroll handles.
/// Rebuilding the same description repeats the conflict.
fn warn_about_two_scrollers(identity: &ElementId, window: &mut Window, cx: &mut App) {
    let reported =
        window.use_keyed_state((identity.clone(), "scroll-name-collision"), cx, |_, _| {
            false
        });
    if *reported.read(cx) {
        return;
    }
    reported.update(cx, |reported, _| *reported = true);
    tracing::warn!(
        "{identity:?} names both a scroll area and a lazy list; each keeps scrolling, but a \
         Scrollbar of that name drives whichever was described last. Give one of them a name \
         of its own"
    );
}

/// The handle shared under one target name. Scroll areas and virtual lists use
/// a [`ScrollHandle`]. GPUI's lazy lists use their own handle types.
/// `Scrollbar` can use any of them through `ScrollbarHandle`.
#[derive(Clone)]
pub(in crate::materialize) enum SharedScroll {
    Handle(ScrollHandle),
    Uniform(UniformListScrollHandle),
    List(ListState),
}

impl Default for SharedScroll {
    fn default() -> Self {
        Self::Handle(ScrollHandle::default())
    }
}

impl SharedScroll {
    /// Returns the trait object the bar needs while preserving the concrete
    /// handle type in the enum.
    fn inner(&self) -> &dyn ScrollbarHandle {
        match self {
            Self::Handle(handle) => handle,
            Self::Uniform(handle) => handle,
            Self::List(state) => state,
        }
    }
}

impl ScrollbarHandle for SharedScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.inner().viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        self.inner().offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.inner().set_offset(offset)
    }

    fn content_size(&self) -> Size<Pixels> {
        self.inner().content_size()
    }

    fn start_drag(&self) {
        self.inner().start_drag()
    }

    fn end_drag(&self) {
        self.inner().end_drag()
    }
}

/// Returns the slot for a scroll target and its bars. The target publishes its
/// own handle here. A `VirtualList` retains the wrapper that tracks pending
/// `scroll_to_item` requests and shares its underlying scroll position.
pub(in crate::materialize) fn shared_scroll_position(
    identity: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Entity<SharedScroll> {
    window.use_keyed_state(identity.clone(), cx, |_, _| SharedScroll::default())
}

/// Distinguishes the bars over one scroll area. They share a scroll position,
/// but a drag on one is not a drag on the other.
fn axis_name(axis: ScrollbarAxis) -> &'static str {
    match axis {
        ScrollbarAxis::Vertical => "vertical",
        ScrollbarAxis::Horizontal => "horizontal",
        ScrollbarAxis::Both => "both",
    }
}

/// The first frame and warning status for one scroll target.
#[derive(Default)]
struct ScrollTarget {
    /// Whether layout has had a chance to populate the viewport. It is empty
    /// on the first frame even for a valid target.
    rendered_once: bool,
    reported: bool,
}

/// Warns once if the bar still has an empty viewport after the first frame.
/// `track_scroll` sets the viewport during layout. A misspelled target name or
/// a collapsed scroll area leaves it empty. In either case the bar can still
/// receive pointer events but cannot scroll.
fn warn_if_unclaimed(
    target: &SharedString,
    handle: &SharedScroll,
    window: &mut Window,
    cx: &mut App,
) {
    let viewport = handle.viewport_bounds().size;
    let unclaimed = viewport.width <= px(0.) || viewport.height <= px(0.);
    let state = window.use_keyed_state(
        (ElementId::Name(target.clone()), "scroll-target"),
        cx,
        |_, _| ScrollTarget::default(),
    );
    state.update(cx, |state, _| {
        if !state.rendered_once {
            state.rendered_once = true;
        } else if unclaimed && !state.reported {
            state.reported = true;
            tracing::warn!(
                "Scrollbar(\"{target}\") drives nothing: no element with id(\"{target}\") is \
                 scrolling, or the one that is has no size. A bar is paired with its scroll \
                 area by name, and the area owns the scrolling — give it \
                 `.id(\"{target}\").overflow_y_scroll()`. `overflow_y_scrollbar()` is the other \
                 arrangement: it paints its own bar and shares nothing"
            );
        }
    });
}
