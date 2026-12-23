//! Cross-platform async channel primitives for native and WASM targets, and timers.

use std::time::Duration;

use gpui::{App, Task};

#[cfg(not(target_family = "wasm"))]
pub use smol::channel::{Receiver, Sender, unbounded};

#[cfg(target_family = "wasm")]
pub use async_channel::{Receiver, Sender, unbounded};

/// Finishes after `delay` milliseconds. An application can ask for any delay, so a negative one and
/// NaN count as 0, and nothing waits longer than a day.
pub fn timer_ms(delay: f64, cx: &App) -> Task<()> {
    const DAY: f64 = 86_400_000.;
    let delay = if delay > 0. { delay.min(DAY) } else { 0. };
    cx.background_executor()
        .timer(Duration::from_secs_f64(delay / 1000.))
}
