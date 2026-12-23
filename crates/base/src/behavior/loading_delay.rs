use std::{cell::RefCell, rc::Rc, time::Duration};

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
#[cfg(target_family = "wasm")]
use web_time::Instant;

use gpui::{Context, Task};

use crate::async_util::timer_ms;

super::numbers! {
    /// When a component shows that it's loading.
    ///
    /// Quick work shows nothing, because a spinner that comes and goes at once only flickers. The
    /// component ignores presses from the start all the same, and the result of the work is never
    /// held back. When it's off, the spinner shows for exactly as long as the work takes.
    pub struct LoadingDelay {
        /// How long the work has to take before the component shows it. The default is 200 ms.
        show_after: Duration,
        /// How long a spinner stays once it shows. The default is 300 ms.
        stay_for: Duration,
    }
}

impl LoadingDelay {
    /// Chromium waits as long before its own spinners.
    const SHOW_AFTER: Duration = Duration::from_millis(200);

    /// React keeps the placeholder of a page that loads for as long.
    const STAY_FOR: Duration = Duration::from_millis(300);
}

/// Decides when a loading indicator shows. Times are in milliseconds from any fixed start.
#[derive(Debug, Default)]
struct Indicator {
    show_after: f64,
    stay_for: f64,
    /// When the work started.
    since: Option<f64>,
    /// When the work ended, while the indicator stays.
    end: Option<f64>,
    /// When the indicator came up.
    shown: Option<f64>,
}

impl Indicator {
    fn set_numbers(&mut self, delay: LoadingDelay) {
        let ms = |duration: Duration| duration.as_secs_f64() * 1000.;
        self.show_after = ms(delay.show_after.unwrap_or(LoadingDelay::SHOW_AFTER));
        self.stay_for = ms(delay.stay_for.unwrap_or(LoadingDelay::STAY_FOR));
    }

    fn start(&mut self, time: f64) {
        self.wake(time);
        self.since.get_or_insert(time);
        self.end = None;
        // With a delay of 0 it's due at once.
        self.wake(time);
    }

    fn stop(&mut self, time: f64) {
        if self.shown.is_none() {
            // Work that ends before the indicator is due never shows it, also when a timer is late.
            self.since = None;
        } else {
            self.end.get_or_insert(time);
            self.wake(time);
        }
    }

    fn is_visible(&self) -> bool {
        self.shown.is_some()
    }

    /// When to call [`Self::wake`].
    fn wake_at(&self) -> Option<f64> {
        match (self.shown, self.end) {
            (None, _) => Some(self.since? + self.show_after),
            (Some(shown), end) => Some(end?.max(shown + self.stay_for)),
        }
    }

    fn wake(&mut self, time: f64) {
        if self.wake_at().is_none_or(|at| time < at) {
            return;
        }
        if self.shown.is_none() {
            self.shown = Some(time);
        } else {
            (self.since, self.end, self.shown) = (None, None, None);
        }
    }
}

/// Whether one component shows that it's loading. Keep it as long as the component.
#[doc(hidden)]
#[derive(Default)]
pub struct LoadingState {
    indicator: Rc<RefCell<Indicator>>,
    /// The time that the indicator counts from.
    epoch: Option<Instant>,
    /// The timer for the indicator's next change, and the time it's set for.
    timer: Option<(f64, Task<()>)>,
}

impl LoadingState {
    /// Whether the component is loading or still shows that it was. Otherwise there's no need to
    /// call [`Self::shows`].
    pub fn is_active(&self) -> bool {
        self.indicator.borrow().since.is_some()
    }

    /// Returns whether the component shows that it's loading. Call it on every render while the
    /// component is loading or [`Self::is_active`]. It notifies `T` when the answer changes.
    pub fn shows<T: 'static>(
        &mut self,
        is_loading: bool,
        delay: Option<LoadingDelay>,
        cx: &mut Context<T>,
    ) -> bool {
        let Some(delay) = delay else {
            if self.is_active() {
                *self = Self::default();
            }
            return is_loading;
        };
        let now = cx.background_executor().now();
        let epoch = *self.epoch.get_or_insert(now);
        let time = now.duration_since(epoch).as_secs_f64() * 1000.;
        let mut indicator = self.indicator.borrow_mut();
        indicator.set_numbers(delay);
        if is_loading {
            indicator.start(time);
        } else if indicator.since.is_some() {
            indicator.stop(time);
        }

        let wake_at = indicator.wake_at();
        if self.timer.as_ref().map(|(at, _)| *at) != wake_at {
            self.timer = wake_at.map(|at| {
                let timer = timer_ms(at - time, cx);
                let indicator = self.indicator.clone();
                let task = cx.spawn(async move |this, cx| {
                    timer.await;
                    indicator.borrow_mut().wake(at);
                    _ = this.update(cx, |_, cx| cx.notify());
                });
                (at, task)
            });
        }
        indicator.is_visible()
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
        loading_delay: Numbers,
    }

    #[derive(Default, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Numbers {
        show_after: Option<f64>,
        stay_for: Option<f64>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Input {
        Start(bool),
        Stop(bool),
        Tick(bool),
    }

    #[derive(Deserialize)]
    struct Step {
        at: f64,
        #[serde(flatten)]
        input: Input,
    }

    #[test]
    fn paths() {
        paths::play(
            "loading-delay",
            |file: File| {
                let mut indicator = Indicator::default();
                indicator.set_numbers(LoadingDelay::new());
                let numbers = file.loading_delay;
                indicator.show_after = numbers.show_after.unwrap_or(indicator.show_after);
                indicator.stay_for = numbers.stay_for.unwrap_or(indicator.stay_for);
                indicator
            },
            |indicator, step: Step| {
                match step.input {
                    Input::Start(true) => indicator.start(step.at),
                    Input::Stop(true) => indicator.stop(step.at),
                    Input::Tick(true) => indicator.wake(step.at),
                    input => panic!("{input:?}"),
                }
                json!({ "visible": indicator.is_visible(), "wakeAt": indicator.wake_at() })
            },
        );
    }
}
