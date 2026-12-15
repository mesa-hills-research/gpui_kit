use std::time::Duration;

use web_time::Instant;

use gpui::{
    App, Bounds, Context, DisplayId, Div, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement, PathBuilder, Pixels, Point, Render, StatefulInteractiveElement as _, Styled,
    Window, canvas, div, point, prelude::FluentBuilder as _, px, relative,
};

use gpui::Task;

use crate::{
    FrameTraceGuard,
    refresh::display_refresh_rate,
    sampler::{FrameSampler, ResourceSample, minimum_resource_interval},
    style::FpsStyle,
};

/// Default frame budget for a 60 Hz display.
const DEFAULT_FRAME_BUDGET: Duration = Duration::from_nanos(16_666_667);
const DEFAULT_CAPACITY: usize = 120;
const DEFAULT_RESOURCE_INTERVAL: Duration = Duration::from_millis(500);

/// Averaging window for CPU, memory, and GPU usage. At the default interval it
/// covers six readings, enough to smooth out fluctuations while keeping changes
/// visible soon after they happen.
#[cfg(not(target_family = "wasm"))]
const RESOURCE_WINDOW: Duration = Duration::from_secs(3);

/// The chart keeps 120 frames by default. The 99th percentile would be the
/// second slowest frame and could change sharply on one sample. The 95th gives
/// a steadier reading.
const FRAME_PERCENTILE: f32 = 0.95;

/// How fast the chart's y axis relaxes back down after a spike. Growth is
/// immediate so a slow frame is never clipped, while the decay is gradual so
/// the bars don't visibly rescale every frame.
const AXIS_DECAY: f32 = 0.04;

/// A fixed width keeps every row flush with the chart and stops the HUD from
/// resizing as the readings gain or lose digits. Collapsed, the HUD hugs its
/// text instead and only the figure gets a fixed box.
const HUD_WIDTH: Pixels = px(172.);
const COMPACT_FIGURE_WIDTH: Pixels = px(25.);

/// Size of every label and reading. Collapsed, the figure uses it too.
const TEXT_SIZE: Pixels = px(10.);

/// The trace sits behind the headline, so it is dimmed enough to stay out of
/// the figure's way while still showing its shape and color.
const TRACE_OPACITY: f32 = 0.35;

/// Tall enough to give the trace room to show its shape around the figure.
const HEADLINE_HEIGHT: Pixels = px(35.);

/// An uncapped rate can reach four digits on a small window. To avoid clipping,
/// allow about 0.6 em per monospace digit at [`FIGURE_SIZE`].
const FIGURE_SIZE: Pixels = px(28.);
const FIGURE_WIDTH: Pixels = px(70.);

/// Width of the `FPS` unit, and of the empty box mirroring it on the other side
/// of the figure so the figure lands on the HUD's true center.
const UNIT_WIDTH: Pixels = px(28.);

/// The clock stops when the HUD has missed two ticks (one second at the default
/// interval). After only one tick the previous frame might still be pending.
const HIDDEN_TICKS: u32 = 2;

/// The trace updates every frame. Recomputing the figures twice a second keeps
/// them current without making the digits flicker too fast to read.
const READOUT_INTERVAL: Duration = Duration::from_millis(500);

/// A monospace family that ships with the platform, so the value column stays
/// aligned without the application having to configure a font. The generic
/// `monospace` alias is not resolvable by every platform's font backend, hence
/// the concrete names.
#[cfg(target_os = "macos")]
const DEFAULT_FONT: &str = "Menlo";
#[cfg(target_os = "windows")]
const DEFAULT_FONT: &str = "Consolas";
// The iOS backend resolves this native family but not the generic monospace alias.
#[cfg(target_os = "ios")]
const DEFAULT_FONT: &str = ".SystemUIFont";
// Android's cosmic-text backend has no `monospace` alias. Use a family every
// Android device ships to avoid a GPUI panic when the desktop fallbacks also
// fail.
#[cfg(target_os = "android")]
const DEFAULT_FONT: &str = "Droid Sans Mono";
#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "ios",
    target_os = "android"
)))]
const DEFAULT_FONT: &str = "monospace";

/// The last figures shown on screen.
#[derive(Clone, Copy, Default)]
struct Readout {
    /// Estimated full redraws per second, capped at the display rate when
    /// known. A 3 ms draw implies 333 redraws per second, but a 60 Hz panel can
    /// display only 60 of them.
    max_fps: f32,
    /// Frames actually presented per second. This is the reciprocal of the
    /// interval in seconds and falls to zero when the application is idle.
    fps: f32,
    /// Mean time between presentations in milliseconds. Platform overlays call
    /// this the frame interval.
    interval_millis: f32,
    /// Mean `Window::draw` cost of the retained frames, in milliseconds.
    frame_millis: f32,
    /// High percentile of the same draw times used for `frame_millis`.
    percentile_millis: f32,
    dropped_percent: f32,
    /// Mean invalidations per frame. One means none went to waste.
    invalidations: f32,
}

/// Estimate the sustainable redraw rate from the mean draw time. Counting
/// frames sent to the compositor on vsync would limit the rate to the display
/// refresh rate automatically. For an estimate based on cost, we apply that
/// limit explicitly. If the platform returns `None` for `display`, leave the
/// result uncapped rather than guessing. See [`crate::refresh`].
fn sustainable_rate(mean_draw: Duration, display: Option<Duration>) -> f32 {
    let mean_draw = mean_draw.as_secs_f32();
    if mean_draw <= 0. {
        return 0.;
    }
    let rate = 1. / mean_draw;
    match display.map(|period| period.as_secs_f32()) {
        Some(period) if period > 0. => rate.min(1. / period),
        _ => rate,
    }
}

/// The headline can show how fast the window could redraw or how often it
/// actually does. Both rates use the same samples, so switching requires no
/// extra draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Headline {
    /// The rate a full redraw could sustain, from what one costs.
    Max,
    /// The rate the window is drawing at.
    Observed,
}

/// A real-time performance HUD. It shows frames per second, a rolling frame
/// time chart, and the GPU, CPU, and memory usage of this process.
///
/// The HUD needs its own view because [`Window::request_animation_frame`]
/// notifies the current view. A stateless component would invalidate its host
/// just to update the counter.
///
/// The HUD estimates the rate from draw times instead of driving the frame
/// loop. Invalidating a view schedules a window draw. GPUI then renders every
/// view outside an [`Entity::cached`] boundary. Continuous redraws would add a
/// full layout and paint per frame to the application's reported resource
/// usage.
///
/// The clock tells the sampler when it requests a redraw to update the figures.
/// The sampler excludes that frame unless the application also requested it.
///
/// ```no_run
/// # use gpui::*;
/// # use gpui_fps::FpsMonitor;
/// # fn example(window: &mut Window, cx: &mut App) {
/// let monitor = cx.new(|cx| FpsMonitor::new(window, cx).capacity(240));
/// # }
/// ```
pub struct FpsMonitor {
    sampler: FrameSampler,
    readout: Readout,
    readout_at: Option<Instant>,
    style: FpsStyle,
    frame_budget: Duration,
    /// Whether the caller chose the budget, in which case the display's
    /// refresh period does not replace it.
    budget_explicit: bool,
    headline: Headline,
    /// The panel's refresh period, and which display it was asked about, so
    /// that moving the window to another monitor re-asks and staying on one
    /// does not ask again every frame.
    display: Option<(DisplayId, Option<Duration>)>,
    show_resources: bool,
    resource_interval: Duration,
    resources: Option<ResourceSample>,
    compact: bool,
    /// Upper bound of the chart's y axis, in seconds.
    axis_max: f32,
    /// Render count. Each tick requests a frame, so the clock expects this
    /// count to advance while the HUD is visible.
    frames_rendered: u64,
    /// The clock runs while the HUD is visible. It's `None` before the first
    /// render and after [`HIDDEN_TICKS`] ticks without a render.
    clock: Option<Task<()>>,
    /// Held while the HUD is shown, so a hidden HUD does not keep GPUI
    /// recording every frame into the trace buffer.
    frame_trace: Option<FrameTraceGuard>,
}

/// Tells a hidden HUD from a shown one by whether anything has rendered it
/// since the clock last looked.
struct RenderWatch {
    seen: u64,
    still_ticks: u32,
}

impl RenderWatch {
    fn watching(frames_rendered: u64) -> Self {
        Self {
            seen: frames_rendered,
            still_ticks: 0,
        }
    }

    /// `true` once `frames_rendered` has stood still for [`HIDDEN_TICKS`].
    fn tick(&mut self, frames_rendered: u64) -> bool {
        if self.seen == frames_rendered {
            self.still_ticks += 1;
        } else {
            self.seen = frames_rendered;
            self.still_ticks = 0;
        }
        self.still_ticks >= HIDDEN_TICKS
    }
}

impl FpsMonitor {
    pub fn new(window: &Window, _cx: &mut Context<Self>) -> Self {
        let frame_budget = DEFAULT_FRAME_BUDGET;
        Self {
            sampler: FrameSampler::new(window.window_handle().window_id(), DEFAULT_CAPACITY),
            readout: Readout::default(),
            readout_at: None,
            style: FpsStyle::default(),
            frame_budget,
            budget_explicit: false,
            headline: Headline::Max,
            display: None,
            show_resources: true,
            resource_interval: DEFAULT_RESOURCE_INTERVAL,
            resources: None,
            compact: false,
            axis_max: frame_budget.as_secs_f32() * 2.,
            frames_rendered: 0,
            clock: None,
            frame_trace: Some(FrameTraceGuard::acquire()),
        }
    }

    /// Count a render to keep the clock running. When waking from
    /// [`Self::sleep`], restart tracing and reset the sampler. Disabling the
    /// trace clears the buffer and resets its counter. Reusing the old cursor
    /// would skip frames until the counter caught up.
    fn wake(&mut self) {
        self.frames_rendered = self.frames_rendered.wrapping_add(1);
        if self.frame_trace.is_none() {
            self.frame_trace = Some(FrameTraceGuard::acquire());
            self.sampler.reset();
        }
    }

    /// Stop the clock and release the trace unless another user holds it.
    /// Discard the resource readings so they won't reappear when the HUD wakes.
    fn sleep(&mut self) {
        self.clock = None;
        self.frame_trace = None;
        self.resources = None;
    }

    /// How many frames the chart keeps. Defaults to 120.
    pub fn capacity(mut self, capacity: usize) -> Self {
        self.sampler.set_capacity(capacity);
        self
    }

    /// The per-frame budget `FRAME`, `P95`, and `DROP` are graded against, and
    /// the chart's baseline.
    ///
    /// Left alone, the budget is one refresh of the display the window is on,
    /// or one 60Hz frame where the platform will not say what the panel runs
    /// at. Set it to hold a budget regardless of the panel.
    pub fn frame_budget(mut self, budget: Duration) -> Self {
        self.set_frame_budget(budget);
        self
    }

    /// Keep this budget even if the display's refresh period changes.
    pub(crate) fn set_frame_budget(&mut self, budget: Duration) {
        self.budget_explicit = true;
        self.apply_budget(budget);
    }

    /// Only a changed budget moves the axis. The overlay repeats its budget on
    /// every render, and resetting the axis each time would undo the decay
    /// [`Self::update_axis`] relies on.
    fn apply_budget(&mut self, budget: Duration) {
        if self.frame_budget == budget {
            return;
        }
        self.frame_budget = budget;
        self.axis_max = budget.as_secs_f32() * 2.;
    }

    /// Use the display's refresh period as the budget unless the caller set
    /// one. A 60 Hz budget on a 120 Hz panel could mark a late frame as on
    /// time.
    fn adopt_display_budget(&mut self, refresh_rate: Option<Duration>) {
        if self.budget_explicit {
            return;
        }
        self.apply_budget(refresh_rate.unwrap_or(DEFAULT_FRAME_BUDGET));
    }

    /// Whether to sample and show CPU, memory, and GPU usage. Defaults to
    /// `true`, and is always off on the web.
    ///
    /// The GPU reading is left out on its own where the platform publishes no
    /// counter for it, so turning this on does not guarantee three readings.
    pub fn show_resources(mut self, show_resources: bool) -> Self {
        self.show_resources = show_resources;
        self
    }

    /// How often CPU, memory, and GPU are resampled. Defaults to 500ms, and is
    /// clamped up to the shortest interval that yields a meaningful CPU delta.
    pub fn resource_interval(mut self, interval: Duration) -> Self {
        self.resource_interval = interval;
        self
    }

    /// The clock that republishes the readings, and stops itself once the HUD
    /// has gone unrendered for [`HIDDEN_TICKS`]. Started on the first render so
    /// that the builder methods have already been applied by the time its
    /// interval is read.
    ///
    /// The HUD doesn't drive the frame loop. Without the clock, an idle window
    /// would keep showing the last reading, for example 137 FPS long after it
    /// stopped drawing.
    #[cfg(not(target_family = "wasm"))]
    fn start_clock(&mut self, cx: &mut Context<Self>) {
        use crate::sampler::ResourceProbe;

        if self.clock.is_some() {
            return;
        }

        let show_resources = self.show_resources;
        let interval = if show_resources {
            self.resource_interval.max(minimum_resource_interval())
        } else {
            READOUT_INTERVAL
        };
        let frames_rendered = self.frames_rendered;
        self.clock = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            // Probing walks the process table, so it runs off the render
            // thread. Each background task takes ownership of the probe and
            // returns it without locking. The clock runs even on platforms
            // without a probe or resource row.
            let mut probe = if show_resources {
                executor
                    .spawn(async { ResourceProbe::new(RESOURCE_WINDOW) })
                    .await
            } else {
                None
            };

            let mut watch = RenderWatch::watching(frames_rendered);
            loop {
                executor.timer(interval).await;

                let sample = match probe.take() {
                    Some(mut owned) => {
                        let (returned, sample) = executor
                            .spawn(async move {
                                let sample = owned.sample();
                                (owned, sample)
                            })
                            .await;
                        probe = Some(returned);
                        sample
                    }
                    None => None,
                };

                let shown = this.update(cx, |this, cx| {
                    if watch.tick(this.frames_rendered) {
                        this.sleep();
                        return false;
                    }
                    if sample.is_some() {
                        this.resources = sample;
                    }
                    // Tell the sampler before `notify` requests the HUD's own
                    // frame.
                    this.sampler.expect_own_frame(Instant::now());
                    cx.notify();
                    true
                });
                if !matches!(shown, Ok(true)) {
                    break;
                }
            }
        }));
    }

    #[cfg(target_family = "wasm")]
    fn start_clock(&mut self, cx: &mut Context<Self>) {
        let _ = minimum_resource_interval();

        if self.clock.is_some() {
            return;
        }
        let frames_rendered = self.frames_rendered;
        self.clock = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let mut watch = RenderWatch::watching(frames_rendered);
            loop {
                executor.timer(READOUT_INTERVAL).await;
                let shown = this.update(cx, |this, cx| {
                    if watch.tick(this.frames_rendered) {
                        this.sleep();
                        return false;
                    }
                    this.sampler.expect_own_frame(Instant::now());
                    cx.notify();
                    true
                });
                if !matches!(shown, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// Query the refresh rate only when the window changes displays. The rate
    /// belongs to the panel and some platforms require a round trip.
    fn update_display(&mut self, window: &Window, cx: &App) {
        let Some(display) = window.display(cx) else {
            return;
        };
        let id = display.id();
        if self.display.map(|(asked, _)| asked) != Some(id) {
            let refresh_rate = display_refresh_rate(display.as_ref());
            self.display = Some((id, refresh_rate));
            self.adopt_display_budget(refresh_rate);
        }
    }

    /// Republishes the readings if [`READOUT_INTERVAL`] has passed.
    fn update_readout(&mut self) {
        let now = Instant::now();
        let due = self
            .readout_at
            .is_none_or(|at| now.duration_since(at) >= READOUT_INTERVAL);
        if !due {
            return;
        }

        self.readout = Readout {
            max_fps: sustainable_rate(
                self.sampler.mean_draw(),
                self.display.and_then(|(_, refresh_rate)| refresh_rate),
            ),
            fps: self.sampler.fps(),
            interval_millis: self.sampler.present_interval().as_secs_f32() * 1000.,
            // The mean over the interval rather than the latest frame, which
            // at this cadence would be an arbitrary sample.
            frame_millis: self.sampler.mean_draw().as_secs_f32() * 1000.,
            percentile_millis: self.sampler.percentile_draw(FRAME_PERCENTILE).as_secs_f32() * 1000.,
            dropped_percent: self.sampler.over_budget_ratio(self.frame_budget) * 100.,
            invalidations: self.sampler.mean_invalidations(),
        };
        self.readout_at = Some(now);
    }

    /// Grows immediately to fit the slowest retained frame and decays back
    /// slowly, so a single spike doesn't make the whole chart jump.
    fn update_axis(&mut self) {
        let floor = self.frame_budget.as_secs_f32() * 2.;
        let target = self.sampler.peak_draw().as_secs_f32().max(floor);
        self.axis_max = if target > self.axis_max {
            target
        } else {
            self.axis_max + (target - self.axis_max) * AXIS_DECAY
        };
    }

    /// The frame time trace, drawn behind the readings so it fills the HUD
    /// instead of taking a band of its own. It is dimmed to stay legible under
    /// the text.
    fn render_chart(&self) -> impl IntoElement {
        let style = self.style;
        let budget = self.frame_budget.as_secs_f32();
        let axis_max = self.axis_max.max(f32::EPSILON);
        let capacity = self.sampler.capacity();
        let samples: Vec<(f32, Hsla)> = self
            .sampler
            .samples()
            .map(|sample| {
                let seconds = sample.draw.as_secs_f32();
                (
                    (seconds / axis_max).clamp(0., 1.),
                    style.level_color(seconds, budget).opacity(TRACE_OPACITY),
                )
            })
            .collect();

        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, _| {
                let slot = bounds.size.width / capacity as f32;
                // Keep the newest frame at the right edge while the chart fills
                // so the history scrolls left as frames arrive.
                let leading = capacity.saturating_sub(samples.len());
                let points: Vec<(Point<Pixels>, Hsla)> = samples
                    .iter()
                    .enumerate()
                    .map(|(index, (ratio, color))| {
                        (
                            point(
                                bounds.origin.x + slot * (leading + index) as f32 + slot / 2.,
                                bounds.origin.y + bounds.size.height * (1. - *ratio),
                            ),
                            *color,
                        )
                    })
                    .collect();

                // A path can have only one color. Draw one path per run of the
                // same color rather than one per frame. With no dropped frames
                // the whole chart usually fits in one path.
                let mut start = 0;
                while start + 1 < points.len() {
                    // A segment is as slow as the frame it ends on, so the
                    // color of the later point decides the run.
                    let color = points[start + 1].1;
                    let mut path = PathBuilder::stroke(px(1.));
                    path.move_to(points[start].0);

                    let mut end = start + 1;
                    while end < points.len() && points[end].1 == color {
                        path.line_to(points[end].0);
                        end += 1;
                    }

                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                    // Share the boundary point with the next run so the line
                    // stays connected across a color change.
                    start = end - 1;
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// The headline reading, with the frame time trace painted behind it.
    ///
    /// Draw the trace behind the short, centered headline. The space on either
    /// side keeps the line visible. The denser rows below would obscure it.
    ///
    /// A fixed box keeps the figure and its unit from shifting as the digit
    /// count changes. Align them along the bottom.
    fn render_headline(&self, rate: f32, color: Hsla) -> Div {
        let style = self.style;

        div()
            .relative()
            .overflow_hidden()
            .w_full()
            .h(HEADLINE_HEIGHT)
            .child(self.render_chart())
            .child(
                div()
                    .flex()
                    .size_full()
                    .items_end()
                    .justify_center()
                    .gap_1()
                    // The mode marker balances the unit on the right. Without
                    // this box, the figure would sit half a unit width off
                    // center. The marker fits just before the figure without
                    // extra space.
                    .child(
                        div()
                            .w(UNIT_WIDTH)
                            .text_right()
                            .text_color(style.muted)
                            .when(self.headline == Headline::Max, |this| this.child("MAX")),
                    )
                    .child(
                        div()
                            .w(FIGURE_WIDTH)
                            .text_center()
                            .text_size(FIGURE_SIZE)
                            .line_height(relative(1.))
                            .text_color(color)
                            .child(format!("{rate:.0}")),
                    )
                    .child(div().w(UNIT_WIDTH).text_color(style.muted).child("FPS")),
            )
    }
}

impl Render for FpsMonitor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.wake();
        self.sampler.tick();
        self.update_display(window, cx);
        self.update_readout();
        self.update_axis();
        self.start_clock(cx);

        let style = self.style;
        let budget = self.frame_budget;
        let Readout {
            max_fps,
            fps,
            interval_millis,
            frame_millis,
            percentile_millis,
            dropped_percent: dropped,
            invalidations,
        } = self.readout;
        // Printed plain, never graded. It is the reciprocal of `FRAME`, which
        // is graded already, and grading the same measurement twice in two
        // units would just say the same thing louder.
        let fps_color = style.foreground;
        let resources = self.resources.filter(|_| self.show_resources);
        let compact = self.compact;
        let headline = self.headline;
        let rate = match headline {
            Headline::Max => max_fps,
            Headline::Observed => fps,
        };

        div()
            .id("gpui-fps-hud")
            .flex()
            .bg(style.background)
            .font_family(DEFAULT_FONT)
            .text_size(TEXT_SIZE)
            .text_color(style.muted)
            .on_click(cx.listener(|this, _, _, cx| {
                this.compact = !this.compact;
                cx.notify();
            }))
            // The `MAX` marker is what says which of the two the figure is.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.headline = match this.headline {
                        Headline::Max => Headline::Observed,
                        Headline::Observed => Headline::Max,
                    };
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .map(|this| {
                if compact {
                    // In compact mode only the figure and unit remain. They use
                    // the same type size and the box shrinks to fit.
                    this.items_center()
                        .gap_1()
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(3.))
                        .when(headline == Headline::Max, |this| this.child("MAX"))
                        .child(
                            div()
                                .w(COMPACT_FIGURE_WIDTH)
                                .text_right()
                                .text_color(fps_color)
                                .child(format!("{rate:.0}")),
                        )
                        .child("FPS")
                } else {
                    this.flex_col()
                        .w(HUD_WIDTH)
                        .px_2()
                        .py_1p5()
                        .rounded(px(4.))
                        .child(self.render_headline(rate, fps_color))
                        .child(reading(
                            // A long interval between presentations alongside a
                            // fast potential redraw rate indicates an idle
                            // window rather than a slow one.
                            "INTERVAL",
                            format!("{interval_millis:.1} ms"),
                            style.foreground,
                            style,
                        ))
                        .child(reading(
                            "FRAME",
                            format!("{frame_millis:.1} ms"),
                            // This is the first reading compared with the
                            // budget. It shows whether the frame took too long,
                            // not how often the window drew.
                            style.level_color(frame_millis / 1000., budget.as_secs_f32()),
                            style,
                        ))
                        .child(reading(
                            // Grade slow frames against the same budget as the
                            // mean draw time.
                            "P95",
                            format!("{percentile_millis:.1} ms"),
                            style.level_color(percentile_millis / 1000., budget.as_secs_f32()),
                            style,
                        ))
                        .child(
                            // Dropped frames and wasted invalidations share a
                            // row because both measure redundant work rather
                            // than duration.
                            row()
                                .child(pair(
                                    "DROP",
                                    format!("{dropped:.1}%"),
                                    style.level_color(if dropped > 0. { 1. } else { 0. }, 0.5),
                                    style,
                                ))
                                .child(pair(
                                    "INV",
                                    format!("{invalidations:.1}"),
                                    // One invalidation per frame is ideal, but
                                    // the baseline varies. An animation can
                                    // request a frame every tick and a data
                                    // stream can invalidate on every message.
                                    // Both can legitimately exceed one, so
                                    // leave this reading ungraded.
                                    style.foreground,
                                    style,
                                )),
                        )
                        .when_some(
                            resources.and_then(|resources| resources.gpu_percent),
                            |this, gpu| {
                                this.child(reading(
                                    "GPU",
                                    format!("{gpu:.1}%"),
                                    style.foreground,
                                    style,
                                ))
                            },
                        )
                        .when_some(resources, |this, resources| {
                            this.child(
                                // CPU and memory share a row because both use
                                // background samples rather than frame timings.
                                row()
                                    .child(pair(
                                        "CPU",
                                        format_cpu(resources.cpu_percent),
                                        style.foreground,
                                        style,
                                    ))
                                    .child(pair(
                                        "MEM",
                                        format_bytes(resources.memory_bytes),
                                        style.foreground,
                                        style,
                                    )),
                            )
                        })
                }
            })
    }
}

/// A row carrying two [`pair`]s, pushed to either inner edge.
fn row() -> Div {
    div().flex().w_full().justify_between().gap_2().py(px(1.))
}

/// A `LABEL value` pair kept together, for rows that carry more than one
/// reading. The label stays muted so it reads as a caption, not as data.
fn pair(label: &'static str, value: String, value_color: Hsla, style: FpsStyle) -> Div {
    div()
        .flex()
        .gap_1()
        .child(div().text_color(style.muted).child(label))
        .child(div().text_color(value_color).child(value))
}

/// One `LABEL … value` row. The value is right aligned against the HUD's inner
/// edge, so in a monospace font every row's digits line up in a column and
/// nothing shifts as the readings change width.
fn reading(label: &'static str, value: String, value_color: Hsla, style: FpsStyle) -> Div {
    div()
        .flex()
        .w_full()
        .justify_between()
        .gap_2()
        .py(px(1.))
        .child(div().text_color(style.muted).child(label))
        .child(div().text_color(value_color).child(value))
}

/// Format CPU usage at 100% per fully occupied logical core. At full load the
/// percentage is 100 times the core count. Below 10%, a decimal place
/// distinguishes a busy timer from an idle process. At 10% and above, whole
/// percentages flicker less and leave room for four digits.
fn format_cpu(percent: f32) -> String {
    if percent < 10. {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024. * 1024.;
    const GIB: f64 = MIB * 1024.;

    let bytes = bytes as f64;
    if bytes >= GIB {
        format!("{:.2} GB", bytes / GIB)
    } else {
        format!("{:.0} MB", bytes / MIB)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, TestAppContext};

    use super::*;

    #[test]
    fn the_headline_rate_is_what_a_frame_costs_and_the_panel_allows() {
        let sixty = Duration::from_micros(16_667);
        // A cheap frame on a 60Hz panel is not 333 frames anyone could see.
        assert!((sustainable_rate(Duration::from_millis(3), Some(sixty)) - 60.).abs() < 0.01);
        // A frame that costs more than a refresh sets the rate itself.
        assert_eq!(
            sustainable_rate(Duration::from_millis(20), Some(sixty)),
            50.
        );
        // Where the platform will not say, an uncapped reading beats a guess.
        assert!((sustainable_rate(Duration::from_millis(3), None) - 333.33).abs() < 0.1);
        // No frames drawn yet is no rate, not an infinite one.
        assert_eq!(sustainable_rate(Duration::ZERO, Some(sixty)), 0.);
    }

    #[gpui::test]
    fn test_fps_monitor_builder(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let budget = Duration::from_micros(6_944);
            let monitor = cx.new(|cx| {
                FpsMonitor::new(window, cx)
                    .capacity(240)
                    .frame_budget(budget)
                    .show_resources(false)
                    .resource_interval(Duration::from_secs(2))
            });

            let monitor = monitor.read(cx);
            assert_eq!(monitor.sampler.capacity(), 240);
            assert_eq!(monitor.frame_budget, budget);
            assert!(!monitor.show_resources);
            assert_eq!(monitor.resource_interval, Duration::from_secs(2));
            // The axis floor tracks the budget so a 144Hz budget doesn't leave
            // the chart scaled for 60Hz frames.
            assert_eq!(monitor.axis_max, budget.as_secs_f32() * 2.);
        });
    }

    #[gpui::test]
    fn the_budget_follows_the_display_unless_the_caller_chose_one(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let pro_motion = Duration::from_micros(8_333);

            let monitor = cx.new(|cx| FpsMonitor::new(window, cx));
            monitor.update(cx, |monitor, _| {
                monitor.adopt_display_budget(Some(pro_motion));
                assert_eq!(monitor.frame_budget, pro_motion);
                assert_eq!(monitor.axis_max, pro_motion.as_secs_f32() * 2.);

                // A panel nobody will describe falls back to the 60Hz default.
                monitor.adopt_display_budget(None);
                assert_eq!(monitor.frame_budget, DEFAULT_FRAME_BUDGET);
            });

            let pinned = Duration::from_micros(6_944);
            let monitor = cx.new(|cx| FpsMonitor::new(window, cx).frame_budget(pinned));
            monitor.update(cx, |monitor, _| {
                monitor.adopt_display_budget(Some(pro_motion));
                assert_eq!(monitor.frame_budget, pinned, "a chosen budget is kept");
            });
        });
    }

    #[gpui::test]
    fn repeating_the_budget_leaves_the_axis_where_it_grew(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let budget = Duration::from_micros(8_333);
            let monitor = cx.new(|cx| FpsMonitor::new(window, cx).frame_budget(budget));
            monitor.update(cx, |monitor, _| {
                // The axis grew to fit a slow frame, and the overlay repeating
                // its budget on the next render must not snap it back down.
                monitor.axis_max = 0.05;
                monitor.set_frame_budget(budget);
                assert_eq!(monitor.axis_max, 0.05);

                // A different budget is a new floor.
                let other = Duration::from_micros(6_944);
                monitor.set_frame_budget(other);
                assert_eq!(monitor.axis_max, other.as_secs_f32() * 2.);
            });
        });
    }

    #[test]
    fn the_watch_calls_the_hud_hidden_after_two_still_ticks() {
        let mut watch = RenderWatch::watching(7);
        assert!(!watch.tick(8), "rendered since the clock started: shown");
        assert!(
            !watch.tick(8),
            "one still tick could be a frame not yet landed"
        );
        assert!(
            watch.tick(8),
            "two is a second with nothing drawing the HUD"
        );

        // A render between ticks starts the count over.
        let mut watch = RenderWatch::watching(7);
        assert!(!watch.tick(7));
        assert!(!watch.tick(9));
        assert!(!watch.tick(9));
        assert!(watch.tick(9));
    }

    #[gpui::test]
    fn a_hidden_hud_lets_go_of_the_trace_and_takes_it_back_when_shown(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let monitor = cx.new(|cx| FpsMonitor::new(window, cx));
            monitor.update(cx, |monitor, _| {
                assert!(monitor.frame_trace.is_some());

                monitor.sleep();
                assert!(monitor.frame_trace.is_none());
                assert!(monitor.clock.is_none());
                assert!(monitor.resources.is_none());

                let rendered = monitor.frames_rendered;
                monitor.wake();
                assert!(monitor.frame_trace.is_some());
                assert_eq!(monitor.frames_rendered, rendered + 1);
            });
        });
    }

    #[test]
    fn formats_memory_by_magnitude() {
        assert_eq!(format_bytes(184 * 1024 * 1024), "184 MB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.00 GB");
    }

    /// The reading is on the single core scale, so it passes 100 and keeps
    /// going — the row must show that rather than round it away or clip it.
    #[test]
    fn formats_cpu_on_the_single_core_scale() {
        // A process spread over a core and a half, which under a scale where
        // 100 is the whole machine would have read 5.8% on a 24 core desktop.
        assert_eq!(format_cpu(140.), "140%");
        // Saturating every core of a big machine still has somewhere to go.
        assert_eq!(format_cpu(2400.), "2400%");
        // Small readings keep the tenth that distinguishes them.
        assert_eq!(format_cpu(0.4), "0.4%");
        assert_eq!(format_cpu(9.9), "9.9%");
        assert_eq!(format_cpu(12.4), "12%");
    }
}
