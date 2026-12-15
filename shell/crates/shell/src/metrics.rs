//! Runtime counters for script renders and snapshot materialization.
//!
//! Script renders follow application activity rather than frame rate (see
//! `snapshot.rs`). The shell story displays both counters as a feed updates
//! the view. In `tests/snapshot.rs`, repeated renders of a clean view leave
//! [`RuntimeMetrics::script_renders`] unchanged.
//!
//! The window root caches each clean view's GPUI subtree. Neither counter
//! advances on frames where all script views are clean:
//!
//! ```text
//! script_renders    ── follows cx.notify(), reloads, theme changes
//! materializations  ── follows dirty script-view renders
//! ```
//!
//! # Virtual lists and other calls during layout
//!
//! GPUI determines which rows are visible during layout. A `VirtualList`
//! therefore calls its item renderer from layout rather than from the script's
//! `render` method. Dock chrome and component callbacks can also run
//! JavaScript during layout.
//!
//! - `script_renders` counts calls to `render` to build snapshots. Rendering a
//!   range of rows does not build another snapshot.
//! - `materializations` counts snapshots converted to elements. One frame can
//!   materialize one snapshot and render two or more ranges of rows.
//! - `materialize_time` includes the time to describe each range in JavaScript
//!   and turn it into elements. Both count against the frame budget.
//!
//! For a virtual list, `mean_materialize` therefore includes VM time and
//! `script_render_time` accounts for only part of the script's work.
//!
//! The `instant` crate uses `std::time::Instant` for timing except on wasm.
//! On wasm, `std::time::Instant::now` panics.

use std::{cell::Cell, time::Duration};

/// A snapshot of the runtime counters.
///
/// The values reflect the instant you called
/// [`ShellRuntime::read_metrics`](crate::ShellRuntime::read_metrics) and do
/// not update afterward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuntimeMetrics {
    script_renders: u64,
    script_render_time: Duration,
    slowest_script_render: Duration,
    native_time: Duration,
    frame_script_calls: u64,
    materializations: u64,
    materialize_time: Duration,
    structure_repeats: u64,
    structure_changes: u64,
}

impl RuntimeMetrics {
    /// Returns the number of calls to the script's `render` method.
    pub fn script_renders(&self) -> u64 {
        self.script_renders
    }

    /// Returns the total time spent in the script's `render` method.
    ///
    /// The measurement includes JavaScript, builder calls into Rust, recording
    /// each `SpecOp`, and calls to host modules. The runtime also tracks
    /// synchronous host calls separately in [`native_time`].
    ///
    /// [`native_time`]: Self::native_time
    pub fn script_render_time(&self) -> Duration {
        self.script_render_time
    }

    /// Returns the duration of the slowest script render in this reading.
    ///
    /// Compare this with the mean. A mean that rises with system load can
    /// reflect interruptions rather than extra rendering work. A low mean and
    /// much larger maximum can indicate garbage collection or work done only
    /// on the first render.
    pub fn slowest_script_render(&self) -> Duration {
        self.slowest_script_render
    }

    /// Returns the time spent in synchronous host functions called by the
    /// script.
    ///
    /// For example, a render that calls `quotes()` from a host module includes
    /// that time in [`script_render_time`]. If all host calls occur during
    /// rendering, subtracting their time leaves JavaScript execution, calls
    /// across the language boundary, and arena operations.
    ///
    /// [`script_render_time`]: Self::script_render_time
    pub fn native_time(&self) -> Duration {
        self.native_time
    }

    /// Returns the number of calls to JavaScript during GPUI frame processing.
    pub fn frame_script_calls(&self) -> u64 {
        self.frame_script_calls
    }

    /// Returns the mean script render time after subtracting host calls.
    pub fn mean_script_only(&self) -> Duration {
        mean(
            self.script_render_time.saturating_sub(self.native_time),
            self.script_renders,
        )
    }

    /// Returns the mean time spent in host functions per script render.
    pub fn mean_native(&self) -> Duration {
        mean(self.native_time, self.script_renders)
    }

    /// Returns the number of snapshots converted to GPUI elements. Clean
    /// frames that reuse the cached subtree leave this counter unchanged.
    pub fn materializations(&self) -> u64 {
        self.materializations
    }

    /// Returns the total frame time spent materializing snapshots and running
    /// layout callbacks.
    pub fn materialize_time(&self) -> Duration {
        self.materialize_time
    }

    pub fn mean_script_render(&self) -> Duration {
        mean(self.script_render_time, self.script_renders)
    }

    pub fn mean_materialize(&self) -> Duration {
        mean(self.materialize_time, self.materializations)
    }

    /// Returns the number of rebuilds that preserved the structure of the
    /// previous description. The components, builder methods, and tree are the
    /// same. Only the values can differ.
    ///
    /// The runtime counts repeated structures without skipping any work. This
    /// measurement helps assess whether to cache templates. See §20.7 of
    /// `docs/gpui-shell.md` for the rationale and limits.
    ///
    /// A view's first build has nothing to compare against. This count plus
    /// [`structure_changes`] therefore covers only rebuilds with a previous
    /// description, not all [`script_renders`].
    ///
    /// [`structure_changes`]: Self::structure_changes
    /// [`script_renders`]: Self::script_renders
    pub fn structure_repeats(&self) -> u64 {
        self.structure_repeats
    }

    /// Returns the number of rebuilds that changed the structure. Examples
    /// include taking a different branch, adding a row, or calling a new style
    /// method.
    pub fn structure_changes(&self) -> u64 {
        self.structure_changes
    }

    /// Returns the fraction of comparable rebuilds that repeated the previous
    /// structure. The result is in `0.0..=1.0`, or `None` if no rebuild had a
    /// previous description to compare against.
    ///
    /// This is an upper bound on template cache hits, not an estimate of time
    /// saved. Even a repeated structure needs new handlers for each render
    /// (the third problem in §20.7).
    pub fn structure_repeat_rate(&self) -> Option<f64> {
        let compared = self.structure_repeats + self.structure_changes;
        (compared > 0).then(|| self.structure_repeats as f64 / compared as f64)
    }

    /// Returns the difference between this reading and an earlier one.
    ///
    /// Take readings a second apart to display script renders per second
    /// instead of the total since startup. The caller chooses the interval.
    /// The maximum render time still covers the entire run because subtracting
    /// maxima cannot recover the maximum for the interval.
    pub fn since(&self, earlier: &Self) -> Self {
        Self {
            script_renders: self.script_renders.saturating_sub(earlier.script_renders),
            script_render_time: self
                .script_render_time
                .saturating_sub(earlier.script_render_time),
            slowest_script_render: self.slowest_script_render,
            native_time: self.native_time.saturating_sub(earlier.native_time),
            frame_script_calls: self
                .frame_script_calls
                .saturating_sub(earlier.frame_script_calls),
            materializations: self
                .materializations
                .saturating_sub(earlier.materializations),
            materialize_time: self
                .materialize_time
                .saturating_sub(earlier.materialize_time),
            structure_repeats: self
                .structure_repeats
                .saturating_sub(earlier.structure_repeats),
            structure_changes: self
                .structure_changes
                .saturating_sub(earlier.structure_changes),
        }
    }
}

fn mean(total: Duration, count: u64) -> Duration {
    match u32::try_from(count) {
        Ok(0) | Err(_) => Duration::ZERO,
        Ok(count) => total / count,
    }
}

/// The runtime's live counters. GPUI and the VM run on the main thread, so
/// `Cell` needs no atomic operations and avoids `RefCell` borrow failures on
/// reentry.
#[derive(Default)]
pub(crate) struct Metrics {
    script_renders: Cell<u64>,
    script_render_nanos: Cell<u64>,
    slowest_script_render_nanos: Cell<u64>,
    native_nanos: Cell<u64>,
    frame_script_calls: Cell<u64>,
    materializations: Cell<u64>,
    materialize_nanos: Cell<u64>,
    structure_repeats: Cell<u64>,
    structure_changes: Cell<u64>,
}

impl Metrics {
    /// Times one call to the script's `render` method.
    pub fn time_script_render<R>(&self, build: impl FnOnce() -> R) -> R {
        let started = instant::Instant::now();
        let result = build();
        let elapsed = elapsed_nanos(started);

        self.script_renders.set(self.script_renders.get() + 1);
        self.script_render_nanos
            .set(self.script_render_nanos.get() + elapsed);
        self.slowest_script_render_nanos
            .set(self.slowest_script_render_nanos.get().max(elapsed));
        result
    }

    /// Times one host function called by the script. If the call occurs during
    /// a render, [`time_script_render`] includes it too.
    ///
    /// [`time_script_render`]: Self::time_script_render
    pub fn time_native<R>(&self, call: impl FnOnce() -> R) -> R {
        let started = instant::Instant::now();
        let result = call();
        self.native_nanos
            .set(self.native_nanos.get() + elapsed_nanos(started));
        result
    }

    /// Times a script callback during a frame. For a virtual list this
    /// includes describing a range of rows and building the elements. Dock
    /// chrome and component callbacks can also run during layout.
    ///
    /// These calls count towards materialization time but do not build
    /// snapshots. Leave the materialization count to
    /// [`Self::time_materialize`].
    pub fn time_frame_script<R>(&self, build: impl FnOnce() -> R) -> R {
        let started = instant::Instant::now();
        let result = build();
        self.frame_script_calls
            .set(self.frame_script_calls.get() + 1);
        self.materialize_nanos
            .set(self.materialize_nanos.get() + elapsed_nanos(started));
        result
    }

    /// Times the conversion of one snapshot into elements.
    pub fn time_materialize<R>(&self, build: impl FnOnce() -> R) -> R {
        let started = instant::Instant::now();
        let result = build();
        self.materializations.set(self.materializations.get() + 1);
        self.materialize_nanos
            .set(self.materialize_nanos.get() + elapsed_nanos(started));
        result
    }

    /// Records whether the new description has the same structure as the
    /// previous one. Skip the first build because it has no predecessor.
    pub fn record_structure(&self, repeated: bool) {
        let counter = if repeated {
            &self.structure_repeats
        } else {
            &self.structure_changes
        };
        counter.set(counter.get() + 1);
    }

    pub fn read(&self) -> RuntimeMetrics {
        RuntimeMetrics {
            script_renders: self.script_renders.get(),
            script_render_time: Duration::from_nanos(self.script_render_nanos.get()),
            slowest_script_render: Duration::from_nanos(self.slowest_script_render_nanos.get()),
            native_time: Duration::from_nanos(self.native_nanos.get()),
            frame_script_calls: self.frame_script_calls.get(),
            materializations: self.materializations.get(),
            materialize_time: Duration::from_nanos(self.materialize_nanos.get()),
            structure_repeats: self.structure_repeats.get(),
            structure_changes: self.structure_changes.get(),
        }
    }
}

fn elapsed_nanos(started: instant::Instant) -> u64 {
    u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX)
}
