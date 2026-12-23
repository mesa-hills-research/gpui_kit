use std::cell::Cell;

use gpui::{
    App, Bounds, ElementId, HitboxBehavior, IntoElement, MouseDownEvent, Pixels, Styled as _,
    Window, canvas,
};
use gpui_base::behavior::{Behavior, LoadingDelay, LoadingState, Setting};

use crate::scoped::scoped;

thread_local! {
    static HAS_WAITED: Cell<bool> = const { Cell::new(false) };
}

/// Lets the spinners and skeletons in `element` show at once. A list waits before it renders its
/// loading view, so they don't wait once more.
pub(crate) fn after_loading_delay(element: impl IntoElement) -> impl IntoElement {
    scoped(element, |layout| {
        let outer = HAS_WAITED.replace(true);
        layout();
        HAS_WAITED.set(outer);
    })
}

/// The delay of a component that's being rendered, or `None` if it shows at once.
pub(crate) fn resolve_loading_delay(
    loading_delay: Setting<LoadingDelay>,
    cx: &App,
) -> Option<LoadingDelay> {
    loading_delay
        .resolve(Behavior::global(cx).loading_delay)
        .filter(|_| !HAS_WAITED.get())
}

/// Whether a component shows that it's loading. `id` keeps the time between frames, so call this on
/// every render.
pub(crate) fn shows_loading(
    id: impl Into<ElementId>,
    is_loading: bool,
    loading_delay: Setting<LoadingDelay>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    // Without a delay it leaves the state alone, which another spinner in the same place may use.
    let Some(delay) = resolve_loading_delay(loading_delay, cx) else {
        return is_loading;
    };
    let state = window.use_keyed_state(id, cx, |_, _| LoadingState::default());
    (is_loading || state.read(cx).is_active())
        && state.update(cx, |state, cx| state.shows(is_loading, Some(delay), cx))
}

/// Keeps presses from what's under it. A list that loads still shows its old rows for a moment, and
/// they do nothing any more.
pub(crate) fn press_barrier() -> impl IntoElement {
    canvas(
        |bounds: Bounds<Pixels>, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        |_, hitbox, window, _| {
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                if phase.capture() && hitbox.is_hovered(window) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
