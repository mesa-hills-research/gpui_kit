use std::cell::Cell;
use std::rc::Rc;

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
#[cfg(target_family = "wasm")]
use web_time::Instant;

use gpui::{
    Along as _, AnyElement, App, Axis, Bounds, Context, Div, Entity, EntityId, ExternalPaths,
    Global, Hitbox, HitboxBehavior, InputEvent as _, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point, Styled as _,
    Task, WeakEntity, Window, canvas, div, px,
};

use crate::{
    ScrollbarHandle,
    async_util::timer_ms,
    behavior::{Behavior, EdgePull, EdgeScroll, Setting},
};

/// The most time that one frame scrolls for, in ms. A list doesn't jump after a slow frame.
const LONGEST_FRAME: f64 = 50.;

/// How a component scrolls during a drag.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct EdgeScrolling {
    pub setting: Setting<EdgeScroll>,
    kinds: Vec<DragKind>,
}

impl EdgeScrolling {
    /// Drags of a `T` scroll the list wherever they began.
    pub fn add<T: 'static>(&mut self) {
        self.kinds.push(DragKind::of::<T>());
    }

    /// Scrolls the list of `handle` for drags that began in it, files of other applications, and what
    /// was added. Put the element in one of the list's size, after the list.
    pub fn for_list(
        &self,
        handle: impl ScrollbarHandle,
        axis: Axis,
        cx: &App,
    ) -> Option<AnyElement> {
        let mut kinds = self.kinds.clone();
        kinds.push(DragKind::of::<ExternalPaths>());
        self.element(handle, axis, true, kinds, cx)
    }

    /// Scrolls the list of `handle` only for drags of this kind.
    pub fn only_for(
        &self,
        kind: DragKind,
        handle: impl ScrollbarHandle,
        axis: Axis,
        cx: &App,
    ) -> Option<AnyElement> {
        self.element(handle, axis, false, vec![kind], cx)
    }

    fn element(
        &self,
        handle: impl ScrollbarHandle,
        axis: Axis,
        own_drags: bool,
        kinds: Vec<DragKind>,
        cx: &App,
    ) -> Option<AnyElement> {
        let numbers = self.setting.resolve(Behavior::global(cx).edge_scroll)?;
        let list = scroll_at_edges(Rc::new(handle), axis, numbers, own_drags, kinds);
        Some(list.into_any_element())
    }
}

/// A kind of drag.
#[doc(hidden)]
#[derive(Clone)]
pub struct DragKind(Rc<dyn Fn(Div, Rc<Cell<bool>>) -> Div>);

impl DragKind {
    /// Drags of a `T`.
    pub fn of<T: 'static>() -> Self {
        Self::matching::<T>(|_, _| true)
    }

    /// Drags of a `T` that `matches`.
    pub fn matching<T: 'static>(matches: impl Fn(&T, &App) -> bool + 'static) -> Self {
        let matches = Rc::new(matches);
        Self(Rc::new(move |this, is_wanted| {
            let matches = matches.clone();
            this.on_drag_move::<T>(move |event, _, cx| {
                is_wanted.set(matches(event.drag(cx), cx));
            })
        }))
    }
}

/// The press or drag under way.
#[derive(Default)]
struct CurrentDrag {
    /// Whether it sets a size or a value, and so drops nothing.
    is_adjustment: bool,
    /// The list that it was over last. Past the edge of that one, it still scrolls it.
    list: Option<EntityId>,
}

impl Global for CurrentDrag {}

/// Call this when a drag begins that sets a size or a value, such as one of a slider. The list around it
/// then stays where it is.
#[doc(hidden)]
pub fn drag_adjusts(cx: &mut App) {
    cx.default_global::<CurrentDrag>().is_adjustment = true;
}

fn scroll_at_edges(
    handle: Rc<dyn ScrollbarHandle>,
    axis: Axis,
    numbers: EdgeScroll,
    own_drags: bool,
    kinds: Vec<DragKind>,
) -> impl IntoElement {
    // The kinds come first, so they've had their say when the list hears of a move.
    let is_wanted = Rc::new(Cell::new(false));
    let kinds = kinds
        .into_iter()
        .fold(div().absolute().size_0(), |this, DragKind(listen)| {
            listen(this, is_wanted.clone())
        });
    let list = canvas(
        move |bounds, window, cx| {
            let state = window.use_keyed_state("edge-scroll", cx, |_, cx| {
                EdgeScroller::new(handle.clone(), axis, cx)
            });
            state.update(cx, |state, _| {
                state.handle = handle;
                state.axis = axis;
                state.numbers = numbers;
                state.bounds = bounds;
            });
            (state, window.insert_hitbox(bounds, HitboxBehavior::Normal))
        },
        move |_, (state, hitbox), window, _| {
            listen(state, hitbox, own_drags, is_wanted, window);
        },
    )
    .absolute()
    .size_full();
    div().absolute().inset_0().child(kinds).child(list)
}

struct EdgeScroller {
    handle: Rc<dyn ScrollbarHandle>,
    axis: Axis,
    numbers: EdgeScroll,
    /// The list's bounds. Along the axis, those of the handle count.
    bounds: Bounds<Pixels>,
    pull: EdgePull,
    /// The time that the scroller counts from.
    epoch: Instant,
    /// Whether the press under way began in the list.
    began_here: bool,
    /// Runs when the drag has been near an edge for long enough.
    wait: Option<(f64, Task<()>)>,
    /// The time of the last frame, while the list scrolls.
    scrolled_at: Option<f64>,
    is_frame_due: bool,
}

impl EdgeScroller {
    fn new(handle: Rc<dyn ScrollbarHandle>, axis: Axis, cx: &mut Context<Self>) -> Self {
        Self {
            handle,
            axis,
            numbers: EdgeScroll::default(),
            bounds: Bounds::default(),
            pull: EdgePull::default(),
            epoch: cx.background_executor().now(),
            began_here: false,
            wait: None,
            scrolled_at: None,
            is_frame_due: false,
        }
    }

    fn now(&self, cx: &App) -> f64 {
        let now = cx.background_executor().now();
        now.duration_since(self.epoch).as_secs_f64() * 1000.
    }

    fn stop(&mut self) {
        self.pull.leave();
        self.wait = None;
        self.scrolled_at = None;
    }

    /// How fast the list scrolls now, or `None` if the drag isn't this list's.
    fn speed(&mut self, time: f64, window: &Window, cx: &Context<Self>) -> Option<f64> {
        let across = self.axis.invert();
        let pointer = window.mouse_position();
        let beside = pointer.along(across) - self.bounds.origin.along(across);
        let is_ours = cx.has_active_drag()
            && cx
                .try_global::<CurrentDrag>()
                .is_some_and(|drag| drag.list == Some(cx.entity_id()))
            && beside >= px(0.)
            && beside < self.bounds.size.along(across);
        if !is_ours {
            return None;
        }
        let view = self.handle.viewport_bounds();
        let view = (
            view.origin.along(self.axis).into(),
            view.size.along(self.axis).into(),
        );
        let at = pointer.along(self.axis).into();
        Some(self.pull.drag(at, view, self.numbers, time))
    }

    /// Where the list is after `elapsed` ms at `speed`. `None` if it's at that end already.
    fn scrolled(&self, speed: f64, elapsed: f64) -> Option<Point<Pixels>> {
        let handle = &self.handle;
        let room = handle.content_size() - handle.viewport_bounds().size;
        let end = -f64::from(room.along(self.axis)).max(0.);
        let offset = handle.offset();
        let now = f64::from(offset.along(self.axis));
        let is_at_end = if speed > 0. { now <= end } else { now >= 0. };
        (!is_at_end).then(|| {
            let to = (now - speed * elapsed / 1000.).clamp(end, 0.);
            offset.apply_along(self.axis, |_| px(to as f32))
        })
    }
}

fn listen(
    state: Entity<EdgeScroller>,
    hitbox: Hitbox,
    own_drags: bool,
    is_wanted: Rc<Cell<bool>>,
    window: &mut Window,
) {
    window.on_mouse_event({
        let (state, hitbox) = (state.clone(), hitbox.clone());
        move |event: &MouseDownEvent, phase, window, cx| {
            if phase.capture() {
                let began_here = event.button == MouseButton::Left && hitbox.is_hovered(window);
                let drag = cx.default_global::<CurrentDrag>();
                drag.is_adjustment = false;
                if began_here {
                    drag.list = Some(state.entity_id());
                } else if drag.list == Some(state.entity_id()) {
                    drag.list = None;
                }
                state.update(cx, |state, _| {
                    state.stop();
                    state.began_here = began_here;
                });
            }
        }
    });
    window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
        if !phase.capture() || !cx.has_active_drag() {
            return;
        }
        let is_wanted = is_wanted.take();
        let began_here = own_drags && state.read(cx).began_here;
        let drag = cx.default_global::<CurrentDrag>();
        if !is_wanted && (!began_here || drag.is_adjustment) {
            return;
        }
        if hitbox.is_hovered(window) {
            drag.list = Some(state.entity_id());
        }
        moved(&state, None, window, cx);
    });
}

/// The drag moved, or it has been near an edge for long enough at `time`.
fn moved(state: &Entity<EdgeScroller>, time: Option<f64>, window: &mut Window, cx: &mut App) {
    state.update(cx, |state, cx| {
        let now = state.now(cx);
        let time = time.map_or(now, |time| time.max(now));
        let Some(speed) = state.speed(time, window, cx) else {
            state.stop();
            return;
        };
        if speed != 0. {
            state.wait = None;
            if state.scrolled_at.is_none() && state.scrolled(speed, 0.).is_some() {
                state.scrolled_at = Some(now);
                schedule_frame(state, window, cx);
            }
            return;
        }
        state.scrolled_at = None;
        let Some(at) = state.pull.starts_at() else {
            state.wait = None;
            return;
        };
        if state.wait.as_ref().is_some_and(|(due, _)| *due == at) {
            return;
        }
        let timer = timer_ms(at - now, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            timer.await;
            _ = cx.update(|window, cx| {
                if let Some(state) = this.upgrade() {
                    moved(&state, Some(at), window, cx);
                }
            });
        });
        state.wait = Some((at, task));
    });
}

fn schedule_frame(state: &mut EdgeScroller, window: &Window, cx: &Context<EdgeScroller>) {
    if !state.is_frame_due {
        state.is_frame_due = true;
        let state = cx.weak_entity();
        window.on_next_frame(move |window, cx| scroll(state, window, cx));
    }
}

/// Scrolls the list for the time since the last frame.
fn scroll(state: WeakEntity<EdgeScroller>, window: &mut Window, cx: &mut App) {
    let Some(state) = state.upgrade() else {
        return;
    };
    let is_scrolling = state.update(cx, |state, cx| {
        state.is_frame_due = false;
        if !cx.has_active_drag() {
            state.stop();
        }
        state.scrolled_at.is_some()
    });
    if !is_scrolling {
        return;
    }
    // The last frame moved the rows under a pointer that may lie still. Whoever follows the drag, such as
    // a place to drop it, hears of that as of a move.
    let moved = MouseMoveEvent {
        position: window.mouse_position(),
        pressed_button: Some(MouseButton::Left),
        modifiers: window.modifiers(),
    };
    window.dispatch_event(moved.to_platform_input(), cx);
    state.update(cx, |state, cx| {
        let now = state.now(cx);
        let Some(last) = state.scrolled_at else {
            return;
        };
        let elapsed = (now - last).clamp(0., LONGEST_FRAME);
        let speed = state.speed(now, window, cx).filter(|speed| *speed != 0.);
        let Some(to) = speed.and_then(|speed| state.scrolled(speed, elapsed)) else {
            state.scrolled_at = None;
            return;
        };
        state.handle.set_offset(to);
        state.scrolled_at = Some(now);
        window.refresh();
        schedule_frame(state, window, cx);
    });
}
