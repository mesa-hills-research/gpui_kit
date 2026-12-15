//! `v_virtual_list` and `h_virtual_list` request rows during layout and
//! prepaint. GPUI only knows which rows are visible after accounting for the
//! scroll position. Base can call `render_items` both to measure a
//! representative row and to build the visible range. See
//! [`crate::materialize`] for the restrictions on these script calls.
//!
//! Base requires a view entity so the renderer can receive a `Context`. The
//! shell renderer captures the runtime and callback id instead of reading the
//! view. A placeholder `VirtualItems` entity in window state under the list id
//! avoids borrowing the `ScriptView` mutably during layout.
//!
//! # Row events
//!
//! A script render opens a callback generation and commits it on success. The
//! callbacks live until the snapshot drops. Rows can be rebuilt on every
//! visible frame. Registering one persistent handler per row could leave
//! 20,000 functions in the arena after scrolling 20 rows through 1,000 frames.
//!
//! The shell rejects attempts to register handlers in a row renderer. Register
//! `on_item_click((key, cx) => …)` or `on_item_secondary_click` on the list in
//! the view's `render()`. Each hitbox captures the key from the required
//! `get_key(index)` so a delayed event still identifies the original item even
//! if the indices have changed. A row cannot have several independently
//! clickable parts.
//!
//! # Scrollbars
//!
//! Base's `VirtualList` draws no scrollbar. Place an explicit [`Scrollbar`]
//! and give it the list id so it can find the scroll position. See
//! [`crate::materialize::components::scrollbar`].
//!
//! [`Scrollbar`]: gpui_base::Scrollbar

use std::{
    cell::Cell,
    ops::Range,
    rc::{Rc, Weak},
};

use gpui::{
    AnyElement, App, Axis, Bounds, Context, ElementId, Empty, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, Refineable as _, Render, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, Window, canvas, div,
};
use gpui_base::{VirtualListScrollHandle, h_virtual_list, v_virtual_list};

use crate::{
    engine::ShellRuntime,
    materialize::{
        Behavior, Children, StateStyles,
        components::scrollbar::{SharedScroll, shared_scroll_position},
        materialize_subtree, warn_ignored_key, warn_unhonoured_a11y,
    },
    spec::{CallbackId, VirtualListSpec},
};

/// Warns about ordinary children and state styles on lazy lists, including
/// those in [`super::list`]. The item renderer supplies all rows and the list
/// has no interactive state of its own.
pub(in crate::materialize) fn warn_lazy_list_misuse(
    name: &str,
    children: &Children,
    states: &StateStyles,
) {
    if !children.is_empty() {
        tracing::warn!(
            "children are dropped on a {name}: its contents are whatever the item renderer \
             returns"
        );
    }
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles are ignored on a {name}: it has no interactive state of its own. \
             Put them on the rows the item renderer returns, or on an element around the list"
        );
    }
}

struct VirtualItems;

impl Render for VirtualItems {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::materialize) fn virtual_list(
    runtime: &Rc<ShellRuntime>,
    spec: &VirtualListSpec,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let name = match spec.axis() {
        Axis::Vertical => "v_virtual_list",
        Axis::Horizontal => "h_virtual_list",
    };
    warn_ignored_key(&behavior, name);
    // `VirtualList` supports styles but exposes no `Interactivity` for focus,
    // roles, or pointer states.
    warn_unhonoured_a11y(&behavior, name, &[]);
    warn_lazy_list_misuse(name, &children, &states);

    let identity = ElementId::Name(SharedString::from(spec.id().to_owned()));
    let scroll = scroll_position(runtime, &behavior, &identity, window, cx);
    let host = window.use_keyed_state((identity.clone(), "virtual-list"), cx, |_, _| VirtualItems);

    // Weak, so an element outliving its runtime renders nothing rather than
    // keeping the VM alive for the length of a frame.
    let weak = Rc::downgrade(runtime);
    let get_key = spec.get_key();
    let render_items = spec.render_items();
    let handlers = ItemHandlers {
        click: behavior.on_item_click,
        secondary_click: behavior.on_item_secondary_click,
    };
    let describe = move |_: &mut VirtualItems,
                         range: Range<usize>,
                         window: &mut Window,
                         cx: &mut Context<VirtualItems>| {
        render_range(&weak, get_key, render_items, handlers, range, window, cx)
    };

    let sizes = spec.sizes().clone();
    let mut list = match spec.axis() {
        Axis::Vertical => v_virtual_list(host, identity, sizes, describe),
        Axis::Horizontal => h_virtual_list(host, identity, sizes, describe),
    }
    .track_scroll(&scroll);

    if let Some(index) = behavior.item_to_measure_index {
        list = list.with_item_to_measure_index(index);
    }

    list.style().refine(&refinement);
    list.into_any_element()
}

/// Returns the retained scroll handle and publishes its position under the
/// list id. The handle retains the item count, content size from the last
/// prepaint, and any pending `scroll_to_item` request. A new handle each frame
/// would lose requests made between frames.
///
/// A `Scrollbar` built before the list on the first frame gets its own initial
/// position. It picks up the list's position on the next frame once layout has
/// measured the viewport.
fn scroll_position(
    runtime: &Rc<ShellRuntime>,
    behavior: &Behavior,
    identity: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> VirtualListScrollHandle {
    let owned = behavior.virtual_scroll.and_then(|handle| {
        let scroll = runtime.entities().virtual_scroll(handle);
        if scroll.is_none() {
            tracing::error!("virtual list scroll handle {handle} is no longer live");
        }
        scroll
    });

    let scroll = owned.unwrap_or_else(|| {
        window
            .use_keyed_state((identity.clone(), "virtual-list-scroll"), cx, |_, _| {
                VirtualListScrollHandle::new()
            })
            .read(cx)
            .clone()
    });

    shared_scroll_position(identity, window, cx).update(cx, |shared, _| {
        *shared = SharedScroll::Handle(scroll.base_handle().clone())
    });

    scroll
}

/// Asks the script to describe a range of items and builds the elements. Both
/// steps count against the frame budget and are timed together. See
/// [`crate::metrics`].
pub(in crate::materialize) fn render_range(
    runtime: &Weak<ShellRuntime>,
    get_key: CallbackId,
    render_items: CallbackId,
    handlers: ItemHandlers,
    range: Range<usize>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let Some(runtime) = runtime.upgrade() else {
        return Vec::new();
    };

    runtime.metrics().time_frame_script(|| {
        let Some(described) =
            runtime.render_virtual_items(render_items, get_key, range.clone(), window, cx)
        else {
            return Vec::new();
        };

        // Base pairs returned elements with the requested range. Report a
        // count mismatch here before Base leaves missing rows blank or drops
        // the extras.
        if described.roots().len() != range.len() {
            tracing::warn!(
                "a virtual list's item renderer returned {} elements for items {}..{}; it is \
                 called once per visible range and must return one element per item in it",
                described.roots().len(),
                range.start,
                range.end
            );
        }

        described
            .roots()
            .iter()
            .zip(described.keys())
            .map(|(root, key)| {
                let item = materialize_subtree(&runtime, described.arena(), *root, window, cx);
                if handlers.is_empty() {
                    item
                } else {
                    clickable(item, key.clone(), handlers, &runtime)
                }
            })
            .collect()
    })
}

/// Optional list handlers. If neither is set, the list uses the rows directly
/// without adding hitboxes.
#[derive(Clone, Copy, Default)]
pub(in crate::materialize) struct ItemHandlers {
    /// `on_item_click` receives the item key.
    pub(in crate::materialize) click: Option<CallbackId>,
    /// `on_item_secondary_click` receives the key and right button press.
    pub(in crate::materialize) secondary_click: Option<CallbackId>,
}

impl ItemHandlers {
    fn is_empty(self) -> bool {
        self.click.is_none() && self.secondary_click.is_none()
    }
}

/// Wraps a row in a hitbox with the stable item key as its id. The index only
/// locates the row in the current range.
///
/// `size_full` makes the entire row clickable. During prepaint Base gives the
/// row a definite size. During min-content measurement the percentage has no
/// parent size to resolve against and falls back to the content. The wrapper
/// therefore cannot inflate the estimated cross-axis size.
///
/// A secondary press uses the row bounds for `local_position`, just as other
/// elements use their own bounds.
fn clickable(
    item: AnyElement,
    key: String,
    handlers: ItemHandlers,
    runtime: &Rc<ShellRuntime>,
) -> AnyElement {
    let mut row = div()
        .id(ElementId::Name(SharedString::from(format!(
            "gpui-shell-virtual-item:{key}"
        ))))
        .size_full();
    if let Some(callback) = handlers.secondary_click {
        let runtime = Rc::downgrade(runtime);
        let key = key.clone();
        let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let writer = Rc::clone(&bounds);
        row = row
            // Capture the visible bounds during paint. Prepaint also runs
            // during measurement.
            //
            // An absolutely positioned child without insets starts where it
            // would sit in normal flow. Put the canvas first or its origin
            // will be a row too low and pointer coordinates will be offset by
            // the row height.
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, _, _| writer.set(Some(bounds)),
                )
                .absolute()
                .size_full(),
            )
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                if let Some(runtime) = runtime.upgrade() {
                    runtime.dispatch_item_mouse_button(
                        callback,
                        &key,
                        event.button,
                        event.position,
                        event.click_count,
                        event.modifiers,
                        bounds.get(),
                        window,
                        cx,
                    );
                }
            });
    }
    row = row.child(item);
    if let Some(callback) = handlers.click {
        let runtime = Rc::downgrade(runtime);
        let key = key.clone();
        row = row.on_click(move |_, window, cx| {
            if let Some(runtime) = runtime.upgrade() {
                runtime.dispatch_item_key(callback, &key, window, cx);
            }
        });
    }
    row.into_any_element()
}
