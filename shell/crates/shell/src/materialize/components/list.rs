//! GPUI measures `list` and `uniform_list` items during layout. With a Base
//! [`VirtualList`](crate::spec::Component::VirtualList) the script supplies
//! each item's extent instead.
//!
//! `uniform_list` measures one item and positions every row using that size.
//! It requests a range from the script. A `list` requests individual rows,
//! measures each one it draws, and retains those measurements so rows can
//! differ in height. Both follow the layout restrictions in
//! [`crate::materialize`].
//!
//! GPUI stores the scroll position under the list id. Neither list takes a
//! `VirtualListScrollHandle`. A `Scrollbar` uses the same id to find the
//! shared slot as it would for a scroll area.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, Empty, IntoElement, ListAlignment, ListState, Refineable as _,
    SharedString, StyleRefinement, Styled as _, UniformListScrollHandle, Window, list as gpui_list,
    px, uniform_list,
};

use crate::{
    engine::ShellRuntime,
    materialize::{
        Behavior, Children, StateStyles,
        components::{
            scrollbar::{SharedScroll, shared_scroll_position},
            virtual_list::{ItemHandlers, render_range, warn_lazy_list_misuse},
        },
        warn_ignored_key, warn_unhonoured_a11y,
    },
    spec::{ListKind, ListSpec},
};

/// The distance in pixels to draw and measure beyond the viewport.
///
/// GPUI measures rows by drawing them and can scroll only into measured space.
/// If the last measured row ends at the viewport edge, the list cannot scroll
/// far enough to request another row. A small band of extra rows lets the
/// wheel or scrollbar advance the list. Keep it to a few rows rather than a
/// whole screen because each one costs a script call per frame.
const LIST_OVERDRAW: gpui::Pixels = px(160.);

/// The measurements and item count retained by `list`. When the count changes,
/// GPUI can splice the collection instead of measuring everything again.
struct MeasuredItems {
    state: ListState,
    item_count: usize,
}

#[allow(clippy::too_many_arguments)]
pub(in crate::materialize) fn list(
    runtime: &Rc<ShellRuntime>,
    spec: &ListSpec,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let name = match spec.kind() {
        ListKind::Measured => "list",
        ListKind::Uniform => "uniform_list",
    };
    warn_ignored_key(&behavior, name);
    warn_unhonoured_a11y(&behavior, name, &[]);
    warn_lazy_list_misuse(name, &children, &states);
    if behavior.virtual_scroll.is_some() {
        tracing::warn!(
            "track_scroll is ignored on a {name}: its scroll position is GPUI's own, filed \
             under the id it was built with, which is where a Scrollbar of that name finds it"
        );
    }

    let identity = ElementId::Name(SharedString::from(spec.id().to_owned()));
    let weak = Rc::downgrade(runtime);
    let get_key = spec.get_key();
    let render_items = spec.render_items();
    let handlers = ItemHandlers {
        click: behavior.on_item_click,
        secondary_click: behavior.on_item_secondary_click,
    };
    let item_count = spec.item_count();

    match spec.kind() {
        ListKind::Uniform => {
            let scroll = window
                .use_keyed_state((identity.clone(), "uniform-list-scroll"), cx, |_, _| {
                    UniformListScrollHandle::new()
                })
                .read(cx)
                .clone();
            shared_scroll_position(&identity.clone(), window, cx).update(cx, |shared, _| {
                *shared = SharedScroll::Uniform(scroll.clone())
            });

            let mut list = uniform_list(identity.clone(), item_count, move |range, window, cx| {
                render_range(&weak, get_key, render_items, handlers, range, window, cx)
            })
            .track_scroll(&scroll)
            // Fill the parent by default, as Base's virtual list does.
            // Otherwise a list in a sized column can end up with zero height.
            .size_full();
            if let Some(index) = behavior.item_to_measure_index {
                list = list.with_width_from_item(Some(index));
            }
            list.style().refine(&refinement);
            list.into_any_element()
        }
        ListKind::Measured => {
            if behavior.item_to_measure_index.is_some() {
                tracing::warn!(
                    "with_item_to_measure_index is ignored on a list: it measures every item \
                     it draws, so there is no one item the rest are sized from. It is \
                     uniform_list that takes one"
                );
            }
            let retained = window.use_keyed_state((identity.clone(), "list-state"), cx, |_, _| {
                MeasuredItems {
                    state: ListState::new(item_count, ListAlignment::Top, LIST_OVERDRAW),
                    item_count,
                }
            });
            let state = retained.update(cx, |retained, _| {
                if retained.item_count != item_count {
                    // `splice` discards the old measurements but keeps the
                    // scroll position. `reset` would discard both.
                    retained.state.splice(0..retained.item_count, item_count);
                    retained.item_count = item_count;
                }
                retained.state.clone()
            });
            shared_scroll_position(&identity.clone(), window, cx)
                .update(cx, |shared, _| *shared = SharedScroll::List(state.clone()));

            let mut list = gpui_list(state, move |index, window, cx| {
                render_range(
                    &weak,
                    get_key,
                    render_items,
                    handlers,
                    index..index + 1,
                    window,
                    cx,
                )
                .into_iter()
                .next()
                .unwrap_or_else(|| Empty.into_any_element())
            })
            .size_full();
            list.style().refine(&refinement);
            list.into_any_element()
        }
    }
}
