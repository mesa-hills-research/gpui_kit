//! A real-time performance HUD for GPUI applications. It shows frames per
//! second, a rolling frame time chart, and the GPU, CPU, and memory usage of
//! this process.
//!
//! GPUI records when each frame reaches the presentation stage and how long it
//! spends in `Window::draw`. The HUD reads both from the frame trace
//! ([`gpui::FrameTimingCollector`]). It measures the interval between frames
//! from their presentation timestamps, so the result agrees with the platform
//! overlay. For example, Metal's HUD counts the same drawables.
//!
//! The headline rate comes from the time GPUI actually spent in `Window::draw`.
//! This lets the HUD estimate how fast the window could redraw without driving
//! the frame loop itself.
//!
//! Use a flag to control when and where to render the HUD:
//!
//! ```no_run
//! # use gpui::{prelude::*, *};
//! # use gpui_fps::fps_monitor;
//! # struct Example { show_fps: bool }
//! # impl Render for Example {
//! fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
//!     div()
//!         .relative()
//!         .size_full()
//!         .child("your app")
//!         .when(self.show_fps, |this| this.child(fps_monitor(window, cx)))
//! }
//! # }
//! ```
//!
//! You can change the corner and frame budget on the returned [`FpsOverlay`].
//! To embed the HUD in your layout instead, use [`FpsMonitor`] directly. The
//! palette is fixed.
//!
//! Any GPUI application can use this crate without the rest of GPUI Kit.

#[cfg(not(target_family = "wasm"))]
mod gpu;
#[cfg(not(target_family = "wasm"))]
mod memory;
mod monitor;
mod overlay;
mod refresh;
mod sampler;
mod style;

pub use monitor::FpsMonitor;
pub use overlay::FpsOverlay;

use std::{collections::HashMap, sync::Mutex};

use gpui::{App, AppContext as _, Entity, Global, Window, WindowId};

/// A performance HUD in the top right corner of its parent.
///
/// The HUD uses absolute positioning, so its parent must be `relative()`. Call
/// this at most once per window per render. A second call renders the same
/// monitor twice.
///
/// Render the HUD only when it should be visible:
///
/// ```no_run
/// # use gpui::{prelude::*, *};
/// # use gpui_fps::fps_monitor;
/// # struct Example { show_fps: bool }
/// # impl Render for Example {
/// fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
///     div()
///         .relative()
///         .size_full()
///         .child("your app")
///         .when(self.show_fps, |this| this.child(fps_monitor(window, cx)))
/// }
/// # }
/// ```
///
/// The first call creates a monitor for the window. You can call this function
/// from `render` every frame and reuse the same monitor.
pub fn fps_monitor(window: &mut Window, cx: &mut App) -> FpsOverlay {
    let window_id = window.window_handle().window_id();
    let existing = cx
        .try_global::<Monitors>()
        .and_then(|state| state.0.get(&window_id).cloned());
    let monitor = match existing {
        Some(monitor) => monitor,
        None => {
            let monitor = cx.new(|cx| FpsMonitor::new(window, cx));
            cx.default_global::<Monitors>()
                .0
                .insert(window_id, monitor.clone());
            monitor
        }
    };

    FpsOverlay::new(&monitor)
}

/// The monitor [`fps_monitor`] reuses for each window.
///
/// Entries outlive their windows. Keeping one small entity per window that
/// showed the HUD saves us from having to track when each window closes.
#[derive(Default)]
struct Monitors(HashMap<WindowId, Entity<FpsMonitor>>);

impl Global for Monitors {}

struct TraceState {
    /// Number of live [`FrameTraceGuard`]s.
    refs: usize,
    /// Whether frame tracing was already on when the first guard was taken,
    /// meaning the host application owns the switch and we must leave it alone.
    owned_by_host: bool,
}

static TRACE_STATE: Mutex<TraceState> = Mutex::new(TraceState {
    refs: 0,
    owned_by_host: false,
});

/// Keeps GPUI's frame trace enabled for as long as it is alive.
///
/// [`gpui::profiler::set_trace_enabled`] controls tracing for the whole
/// process. Turning it off clears the buffer, so the guards share a reference
/// count. Only the last guard can turn tracing off, and only if tracing was off
/// when the first guard was acquired. This preserves the trace for other
/// monitors and for the host application's own profiler.
pub(crate) struct FrameTraceGuard {
    _private: (),
}

impl FrameTraceGuard {
    /// Enables frame tracing if it isn't already on.
    pub(crate) fn acquire() -> Self {
        if let Ok(mut state) = TRACE_STATE.lock() {
            if state.refs == 0 {
                // Returns false when the value was already `true`, which means
                // somebody else turned tracing on and owns restoring it.
                state.owned_by_host = !gpui::profiler::set_trace_enabled(true);
            }
            state.refs += 1;
        }
        Self { _private: () }
    }
}

impl Drop for FrameTraceGuard {
    fn drop(&mut self) {
        if let Ok(mut state) = TRACE_STATE.lock() {
            state.refs = state.refs.saturating_sub(1);
            if state.refs == 0 && !state.owned_by_host {
                gpui::profiler::set_trace_enabled(false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_an_inner_guard_keeps_tracing_on_for_the_outer_guard() {
        let outer = FrameTraceGuard::acquire();
        let inner = FrameTraceGuard::acquire();
        assert!(gpui::profiler::trace_enabled());

        drop(inner);
        assert!(
            gpui::profiler::trace_enabled(),
            "the outer guard still needs the trace"
        );

        drop(outer);
    }
}
