//! Keeps a press meant for something else from answering a dialog, a sheet, or a notification that has
//! just appeared.
//!
//! `crates/component/tests/dialog-presses` has the rule and recorded cases of it, which other
//! implementations of the rule can run too.

use std::time::Duration;

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
#[cfg(target_family = "wasm")]
use web_time::Instant;

use gpui::{
    AnyElement, App, AppContext as _, ElementId, Entity, FocusHandle, Hitbox, HitboxBehavior,
    IntoElement, MouseDownEvent, Pixels, Styled as _, Window, canvas,
};

use crate::{behavior::PressGuard, key_press::spend_key};

/// What the guard of one open dialog knows.
#[doc(hidden)]
pub struct GuardState {
    /// The dialog's own focus handle. A dialog that opens as another closes can take its place, and
    /// the handle tells them apart.
    dialog: Option<FocusHandle>,
    drawn_at: Instant,
    /// Whether the current run of clicks started after the dialog was drawn. One that started
    /// before was meant for something else.
    is_own_run: bool,
    /// Whether a press has counted. Every press after it does.
    has_let_press_in: bool,
}

impl GuardState {
    fn new(dialog: Option<FocusHandle>, cx: &App) -> Self {
        Self {
            dialog,
            drawn_at: cx.background_executor().now(),
            is_own_run: false,
            has_let_press_in: false,
        }
    }
}

/// The guard of an open dialog or sheet. Make it on every render.
#[derive(Clone)]
pub(crate) struct Guard {
    state: Entity<GuardState>,
    opened_by_key: bool,
    /// `None` lets everything in.
    duration: Option<Duration>,
}

impl Guard {
    /// `id` tells dialogs on top of each other apart.
    pub(crate) fn new(
        id: impl Into<ElementId>,
        dialog: Option<FocusHandle>,
        opened_by_key: bool,
        press_guard: Option<PressGuard>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let drawn = |cx: &App| {
            // Enter may have opened the dialog, and its repeats would answer it.
            spend_key(cx);
            GuardState::new(dialog.clone(), cx)
        };
        let state = window.use_keyed_state(id, cx, |_, cx| drawn(cx));
        if state.read(cx).dialog != dialog {
            let first = drawn(cx);
            state.update(cx, |state, _| *state = first);
        }
        Self {
            state,
            opened_by_key,
            duration: press_guard.map(PressGuard::duration),
        }
    }

    fn is_new(&self, cx: &App) -> bool {
        let age = cx.background_executor().now() - self.state.read(cx).drawn_at;
        self.duration.is_some_and(|duration| age < duration)
    }

    /// Whether a mouse button going down counts. `click_count` is 1 for the first press of a run of
    /// clicks.
    fn lets_press_in(&self, click_count: usize, cx: &mut App) -> bool {
        let is_new = self.is_new(cx);
        let is_off = self.duration.is_none();
        self.state.update(cx, |state, _| {
            state.is_own_run |= click_count <= 1;
            state.has_let_press_in |= is_off || state.is_own_run && !is_new;
            state.has_let_press_in
        })
    }

    /// Whether Enter counts. Delete and then Enter is a habit, so it does at once if a key opened
    /// the dialog. If it doesn't, holding it doesn't answer the dialog later either.
    pub(crate) fn lets_key_in(&self, cx: &App) -> bool {
        let is_let_in = self.opened_by_key || !self.is_new(cx);
        if !is_let_in {
            spend_key(cx);
        }
        is_let_in
    }

    /// Stops the presses that don't count before anything in the window hears of them. The window
    /// can still be moved by its title bar, which is above `top`.
    pub(crate) fn barrier(self, top: Pixels) -> impl IntoElement {
        self.stops(move |event, _, _| event.position.y >= top)
    }

    fn stops(
        self,
        is_guarded: impl Fn(&MouseDownEvent, &Hitbox, &Window) -> bool + 'static,
    ) -> impl IntoElement {
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase.capture()
                        && is_guarded(event, &hitbox, window)
                        && !self.lets_press_in(event.click_count, cx)
                    {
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
}

/// The guard of something that comes up without taking the focus, such as a notification. Make it when
/// that's first drawn, and pass it on to what takes its place on the screen.
#[doc(hidden)]
#[derive(Clone)]
pub struct AppearanceGuard(Entity<GuardState>);

impl AppearanceGuard {
    pub fn new(cx: &mut App) -> Self {
        Self(cx.new(|cx| GuardState::new(None, cx)))
    }

    /// Stops the presses on the element around it that come too soon. Put it in the element last, so it
    /// covers everything in there.
    pub fn cover(&self, press_guard: Option<PressGuard>) -> AnyElement {
        let guard = Guard {
            state: self.0.clone(),
            opened_by_key: false,
            duration: press_guard.map(PressGuard::duration),
        };
        guard
            .stops(|_, hitbox, window| hitbox.is_hovered(window))
            .into_any_element()
    }
}
