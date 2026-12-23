use std::time::Duration;

super::numbers! {
    /// How a step button repeats while it's held.
    ///
    /// The button steps as soon as it's pressed. If it's still held after a delay, it goes on. When it's
    /// off, the button steps once, when it's let go.
    pub struct HoldToRepeat {
        /// How long the button has to be held before it repeats. The default is 400 ms.
        delay: Duration,
        /// The time between two steps. The default is 60 ms, and less than 16 ms counts as 16.
        every: Duration,
        /// Whether a button that changes a number takes five steps at once after 2 s, at half the pace.
        /// It then stops at multiples of five steps. The default is `true`.
        speed_up: bool,
    }
}

impl HoldToRepeat {
    /// React Aria's numbers.
    const DELAY: Duration = Duration::from_millis(400);
    const EVERY: Duration = Duration::from_millis(60);
}

/// A finger may be about to scroll, so its first step waits this long, or until it lifts.
const TOUCH_DELAY: f64 = 600.;

/// How long the button is held before it takes bigger steps.
const SPEED_UP_AFTER: f64 = 2000.;

/// How many steps a bigger step is.
const BIG_STEP: u32 = 5;

/// The least time between two steps. A screen shows no more than one of them in it.
const LEAST_EVERY: f64 = 16.;

/// Decides when a held button steps. Times are in milliseconds from any fixed start.
#[doc(hidden)]
#[derive(Debug)]
pub struct HeldButton {
    delay: f64,
    every: f64,
    speed_up: bool,
    pressed_at: Option<f64>,
    wake_at: Option<f64>,
    has_stepped: bool,
}

impl HeldButton {
    pub fn new(numbers: HoldToRepeat) -> Self {
        let ms = |duration: Duration| duration.as_secs_f64() * 1000.;
        Self {
            delay: ms(numbers.delay.unwrap_or(HoldToRepeat::DELAY)),
            every: ms(numbers.every.unwrap_or(HoldToRepeat::EVERY)).max(LEAST_EVERY),
            speed_up: numbers.speed_up.unwrap_or(true),
            pressed_at: None,
            wake_at: None,
            has_stepped: false,
        }
    }

    /// The button went down, under a finger or a mouse button. Returns how many steps to take now.
    pub fn press(&mut self, time: f64, is_touch: bool) -> u32 {
        let delay = if is_touch {
            self.delay.max(TOUCH_DELAY)
        } else {
            self.delay
        };
        self.pressed_at = Some(time);
        self.wake_at = Some(time + delay);
        self.has_stepped = !is_touch;
        u32::from(!is_touch)
    }

    /// When to call [`Self::wake`].
    pub fn wake_at(&self) -> Option<f64> {
        self.wake_at
    }

    /// Returns how many steps to take now. A late timer doesn't make up for the time.
    pub fn wake(&mut self, time: f64) -> u32 {
        let Some(pressed_at) = self.pressed_at else {
            return 0;
        };
        if self.wake_at.is_none_or(|at| time < at) {
            return 0;
        }
        self.has_stepped = true;
        let is_fast = self.speed_up && time - pressed_at >= SPEED_UP_AFTER;
        self.wake_at = Some(time + if is_fast { self.every * 2. } else { self.every });
        if is_fast { BIG_STEP } else { 1 }
    }

    /// The button was let go. Returns how many steps to take now, which is one for a finger that lifts
    /// before its first step.
    pub fn release(&mut self) -> u32 {
        let is_late = self.is_waiting_for_finger();
        self.cancel();
        u32::from(is_late)
    }

    /// Whether a finger is down that hasn't stepped yet.
    pub fn is_waiting_for_finger(&self) -> bool {
        self.pressed_at.is_some() && !self.has_stepped
    }

    /// The press became something else, such as a scroll.
    pub fn cancel(&mut self) {
        self.pressed_at = None;
        self.wake_at = None;
    }
}

/// Moves `value` by `steps`, up or down. More than one step at once stops at a multiple of them.
#[doc(hidden)]
pub fn step_by(value: f64, steps: u32, is_up: bool) -> f64 {
    let size = f64::from(steps);
    match (steps, is_up) {
        (0, _) => value,
        (1, true) => value + 1.,
        (1, false) => value - 1.,
        (_, true) => ((value / size).floor() + 1.) * size,
        (_, false) => ((value / size).ceil() - 1.) * size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::paths;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct File {
        #[serde(default)]
        hold_to_repeat: Numbers,
        value: f64,
        #[serde(default)]
        down: bool,
    }

    #[derive(Default, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Numbers {
        delay: Option<u64>,
        every: Option<u64>,
        speed_up: Option<bool>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Step {
        at: f64,
        #[serde(default)]
        press: bool,
        #[serde(default)]
        touch: bool,
        #[serde(default)]
        tick: bool,
        #[serde(default)]
        release: bool,
    }

    #[test]
    fn paths() {
        paths::play(
            "hold-to-repeat",
            |file: File| {
                let numbers = file.hold_to_repeat;
                let numbers = HoldToRepeat {
                    delay: numbers.delay.map(Duration::from_millis),
                    every: numbers.every.map(Duration::from_millis),
                    speed_up: numbers.speed_up,
                };
                (HeldButton::new(numbers), file.value, !file.down)
            },
            |(button, value, is_up), step: Step| {
                let steps = match (step.press, step.tick, step.release) {
                    (true, false, false) => button.press(step.at, step.touch),
                    (false, true, false) => button.wake(step.at),
                    (false, false, true) => button.release(),
                    _ => panic!("one input per step"),
                };
                *value = step_by(*value, steps, *is_up);
                json!({ "value": *value, "wakeAt": button.wake_at() })
            },
        );
    }

    #[test]
    fn a_held_button_never_spins() {
        let numbers = HoldToRepeat::new()
            .delay(Duration::ZERO)
            .every(Duration::ZERO);
        let mut button = HeldButton::new(numbers);
        assert_eq!(button.press(0., false), 1);
        assert_eq!(button.wake(0.), 1);
        assert_eq!(button.wake_at(), Some(16.));

        let mut button = HeldButton::new(HoldToRepeat::new().delay(Duration::MAX));
        button.press(0., false);
        assert_eq!(button.wake(1e12), 0);
    }
}
