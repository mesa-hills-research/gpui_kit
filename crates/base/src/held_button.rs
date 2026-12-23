use std::rc::Rc;

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
#[cfg(target_family = "wasm")]
use web_time::Instant;

use gpui::{
    App, Bounds, Context, Entity, Hitbox, HitboxBehavior, IntoElement, LongPressEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollWheelEvent, Styled as _, Task,
    TouchDragEvent, TouchPhase, Window, canvas,
};

use crate::{
    async_util::timer_ms,
    behavior::{HeldButton, HoldToRepeat},
};

/// Takes a number of steps.
#[doc(hidden)]
pub type StepHandler = Rc<dyn Fn(u32, &mut Window, &mut App)>;

/// Makes the button around it step when it's pressed, and again and again while it's held. Add it to a
/// button that has an ID, whose `on_click` then ignores the mouse.
#[doc(hidden)]
pub fn repeat_while_held(numbers: HoldToRepeat, on_step: StepHandler) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let state =
                window.use_keyed_state("held-button", cx, |_, cx| HeldState::new(numbers, cx));
            state.update(cx, |state, _| {
                state.bounds = bounds;
                state.on_step = Some(on_step);
                if state.button.wake_at().is_none() {
                    state.button = HeldButton::new(numbers);
                }
            });
            (state, window.insert_hitbox(bounds, HitboxBehavior::Normal))
        },
        |_, (state, hitbox), window, _| listen(state, hitbox, window),
    )
    .absolute()
    .inset_0()
}

struct HeldState {
    button: HeldButton,
    /// The time that the button counts from.
    epoch: Instant,
    bounds: Bounds<Pixels>,
    /// The latest handler. The one of the frame with the press may go by a value that has changed.
    on_step: Option<StepHandler>,
    timer: Option<Task<()>>,
    /// For a finger, whether it has become a long press. Until then it may still scroll, and nothing
    /// says so if the system takes the touch away.
    is_long_press: Option<bool>,
    /// Whether the window has been active during the press. If it isn't any more, the release may go
    /// elsewhere. Some popups never are.
    was_active: bool,
}

impl HeldState {
    fn new(numbers: HoldToRepeat, cx: &mut Context<Self>) -> Self {
        Self {
            button: HeldButton::new(numbers),
            epoch: cx.background_executor().now(),
            bounds: Bounds::default(),
            on_step: None,
            timer: None,
            is_long_press: None,
            was_active: false,
        }
    }

    fn now(&self, cx: &App) -> f64 {
        let now = cx.background_executor().now();
        now.duration_since(self.epoch).as_secs_f64() * 1000.
    }
}

fn step(state: &Entity<HeldState>, steps: u32, window: &mut Window, cx: &mut App) {
    if steps > 0
        && let Some(on_step) = state.read(cx).on_step.clone()
    {
        on_step(steps, window, cx);
    }
}

fn press(state: &Entity<HeldState>, is_touch: bool, window: &mut Window, cx: &mut App) {
    let held = state.downgrade();
    let steps = state.update(cx, |state, cx| {
        let steps = state.button.press(state.now(cx), is_touch);
        state.is_long_press = is_touch.then_some(false);
        state.was_active = window.is_window_active();
        state.timer = Some(window.spawn(cx, async move |cx| {
            loop {
                let due = held.update(cx, |state, cx| {
                    let at = state.button.wake_at()?;
                    Some((at, timer_ms(at - state.now(cx), cx)))
                });
                let Ok(Some((at, timer))) = due else {
                    return;
                };
                timer.await;
                let went_on = cx.update(|window, cx| {
                    let Some(state) = held.upgrade() else {
                        return;
                    };
                    let steps = state.update(cx, |state, cx| {
                        let is_active = window.is_window_active();
                        let was_left = state.was_active && !is_active;
                        state.was_active |= is_active;
                        if state.is_long_press == Some(false) || was_left {
                            state.button.cancel();
                        }
                        let time = state.now(cx).max(at);
                        let steps = state.button.wake(time);
                        // A pointer that slides off the button holds it still.
                        let is_over = state.bounds.contains(&window.mouse_position());
                        if is_over { steps } else { 0 }
                    });
                    step(&state, steps, window, cx);
                });
                if went_on.is_err() {
                    return;
                }
            }
        }));
        steps
    });
    step(state, steps, window, cx);
}

fn release(state: &Entity<HeldState>, window: &mut Window, cx: &mut App) {
    let steps = state.update(cx, |state, _| {
        state.timer = None;
        state.button.release()
    });
    step(state, steps, window, cx);
}

fn listen(state: Entity<HeldState>, hitbox: Hitbox, window: &mut Window) {
    window.on_mouse_event({
        let (state, hitbox) = (state.clone(), hitbox.clone());
        move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                press(&state, false, window, cx);
            }
        }
    });
    window.on_mouse_event({
        let state = state.clone();
        move |event: &MouseUpEvent, phase, window, cx| {
            if phase.capture()
                && event.button == MouseButton::Left
                && state.read(cx).button.wake_at().is_some()
            {
                release(&state, window, cx);
            }
        }
    });

    // The release may have gone to another window.
    window.on_mouse_event({
        let state = state.clone();
        move |event: &MouseMoveEvent, phase, window, cx| {
            let is_held_by_mouse = {
                let state = state.read(cx);
                state.button.wake_at().is_some() && state.is_long_press.is_none()
            };
            if phase.capture() && is_held_by_mouse && event.pressed_button.is_none() {
                release(&state, window, cx);
            }
        }
    });

    // A finger that lifts soon is a tap, which comes as a press and a release of the mouse. One that
    // stays is a long press, and one that moves scrolls.
    window.on_mouse_event({
        let (state, hitbox) = (state.clone(), hitbox.clone());
        move |event: &TouchDragEvent, phase, window, cx| {
            if phase.bubble() && event.phase == TouchPhase::Started && hitbox.is_hovered(window) {
                press(&state, true, window, cx);
            }
        }
    });
    window.on_mouse_event({
        let (state, hitbox) = (state.clone(), hitbox);
        move |event: &LongPressEvent, phase, window, cx| {
            if !phase.bubble() || state.read(cx).button.wake_at().is_none() {
                return;
            }
            match event.phase {
                TouchPhase::Started if hitbox.is_hovered(window) => {
                    state.update(cx, |state, _| state.is_long_press = Some(true));
                    window.prevent_default();
                    cx.stop_propagation();
                }
                TouchPhase::Ended => release(&state, window, cx),
                TouchPhase::Cancelled => cancel(&state, cx),
                _ => {}
            }
        }
    });
    window.on_mouse_event(move |_: &ScrollWheelEvent, phase, _, cx| {
        if phase.capture() && state.read(cx).button.is_waiting_for_finger() {
            cancel(&state, cx);
        }
    });
}

fn cancel(state: &Entity<HeldState>, cx: &mut App) {
    state.update(cx, |state, _| {
        state.timer = None;
        state.button.cancel();
    });
}
