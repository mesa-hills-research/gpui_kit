use std::{collections::VecDeque, time::Duration};

use gpui::{
    WindowId,
    profiler::{FrameEvent, FrameTiming, FrameTimingCollector},
};
use web_time::Instant;

/// Frames presented longer ago than this stop contributing to the FPS readout.
const FPS_WINDOW: Duration = Duration::from_secs(1);

/// Frames dropped on the floor before any of them count.
///
/// A window's first frames are its most expensive — shaders, the glyph atlas,
/// the icons, every cache still cold — and they are not what the application
/// costs to run. Measured, one of them is a hundred milliseconds against a
/// budget of sixteen, and a HUD that has seen eight frames reports it as a
/// twelfth of the window's work in amber. The reader has done nothing wrong
/// and there is nothing to fix, so the default reading has to be a healthy
/// one.
const WARMUP_FRAMES: u32 = 8;

/// One drawn frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameSample {
    /// How long `Window::draw` took for this frame.
    pub draw: Duration,
    /// How many invalidations were coalesced into this frame. A number well
    /// above one means the window was asked to redraw more often than it could.
    pub invalidations: u64,
}

/// A sampler for one window. It filters GPUI's process-wide ring buffer by
/// window ID to avoid counting frames from other windows.
pub(crate) struct FrameSampler {
    collector: FrameTimingCollector,
    window_id: WindowId,
    samples: VecDeque<FrameSample>,
    /// When the frames still inside [`FPS_WINDOW`] were presented.
    ///
    /// Use each frame's `present_end` because the HUD reads the trace in
    /// batches when the window draws. Using the read time would give every
    /// frame in a batch the same timestamp and measure the HUD's sampling rate
    /// instead.
    present_times: VecDeque<Instant>,
    warmup: u32,
    /// Whether the backlog has been discarded yet.
    ///
    /// The first read drains the trace accumulated since process startup.
    /// Discard that batch so we measure steady performance rather than a cold
    /// start or frames recorded before the HUD opened.
    drained_backlog: bool,
    /// Time of the first pending clock notification and number of notifications
    /// since the last draw. See [`Self::expect_own_frame`].
    own_frame_pending: Option<(Instant, u64)>,
    capacity: usize,
}

impl FrameSampler {
    pub(crate) fn new(window_id: WindowId, capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            collector: FrameTimingCollector::new(),
            window_id,
            samples: VecDeque::with_capacity(capacity),
            present_times: VecDeque::new(),
            warmup: WARMUP_FRAMES,
            drained_backlog: false,
            own_frame_pending: None,
            capacity,
        }
    }

    /// Record when the HUD asks for a redraw so we can exclude frames that only
    /// update the readout.
    ///
    /// The clock calls `notify` to update the figures. GPUI redraws the window
    /// and records the draw like any other. On an idle window, `FRAME` and
    /// `MAX` would otherwise include two cold redraws per second at the default
    /// interval.
    ///
    /// Skip the first draw after `at` if only the clock invalidated the window.
    /// If the application also requested a redraw, keep the frame.
    ///
    /// A minimized or occluded window can accumulate a notification on every
    /// tick until it draws again. Count the notifications because a single flag
    /// couldn't distinguish them from application requests.
    pub(crate) fn expect_own_frame(&mut self, at: Instant) {
        self.own_frame_pending = Some(match self.own_frame_pending {
            Some((since, notifies)) => (since, notifies + 1),
            None => (at, 1),
        });
    }

    /// Drains the frames drawn since the previous call. Call once per rendered
    /// frame.
    pub(crate) fn tick(&mut self) {
        let mut draws = Vec::new();
        let mut presents = Vec::new();
        for event in self.collector.collect_unseen() {
            match event {
                FrameEvent::Draw(timing) => draws.push(timing),
                FrameEvent::Present(timing) if timing.window_id == self.window_id => {
                    presents.push(timing.present_end);
                }
                FrameEvent::Present(_) => {}
            }
        }
        if !self.drained_backlog {
            self.drained_backlog = true;
            let backlog = draws
                .iter()
                .filter(|timing| timing.window_id == self.window_id)
                .count();
            self.warmup = self.warmup.saturating_add(backlog as u32);
        }
        self.ingest_draws(draws);
        self.ingest_presents(presents, Instant::now());
    }

    /// Start over when the HUD reappears. Disabling tracing clears both the
    /// buffer and the counter the collector tracks, so we need a fresh
    /// collector. Discard earlier samples because we missed the intervening
    /// frames and the first frames back are cold.
    pub(crate) fn reset(&mut self) {
        *self = Self::new(self.window_id, self.capacity);
    }

    pub(crate) fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        while self.samples.len() > self.capacity {
            self.samples.pop_front();
        }
    }

    /// Frames presented per second, over the frames still inside
    /// [`FPS_WINDOW`].
    ///
    /// Count only presented frames, as platform overlays do. For example,
    /// Metal's HUD counts drawables sent to the display. A frame that was drawn
    /// but never presented didn't reach the screen.
    ///
    /// `n` frames span `n - 1` intervals. Dividing the interval count by the
    /// elapsed time gives the right rate even before the rolling window fills.
    pub(crate) fn fps(&self) -> f32 {
        if self.present_times.len() < 2 {
            return 0.;
        }
        let (Some(oldest), Some(newest)) = (self.present_times.front(), self.present_times.back())
        else {
            return 0.;
        };
        let span = newest.duration_since(*oldest).as_secs_f32();
        if span <= 0. {
            return 0.;
        }
        (self.present_times.len() - 1) as f32 / span
    }

    /// Mean interval between presentations in [`FPS_WINDOW`], as shown in the
    /// platform overlay. This is the reciprocal of [`fps`](Self::fps) or zero
    /// if there's no rate.
    pub(crate) fn present_interval(&self) -> Duration {
        let fps = self.fps();
        if fps <= 0. {
            return Duration::ZERO;
        }
        Duration::from_secs_f32(1. / fps)
    }

    pub(crate) fn samples(&self) -> impl ExactSizeIterator<Item = &FrameSample> {
        self.samples.iter()
    }

    pub(crate) fn capacity(&self) -> usize {
        self.capacity
    }

    /// Share of the retained frames that overran `budget`, in `0..1`.
    pub(crate) fn over_budget_ratio(&self, budget: Duration) -> f32 {
        if self.samples.is_empty() {
            return 0.;
        }
        let over = self
            .samples
            .iter()
            .filter(|sample| sample.draw > budget)
            .count();
        over as f32 / self.samples.len() as f32
    }

    /// Mean draw time across the retained frames.
    pub(crate) fn mean_draw(&self) -> Duration {
        if self.samples.is_empty() {
            return Duration::ZERO;
        }
        let total: Duration = self.samples.iter().map(|sample| sample.draw).sum();
        total / self.samples.len() as u32
    }

    /// Draw time at the requested percentile of the retained frames. Use `0.95`
    /// for the 95th percentile.
    ///
    /// Fast frames can lower the mean enough to hide a stutter the user can
    /// see. The percentile shows how long the slower frames took, much as
    /// benchmarks report a 1% low alongside the average frame rate.
    ///
    /// The rank is the nearest one rather than an interpolation between two
    /// frames, so every value the HUD shows is a frame that was really drawn.
    pub(crate) fn percentile_draw(&self, percentile: f32) -> Duration {
        if self.samples.is_empty() {
            return Duration::ZERO;
        }
        let mut draws: Vec<Duration> = self.samples.iter().map(|sample| sample.draw).collect();
        draws.sort_unstable();

        let last = draws.len() - 1;
        let rank = (percentile.clamp(0., 1.) * last as f32).round() as usize;
        draws[rank.min(last)]
    }

    /// Mean number of invalidations coalesced into one retained frame.
    ///
    /// One means every redraw request produced a frame. A much higher value
    /// means requests arrived faster than the window could respond. Draw times
    /// alone can't reveal this wasted work because the frames that did render
    /// may all have been quick.
    pub(crate) fn mean_invalidations(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.;
        }
        let total: u64 = self.samples.iter().map(|sample| sample.invalidations).sum();
        total as f32 / self.samples.len() as f32
    }

    /// The slowest retained frame, used to scale the chart's y axis.
    pub(crate) fn peak_draw(&self) -> Duration {
        self.samples
            .iter()
            .map(|sample| sample.draw)
            .max()
            .unwrap_or_default()
    }

    /// Retains the cost of each drawn frame, newest last.
    fn ingest_draws(&mut self, timings: Vec<FrameTiming>) {
        for timing in timings {
            if timing.window_id != self.window_id {
                continue;
            }

            if let Some((since, notifies)) = self.own_frame_pending
                && timing.draw_start >= since
            {
                // The first draw after the clock tick covers the pending
                // notifications. Any additional invalidation means the
                // application also requested this frame.
                self.own_frame_pending = None;
                if timing.invalidations <= notifies {
                    continue;
                }
            }

            if self.warmup > 0 {
                self.warmup -= 1;
                continue;
            }

            if self.samples.len() == self.capacity {
                self.samples.pop_front();
            }
            self.samples.push_back(FrameSample {
                draw: timing.draw_duration(),
                invalidations: timing.invalidations,
            });
        }
    }

    /// Records when frames were presented and forgets the ones that have aged
    /// out of [`FPS_WINDOW`] as of `now`. `presented` must be in order.
    fn ingest_presents(&mut self, presented: impl IntoIterator<Item = Instant>, now: Instant) {
        self.present_times.extend(presented);

        while let Some(oldest) = self.present_times.front() {
            if now.duration_since(*oldest) > FPS_WINDOW {
                self.present_times.pop_front();
            } else {
                break;
            }
        }
    }
}

/// A sample of the resource usage shown beside the frame numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ResourceSample {
    /// CPU usage of this process. As in `top` and Activity Monitor, 100 means
    /// one fully occupied logical core. A process using a core and a half reads
    /// 150.
    ///
    /// Dividing by the core count would make a process using 48% of one core
    /// show 12% on a four-core laptop and 2% on a 24-core desktop. Even a UI
    /// thread using an entire core would show only about 4% on that desktop.
    pub cpu_percent: f32,
    /// Private memory used by this process in bytes. If that reading is
    /// unavailable, the sampler falls back to the resident set, which can
    /// consist mostly of shared library pages. See [`crate::memory`].
    pub memory_bytes: u64,
    /// The share of the GPU this process is using, and `None` on a platform
    /// that does not attribute GPU time per process. See [`crate::gpu`].
    pub gpu_percent: Option<f32>,
}

/// Averages the resource readings taken inside a trailing window.
///
/// CPU and GPU usage cover different sampling intervals. Memory is a snapshot
/// of an allocator that grows and releases memory in steps. Even at a steady
/// workload, consecutive readings can differ by tens of percent. Averaging a
/// few samples makes the figures easier to read and delays a real change by at
/// most the length of the window.
#[cfg(not(target_family = "wasm"))]
#[derive(Debug)]
pub(crate) struct ResourceHistory {
    samples: VecDeque<(Instant, ResourceSample)>,
    window: Duration,
}

#[cfg(not(target_family = "wasm"))]
impl ResourceHistory {
    pub(crate) fn new(window: Duration) -> Self {
        Self {
            samples: VecDeque::new(),
            window,
        }
    }

    pub(crate) fn push(&mut self, sample: ResourceSample, now: Instant) {
        self.samples.push_back((now, sample));
        while let Some((at, _)) = self.samples.front() {
            if now.duration_since(*at) > self.window {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    /// The mean of the retained readings, or `None` before the first one has
    /// landed.
    ///
    /// Only samples with a GPU reading count toward the GPU average. Treating a
    /// missing reading as zero would cause a spurious dip.
    pub(crate) fn mean(&self) -> Option<ResourceSample> {
        if self.samples.is_empty() {
            return None;
        }

        let count = self.samples.len() as f32;
        let cpu_percent = self
            .samples
            .iter()
            .map(|(_, sample)| sample.cpu_percent)
            .sum::<f32>()
            / count;
        // Byte counts can be large. Only time limits the number of samples, so
        // use a wide sum to avoid overflow at high sampling rates.
        let memory_bytes = self
            .samples
            .iter()
            .map(|(_, sample)| u128::from(sample.memory_bytes))
            .sum::<u128>()
            / self.samples.len() as u128;

        let (gpu_total, readings) = self
            .samples
            .iter()
            .filter_map(|(_, sample)| sample.gpu_percent)
            .fold((0., 0u32), |(total, count), percent| {
                (total + percent, count + 1)
            });

        Some(ResourceSample {
            cpu_percent,
            memory_bytes: memory_bytes as u64,
            gpu_percent: (readings > 0).then(|| gpu_total / readings as f32),
        })
    }
}

/// Samples this process' CPU, memory, and GPU usage.
///
/// Refreshing is a blocking syscall walk, so this must be driven from a
/// background thread rather than from the render loop.
#[cfg(not(target_family = "wasm"))]
pub(crate) struct ResourceProbe {
    system: sysinfo::System,
    pid: sysinfo::Pid,
    /// `None` when this platform publishes no per-process GPU counter, which
    /// the HUD shows by leaving the reading out rather than at a flat zero.
    gpu: Option<crate::gpu::GpuProbe>,
    /// `None` when this platform publishes no private-memory counter, and the
    /// reading falls back to the resident set `sysinfo` reports.
    memory: Option<crate::memory::MemoryProbe>,
    history: ResourceHistory,
}

#[cfg(not(target_family = "wasm"))]
impl ResourceProbe {
    /// Returns `None` when the current process id cannot be determined, which
    /// is the only way sampling can be unavailable on a supported platform.
    pub(crate) fn new(window: Duration) -> Option<Self> {
        let pid = sysinfo::get_current_pid().ok()?;

        let mut probe = Self {
            system: sysinfo::System::new(),
            pid,
            gpu: crate::gpu::GpuProbe::new(),
            memory: crate::memory::MemoryProbe::new(),
            history: ResourceHistory::new(window),
        };
        // `cpu_usage` measures the difference between refreshes and starts at
        // zero. Establish the baseline before sampling.
        probe.refresh();
        Some(probe)
    }

    /// Takes a reading and returns the mean over the window. The probe knows
    /// the sampling interval, so it can smooth the readings before sending them
    /// to the render thread. That thread needs neither the history nor the
    /// calculation.
    pub(crate) fn sample(&mut self) -> Option<ResourceSample> {
        let reading = self.read()?;
        self.history.push(reading, Instant::now());
        self.history.mean()
    }

    fn read(&mut self) -> Option<ResourceSample> {
        self.refresh();
        // Both are sampled before the process is borrowed out of `self.system`,
        // so the borrows of `self` do not overlap.
        let gpu_percent = self.gpu.as_mut().and_then(crate::gpu::GpuProbe::sample);
        let private = self
            .memory
            .as_mut()
            .and_then(crate::memory::MemoryProbe::sample);

        let process = self.system.process(self.pid)?;
        Some(ResourceSample {
            // Left on `sysinfo`'s own scale, which is 100 per saturated core.
            cpu_percent: process.cpu_usage(),
            memory_bytes: private.unwrap_or_else(|| process.memory()),
            gpu_percent,
        })
    }

    fn refresh(&mut self) {
        self.system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[self.pid]),
            false,
            sysinfo::ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory(),
        );
    }
}

/// The shortest interval at which CPU usage can be meaningfully resampled.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn minimum_resource_interval() -> Duration {
    sysinfo::MINIMUM_CPU_UPDATE_INTERVAL
}

#[cfg(target_family = "wasm")]
pub(crate) fn minimum_resource_interval() -> Duration {
    Duration::from_millis(200)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sampler past its warm-up, which is where every statistic below is
    /// measured from. The warm-up itself is covered by its own test.
    fn warmed_sampler(window_id: WindowId, capacity: usize) -> FrameSampler {
        let mut sampler = FrameSampler::new(window_id, capacity);
        sampler.warmup = 0;
        sampler.drained_backlog = true;
        sampler
    }

    // GPUI stamps frames with `scheduler::Instant`, which re-exports
    // `std::time::Instant` off the web, so tests can build one without pulling
    // in the `scheduler` crate.
    fn timing(window_id: WindowId, draw: Duration) -> FrameTiming {
        coalesced(window_id, draw, 1)
    }

    /// A frame that answered `invalidations` requests to redraw at once.
    fn coalesced(window_id: WindowId, draw: Duration, invalidations: u64) -> FrameTiming {
        let start = std::time::Instant::now();
        FrameTiming {
            window_id,
            dirty_at: None,
            invalidations,
            draw_start: start,
            draw_end: start + draw,
        }
    }

    /// A sampler holding one frame per entry in `draws`, in milliseconds.
    fn sampler_of(draws: &[u64]) -> FrameSampler {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 256);
        for millis in draws {
            sampler.ingest_draws(vec![timing(window_id, Duration::from_millis(*millis))]);
        }
        sampler
    }

    /// A frame whose draw began at `start`.
    fn frame_at(
        window_id: WindowId,
        start: Instant,
        draw: Duration,
        invalidations: u64,
    ) -> FrameTiming {
        FrameTiming {
            window_id,
            dirty_at: None,
            invalidations,
            draw_start: start,
            draw_end: start + draw,
        }
    }

    #[test]
    fn the_frame_answering_the_huds_own_clock_is_not_a_sample() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 8);
        let tick = Instant::now();

        sampler.expect_own_frame(tick);
        // Only the clock's notify was pending, so this draw is the HUD's.
        sampler.ingest_draws(vec![frame_at(
            window_id,
            tick + Duration::from_millis(1),
            Duration::from_millis(12),
            1,
        )]);
        assert_eq!(sampler.samples().len(), 0);

        // The frames after it are the application's again.
        sampler.ingest_draws(vec![frame_at(
            window_id,
            tick + Duration::from_millis(200),
            Duration::from_millis(5),
            1,
        )]);
        assert_eq!(sampler.mean_draw(), Duration::from_millis(5));
    }

    #[test]
    fn a_frame_the_application_also_asked_for_stays_a_sample() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 8);
        let tick = Instant::now();

        sampler.expect_own_frame(tick);
        // The application also invalidated this frame, so its cost counts.
        sampler.ingest_draws(vec![frame_at(
            window_id,
            tick + Duration::from_millis(1),
            Duration::from_millis(12),
            2,
        )]);
        assert_eq!(sampler.mean_draw(), Duration::from_millis(12));

        // The previous frame used up the notification, so the next frame
        // belongs to the application.
        sampler.ingest_draws(vec![frame_at(
            window_id,
            tick + Duration::from_millis(300),
            Duration::from_millis(6),
            1,
        )]);
        assert_eq!(sampler.samples().len(), 2);
    }

    #[test]
    fn several_unanswered_ticks_are_still_one_frame_of_the_huds() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 8);
        let tick = Instant::now();

        // An occluded window is not drawn, so the clock's notifies pile up in
        // the frame that is finally drawn when it comes back.
        sampler.expect_own_frame(tick);
        sampler.expect_own_frame(tick + Duration::from_millis(500));
        sampler.expect_own_frame(tick + Duration::from_millis(1000));
        sampler.ingest_draws(vec![frame_at(
            window_id,
            tick + Duration::from_millis(1100),
            Duration::from_millis(30),
            3,
        )]);
        assert_eq!(sampler.samples().len(), 0);

        // One more invalidation than the clock accounts for is the
        // application's, and the frame is sampled.
        sampler.expect_own_frame(tick + Duration::from_millis(1500));
        sampler.expect_own_frame(tick + Duration::from_millis(2000));
        sampler.ingest_draws(vec![frame_at(
            window_id,
            tick + Duration::from_millis(2100),
            Duration::from_millis(9),
            3,
        )]);
        assert_eq!(sampler.mean_draw(), Duration::from_millis(9));
    }

    #[test]
    fn a_frame_drawn_before_the_clock_fired_is_the_applications() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 8);
        let tick = Instant::now();

        sampler.expect_own_frame(tick);
        // This draw predates the clock tick. The notification stays pending for
        // the first draw after the tick.
        sampler.ingest_draws(vec![frame_at(
            window_id,
            tick - Duration::from_millis(5),
            Duration::from_millis(7),
            1,
        )]);
        assert_eq!(sampler.samples().len(), 1);

        sampler.ingest_draws(vec![frame_at(
            window_id,
            tick + Duration::from_millis(1),
            Duration::from_millis(12),
            1,
        )]);
        assert_eq!(
            sampler.samples().len(),
            1,
            "the clock's own frame was sampled"
        );
        assert_eq!(sampler.mean_draw(), Duration::from_millis(7));
    }

    #[test]
    fn a_reset_sampler_keeps_nothing_and_warms_up_again() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 8);
        sampler.ingest_draws(vec![timing(window_id, Duration::from_millis(5))]);
        sampler.ingest_presents([Instant::now()], Instant::now());
        assert_eq!(sampler.samples().len(), 1);

        sampler.reset();
        assert_eq!(sampler.samples().len(), 0);
        assert_eq!(sampler.fps(), 0.);
        assert_eq!(sampler.capacity(), 8);

        // The first frames after coming back are warm-up again.
        sampler.ingest_draws(vec![timing(window_id, Duration::from_millis(5))]);
        assert_eq!(sampler.samples().len(), 0);
    }

    #[test]
    fn ignores_frames_from_other_windows() {
        let ours = WindowId::from(1);
        let theirs = WindowId::from(2);
        let mut sampler = warmed_sampler(ours, 8);

        sampler.ingest_draws(vec![
            timing(ours, Duration::from_millis(8)),
            timing(theirs, Duration::from_millis(40)),
            timing(ours, Duration::from_millis(9)),
        ]);

        assert_eq!(sampler.samples().len(), 2);
        assert_eq!(sampler.peak_draw(), Duration::from_millis(9));
    }

    #[test]
    fn drops_oldest_samples_beyond_capacity() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 2);

        for millis in [5, 6, 7] {
            sampler.ingest_draws(vec![timing(window_id, Duration::from_millis(millis))]);
        }

        let draws: Vec<_> = sampler.samples().map(|sample| sample.draw).collect();
        assert_eq!(
            draws,
            vec![Duration::from_millis(6), Duration::from_millis(7)]
        );
    }

    /// Feeds `count` presents spaced `interval` apart and returns the resulting
    /// rate.
    fn measure_fps(count: u64, interval: Duration) -> f32 {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 256);
        let start = Instant::now();

        for frame in 0..count {
            let presented = start + interval * frame as u32;
            sampler.ingest_presents([presented], presented);
        }
        sampler.fps()
    }

    #[test]
    fn the_cold_start_never_reaches_the_readings() {
        let window_id = WindowId::from(1);
        let mut sampler = FrameSampler::new(window_id, 256);
        let budget = Duration::from_micros(16_667);

        // What a window costs before any cache is warm, followed by what it
        // costs to run. Ingested straight, without the drain `tick` does, so
        // only the warm-up itself is under test.
        sampler.ingest_draws(vec![timing(window_id, Duration::from_millis(100))]);
        for _ in 1..WARMUP_FRAMES {
            sampler.ingest_draws(vec![timing(window_id, Duration::from_millis(40))]);
        }
        for _ in 0..20 {
            sampler.ingest_draws(vec![timing(window_id, Duration::from_millis(5))]);
        }

        assert_eq!(sampler.mean_draw(), Duration::from_millis(5));
        assert_eq!(sampler.percentile_draw(0.95), Duration::from_millis(5));
        assert_eq!(
            sampler.over_budget_ratio(budget),
            0.,
            "a window that opened is not a window that is dropping frames"
        );
    }

    #[test]
    fn fps_is_taken_from_when_frames_were_presented_not_when_they_were_read() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 256);
        let start = Instant::now();
        let interval = Duration::from_millis(10);

        // A HUD that draws with the window reads the trace in batches. Using
        // the read time would give all 61 frames the same timestamp and no
        // rate. Their presentation times span 600 ms, or 100 FPS.
        let presents: Vec<Instant> = (0..61).map(|frame| start + interval * frame).collect();
        let read_at = start + Duration::from_millis(600);
        sampler.ingest_presents(presents, read_at);
        assert!((sampler.fps() - 100.).abs() < 0.5, "{}", sampler.fps());
        assert!(
            (sampler.present_interval().as_secs_f32() * 1000. - 10.).abs() < 0.1,
            "{:?}",
            sampler.present_interval()
        );

        // A second later every sample has expired and the rate is zero.
        sampler.ingest_presents([], read_at + Duration::from_millis(1_100));
        assert_eq!(sampler.fps(), 0.);
        assert_eq!(sampler.present_interval(), Duration::ZERO);
    }

    #[test]
    fn fps_is_frames_divided_by_the_span_they_cover() {
        // `n` frames delimit `n - 1` intervals. Counting frames instead of
        // intervals would add `1 / span` to the rate, or 10 FPS over the 100 ms
        // span here. Eleven frames spaced 10 ms apart give 100 FPS.
        assert!((measure_fps(11, Duration::from_millis(10)) - 100.).abs() < 0.5);

        // At 1 ms per interval, the same span now contains 100 intervals and
        // gives 1,000 FPS.
        assert!((measure_fps(101, Duration::from_millis(1)) - 1000.).abs() < 5.);
    }

    #[test]
    fn fps_matches_the_common_refresh_rates() {
        for (interval_micros, expected) in [
            (16_667, 60.), // 60Hz
            (8_333, 120.), // 120Hz
            (33_333, 30.), // 30Hz
            (6_944, 144.), // 144Hz
        ] {
            let interval = Duration::from_micros(interval_micros);
            // A full second of frames at that interval.
            let count = 1_000_000 / interval_micros;
            let measured = measure_fps(count, interval);
            assert!(
                (measured - expected).abs() < 1.,
                "{interval_micros}us frames measured {measured}, expected {expected}"
            );
        }
    }

    #[test]
    fn fps_needs_two_frames_to_have_a_rate_at_all() {
        // A single frame delimits no interval, so there is nothing to divide by
        // and the honest answer is zero rather than a guess.
        assert_eq!(measure_fps(0, Duration::from_millis(10)), 0.);
        assert_eq!(measure_fps(1, Duration::from_millis(10)), 0.);
        assert!(measure_fps(2, Duration::from_millis(10)) > 0.);
    }

    /// The resource history only exists off the web, where there is a process
    /// to sample in the first place.
    #[cfg(not(target_family = "wasm"))]
    mod resource_history {
        use super::*;

        fn resources(
            cpu_percent: f32,
            memory_bytes: u64,
            gpu_percent: Option<f32>,
        ) -> ResourceSample {
            ResourceSample {
                cpu_percent,
                memory_bytes,
                gpu_percent,
            }
        }

        #[test]
        fn resource_readings_average_over_the_window() {
            let mut history = ResourceHistory::new(Duration::from_secs(3));
            let start = Instant::now();

            // Four readings one second apart fit in an inclusive three-second
            // window. The oldest reading is exactly three seconds old.
            for (second, cpu) in [(0, 400.), (1, 100.), (2, 200.), (3, 300.)] {
                history.push(
                    resources(cpu, 100 * 1024 * 1024, Some(cpu / 10.)),
                    start + Duration::from_secs(second),
                );
            }

            let mean = history.mean().expect("four readings have landed");
            assert!((mean.cpu_percent - 250.).abs() < 0.01);
            assert!((mean.gpu_percent.expect("every reading carried one") - 25.).abs() < 0.01);
            assert_eq!(mean.memory_bytes, 100 * 1024 * 1024);

            // A fifth a second later pushes the first out, so the reading that
            // was four times the others stops weighing on the mean.
            history.push(
                resources(100., 100 * 1024 * 1024, Some(10.)),
                start + Duration::from_secs(4),
            );
            let mean = history.mean().expect("the window still holds four");
            assert!((mean.cpu_percent - 175.).abs() < 0.01);
        }

        /// Averaging preserves the per-core scale. A process keeping two cores
        /// busy still reads 200.
        #[test]
        fn averaging_does_not_cap_the_cpu_reading() {
            let mut history = ResourceHistory::new(Duration::from_secs(3));
            let now = Instant::now();

            history.push(resources(150., 0, None), now);
            history.push(resources(250., 0, None), now);

            let mean = history.mean().expect("two readings have landed");
            assert!((mean.cpu_percent - 200.).abs() < 0.01);
        }

        #[test]
        fn a_gap_in_the_gpu_counter_does_not_read_as_a_dip() {
            let mut history = ResourceHistory::new(Duration::from_secs(3));
            let now = Instant::now();

            // The middle reading lacks GPU data. Averaging it as zero would
            // give 40%. Use only the two samples with readings.
            history.push(resources(0., 0, Some(60.)), now);
            history.push(resources(0., 0, None), now);
            history.push(resources(0., 0, Some(60.)), now);

            let mean = history.mean().expect("three readings have landed");
            assert_eq!(mean.gpu_percent, Some(60.));
        }

        #[test]
        fn a_platform_with_no_gpu_counter_stays_without_one() {
            let mut history = ResourceHistory::new(Duration::from_secs(3));
            assert!(history.mean().is_none(), "nothing has been sampled yet");

            history.push(resources(12., 0, None), Instant::now());
            assert_eq!(
                history.mean().expect("one reading has landed").gpu_percent,
                None
            );
        }
    }

    #[test]
    fn simultaneous_frames_do_not_divide_by_zero() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 64);
        let now = Instant::now();

        // Three presents on one instant -- what a trace with no clock behind
        // it would say -- span nothing, and nothing is divided by that.
        sampler.ingest_presents([now, now, now], now);

        assert_eq!(sampler.fps(), 0.);
    }

    #[test]
    fn the_percentile_is_the_frame_at_the_nearest_rank() {
        // Twenty frames, so the 95th percentile is rank 0.95 * 19 = 18.05,
        // which rounds to the second slowest.
        let mut draws: Vec<u64> = (1..=20).collect();
        draws.reverse();
        let sampler = sampler_of(&draws);

        assert_eq!(sampler.percentile_draw(0.95), Duration::from_millis(19));
        assert_eq!(sampler.percentile_draw(1.), Duration::from_millis(20));
        assert_eq!(sampler.percentile_draw(0.), Duration::from_millis(1));
    }

    #[test]
    fn the_percentile_separates_a_stutter_the_mean_absorbs() {
        // Two frames take 20 times as long as the other 18. The mean stays
        // within a 60 Hz budget while the 95th percentile shows the stutter.
        let mut draws = vec![4; 18];
        draws.extend([80, 80]);
        let sampler = sampler_of(&draws);

        assert!(sampler.mean_draw() < Duration::from_millis(12));
        assert_eq!(sampler.percentile_draw(0.95), Duration::from_millis(80));
    }

    #[test]
    fn one_slow_frame_in_twenty_does_not_move_the_percentile() {
        // One frame in 20 accounts for the top 5%, so a lone slow frame won't
        // move the 95th percentile. The chart and axis still show the spike.
        // Unlike `peak_draw`, the percentile measures recurring slow frames.
        let mut draws = vec![4; 19];
        draws.push(80);
        let sampler = sampler_of(&draws);

        assert_eq!(sampler.percentile_draw(0.95), Duration::from_millis(4));
        assert_eq!(sampler.peak_draw(), Duration::from_millis(80));
    }

    #[test]
    fn an_empty_sampler_has_no_percentile_rather_than_a_guess() {
        let sampler = warmed_sampler(WindowId::from(1), 8);
        assert_eq!(sampler.percentile_draw(0.95), Duration::ZERO);
        assert_eq!(sampler.mean_invalidations(), 0.);
    }

    #[test]
    fn invalidations_average_over_the_retained_frames() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 8);

        // A window asked to redraw five times for every three frames it drew.
        for invalidations in [1, 3, 1] {
            sampler.ingest_draws(vec![coalesced(
                window_id,
                Duration::from_millis(4),
                invalidations,
            )]);
        }

        assert!((sampler.mean_invalidations() - 5. / 3.).abs() < f32::EPSILON);
    }

    #[test]
    fn frames_outside_the_rolling_window_stop_counting() {
        let window_id = WindowId::from(1);
        let mut sampler = warmed_sampler(window_id, 64);
        let start = Instant::now();

        for frame in 0..10 {
            let presented = start + Duration::from_millis(frame * 10);
            sampler.ingest_draws(vec![timing(window_id, Duration::from_millis(4))]);
            sampler.ingest_presents([presented], presented);
        }
        assert!(sampler.fps() > 0.);

        // After two idle seconds every frame is outside the rolling window, so
        // the rate falls to zero.
        sampler.ingest_presents([], start + Duration::from_secs(2));
        assert_eq!(sampler.fps(), 0.);
        // The chart history survives so the last known shape stays on screen.
        assert_eq!(sampler.samples().len(), 10);
    }
}
