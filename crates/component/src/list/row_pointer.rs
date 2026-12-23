use gpui::{
    App, Context, Hitbox, HitboxBehavior, IntoElement, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Styled as _, WeakEntity, Window, canvas, px,
};
use gpui_base::{
    GlobalState, NearItem,
    behavior::{ListPress, Over, PointerRest, Release},
};

use crate::{VirtualListScrollHandle, list::ListBehavior, scroll::Scrollbar};

/// Where the pointer is in a list that's drawn as a virtual list.
#[derive(Debug, Default)]
pub(crate) struct RowPointer {
    rest: PointerRest,
    /// The item that the list was last told the pointer is on.
    on: Option<NearItem>,
    /// The press of the left mouse button that brought the list up or began in it, and the item it
    /// began on.
    press: Option<(ListPress, Option<NearItem>)>,
}

impl RowPointer {
    /// For a list that just came up.
    fn new(window: &Window, cx: &App) -> Self {
        // The button that opened the list may still be down.
        let held = GlobalState::held_mouse_button(cx);
        let held = held.filter(|(button, _)| *button == MouseButton::Left);
        Self {
            rest: PointerRest::at(window.mouse_position()),
            on: None,
            press: held.map(|(_, at)| (ListPress { at, opened: true }, None)),
        }
    }

    /// A key moved the highlight or changed the rows.
    pub(crate) fn key(&mut self) {
        self.rest.key();
        self.on = None;
    }

    pub(crate) fn is_waiting(&self) -> bool {
        self.rest.is_waiting()
    }
}

/// A view with a list that follows the pointer.
pub(crate) trait FollowsPointer: Sized + 'static {
    fn row_pointer(&mut self) -> &mut RowPointer;
    fn list_behavior(&self) -> ListBehavior;
    fn list_handle(&self) -> &VirtualListScrollHandle;

    /// The pointer is on another item now, or on none.
    fn on_point(&mut self, on: Option<NearItem>, window: &mut Window, cx: &mut Context<Self>);

    /// An item was chosen by a click in the space beside it, or by letting go of a press from
    /// elsewhere. The item reports the clicks on itself.
    fn on_choose(
        &mut self,
        ix: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    );

    /// Whether a press can open the list or begin on another item, and choose the one it's let go on.
    fn drags_to_choose(&self) -> bool {
        false
    }

    /// Whether the item is the highlighted one, which letting go chooses.
    fn is_highlighted(&self, _: usize) -> bool {
        true
    }

    /// Whether `position` is in the popup around the list, or on what opened it.
    fn is_in_popup(&self, _: Point<Pixels>) -> bool {
        true
    }

    /// The press that opened the list ended outside it.
    fn on_drag_out(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    /// The item that `position` belongs to.
    fn item_at(&self, position: Point<Pixels>, cx: &Context<Self>) -> Option<NearItem> {
        let item = self.list_handle().item_near(position)?;
        let is_filled = self.list_behavior().fills_gaps(cx) && !self.is_on_scrollbar(position);
        (item.is_on_item || is_filled).then_some(item)
    }

    fn is_on_scrollbar(&self, position: Point<Pixels>) -> bool {
        let handle = self.list_handle();
        let right = handle.bounds().right();
        handle.max_offset().y > px(0.) && position.x >= right - Scrollbar::width()
    }

    fn pointer_moved(
        &mut self,
        position: Point<Pixels>,
        is_hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(slack) = self.list_behavior().pointer_slack(cx) {
            let rest = &mut self.row_pointer().rest;
            let was_waiting = rest.is_waiting();
            if !rest.moved(position, slack) {
                return;
            }
            if was_waiting {
                // The rows show the pointer again.
                cx.notify();
            }
        }
        self.point_at(position, is_hovered, window, cx);
    }

    fn released(
        &mut self,
        event: &MouseUpEvent,
        is_hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((press, from)) = self.row_pointer().press.take() else {
            return;
        };
        let to = is_hovered.then(|| self.item_at(event.position, cx));
        let to = to.flatten();
        // GPUI reports a click if the item itself was pressed and released.
        let is_same = matches!((from, to), (Some(from), Some(to)) if from.ix == to.ix);
        let is_on_item = |item: Option<NearItem>| item.is_some_and(|item| item.is_on_item);
        if cx.has_active_drag() || is_same && is_on_item(from) && is_on_item(to) {
            return;
        }
        if !self.drags_to_choose() {
            if let Some(to) = to.filter(|_| is_same) {
                self.on_choose(to.ix, event.modifiers, window, cx);
            }
            return;
        }
        let to =
            to.filter(|to| self.is_highlighted(to.ix) && !self.is_on_scrollbar(event.position));
        let over = match to {
            Some(_) => Over::Row,
            None if is_hovered || self.is_in_popup(event.position) => Over::List,
            None => Over::Outside,
        };
        match (press.release(event.position, over), to) {
            (Release::Choose, Some(to)) => self.on_choose(to.ix, event.modifiers, window, cx),
            (Release::Close, _) => self.on_drag_out(window, cx),
            _ => {}
        }
    }

    fn point_at(
        &mut self,
        position: Point<Pixels>,
        is_hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = is_hovered.then(|| self.item_at(position, cx)).flatten();
        if self.row_pointer().on != on {
            self.row_pointer().on = on;
            self.on_point(on, window, cx);
        }
    }
}

/// An element that follows the pointer for the view. Put it before the list, in an element of the
/// list's size.
pub(crate) fn follow_pointer<T: FollowsPointer>(cx: &mut Context<T>) -> impl IntoElement + use<T> {
    let view = cx.weak_entity();
    let came_up = view.clone();
    canvas(
        move |bounds, window, cx| {
            // This runs again only after a frame without the list.
            window.use_keyed_state("row-pointer", cx, |window, cx| {
                _ = came_up.update(cx, |view, cx| {
                    *view.row_pointer() = RowPointer::new(window, cx);
                });
            });
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        move |_, hitbox, window, cx| {
            // The rows may have moved under a pointer that didn't.
            let is_hovered = hitbox.is_hovered(window);
            let position = window.mouse_position();
            let has_moved = view.upgrade().is_some_and(|view| {
                view.update(cx, |view, cx| {
                    let on = is_hovered.then(|| view.item_at(position, cx)).flatten();
                    let pointer = view.row_pointer();
                    pointer.on.is_some() && on.is_some() && pointer.on != on
                })
            });
            if has_moved {
                let view = view.clone();
                window.defer(cx, move |window, cx| {
                    _ = view.update(cx, |view, cx| view.point_at(position, true, window, cx));
                });
            }
            listen(view, hitbox, window);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn listen<T: FollowsPointer>(view: WeakEntity<T>, hitbox: Hitbox, window: &mut Window) {
    window.on_mouse_event({
        let (view, hitbox) = (view.clone(), hitbox.clone());
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.capture() {
                let is_hovered = hitbox.is_hovered(window) && !cx.has_active_drag();
                _ = view.update(cx, |view, cx| {
                    view.pointer_moved(event.position, is_hovered, window, cx)
                });
            }
        }
    });
    window.on_mouse_event({
        let (view, hitbox) = (view.clone(), hitbox.clone());
        move |event: &MouseDownEvent, phase, window, cx| {
            if phase.capture() {
                let is_hovered = hitbox.is_hovered(window);
                _ = view.update(cx, |view, cx| {
                    view.row_pointer().rest.pressed(event.position);
                    view.point_at(event.position, is_hovered, window, cx);
                    let counts = is_hovered
                        && event.button == MouseButton::Left
                        && !view.is_on_scrollbar(event.position);
                    let press = ListPress {
                        at: event.position,
                        opened: false,
                    };
                    let pointer = view.row_pointer();
                    pointer.press = counts.then_some((press, pointer.on));
                });
            }
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase.bubble() && event.button == MouseButton::Left {
            let is_hovered = hitbox.is_hovered(window);
            _ = view.update(cx, |view, cx| view.released(event, is_hovered, window, cx));
        }
    });
}
