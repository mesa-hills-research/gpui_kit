# gpui-fps

This real-time HUD for GPUI apps shows frames per second, frame time, dropped
frame rate, and the process's GPU, CPU, and memory use.

```
┌──────────────────────────┐
│ ﹋﹏ MAX 118 FPS ﹋︿﹏﹋  │  ← the trace runs behind the headline
│ FRAME             8.4 ms │  ← what a typical frame cost
│ P95              14.1 ms │  ← what its slow tail cost
│ DROP 0.0%       INV  1.0 │
│ GPU                31.0% │
│ CPU 142%       MEM 84 MB │
└──────────────────────────┘
```

GPUI's frame trace (`gpui::FrameTimingCollector`) measures time spent in
`Window::draw` directly. The trace and `FRAME` are green within the frame
budget, amber up to twice the budget, and red above that.

`MAX FPS` estimates the rate the window could sustain with a full redraw every
frame. It's `1 / FRAME` capped at the display's refresh rate. Measuring that
rate directly would require continuous redraws, costing the app a full layout
and paint per frame. Right-click to switch to `FPS` for the actual number of
frames presented per second.

The HUD works in any GPUI app without a dependency on `gpui-component`.

## Usage

### 1. Add the dependency

`gpui-fps` isn't published on crates.io. Use the commit for the `mhr-gpui-kit`
0.8.5 release in this repository:

```toml
[dependencies]
gpui-fps = { git = "https://github.com/mesa-hills-research/gpui_kit", rev = "a1e2c87d6f7b2999a36e91fd7424be69460299ff" } # v0.8.5
```

Your app and `gpui-fps` must resolve to the same `gpui` crate. Cargo unifies
them if both depend on the same `mhr-gpui` version. This commit and
`mhr-gpui-kit` 0.8.5 both use `mhr-gpui` 0.2.1. A `[patch]`, a different
`mhr-gpui` version, or a Zed checkout can introduce a second, incompatible
`gpui` crate. The compiler then reports mismatched `Window` types rather than
a version conflict.

### 2. Render it

Render the element returned by `fps_monitor` wherever you want the HUD to
appear. Give it a `relative()` parent because the HUD uses absolute positioning.

```rust
use gpui::*;
use gpui_fps::fps_monitor;

struct Example {
    show_fps: bool,
}

impl Render for Example {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .child("your app")
            .when(self.show_fps, |this| this.child(fps_monitor(window, cx)))
    }
}
```

You can call `fps_monitor` from `render` on every frame. It creates a monitor on
first use and reuses it for that window. Call it only once per window per frame
or the same monitor will appear twice.

To always show it, replace `when` with `.child(fps_monitor(window, cx))`.

### 3. Toggle it

The app owns the flag so you can observe it and save it with your settings.
There's no `toggle` function:

```rust
actions!(example, [ToggleFps]);

// At startup:
cx.bind_keys([KeyBinding::new("cmd-alt-f", ToggleFps, None)]);

// On the element that owns the flag:
div()
    .on_action(cx.listener(|this: &mut Example, _: &ToggleFps, _, cx| {
        this.show_fps = !this.show_fps;
        cx.notify();
    }))
```

To toggle the flag from a menu elsewhere in the window, store it in a global.
Call `window.refresh()` after changing the global. The change alone doesn't mark
the view dirty.

Click the HUD to show just the frame rate in a small tag. Click again to expand.

Turning the flag off stops rendering the HUD. After one second it stops its clock
and releases GPUI's frame trace. It costs nothing until you show it again.

## Customization

`fps_monitor` takes no options. To change the corner or frame budget, compose
`FpsMonitor` and `FpsOverlay` yourself. The monitor is an ordinary view, so you
can also embed it in a status bar:

```rust
use gpui_fps::{FpsMonitor, FpsOverlay};

let monitor = cx.new(|cx| {
    FpsMonitor::new(window, cx)
        .capacity(240)                                  // frames kept in the trace (default 120)
        .frame_budget(Duration::from_micros(6_944))     // 144 Hz instead of the display's rate
        .show_resources(true)                           // GPU, CPU, and memory (default true)
        .resource_interval(Duration::from_millis(500))  // default 500 ms
});

// Embedded:
div().child(monitor.clone())
// Or pinned to a corner of a relative parent:
div().relative().child(FpsOverlay::new(&monitor).anchor(Anchor::BottomLeft))
```

You can't override the palette. Other colors could make the HUD unreadable on
some backgrounds. See the [backdrop contrast details](#notes).

The HUD doesn't have a `continuous` option. Forcing a draw on every frame
would make GPUI render every view outside an `Entity::cached` boundary again.
The HUD would then count its own overhead as part of the app's cost.

Instead, the HUD requests one frame every 500 ms to update its numbers and
excludes that frame from the readings.

## Notes

The trace follows every frame. The numbers update twice a second so the digits
don't flicker too quickly to read. `FRAME` averages draw times over that interval
rather than showing an arbitrary sample of the latest frame.

GPUI can't read the pixels beneath an element, so the HUD can't adapt to the
background. A nearly opaque backdrop (alpha 0.92) limits the background's effect
on the displayed colors. Every foreground exceeds 4.5:1 contrast even over pure
white.

GPUI stores frame timings in a process-wide buffer. Each window needs a separate
monitor to filter the timings by window ID. `fps_monitor` handles that for you.
Disabling frame tracing clears the global buffer. Monitors use reference counting
so tracing stays on while another monitor or the app's own profiler needs it.

### Frame timing

The HUD color-codes `FRAME`, `P95`, and `DROP` against `frame_budget()`. The frame
rate itself has no grade. It can fall when the window is idle or obscured or the
display requests fewer frames. Coloring the rate would suggest the app was slow
even if every frame finished within budget.

`FRAME` is the mean draw time. `P95` is the 95th percentile of draw times for
retained frames. Fast frames can bring down the mean even when slow frames cause
visible stutters. The two numbers show both typical and slow frames. A single
outlier has little effect on `P95` but still appears in the chart and its axis.

`INV` is the mean number of invalidations combined into one frame. At 1, each
redraw request produced a frame. A value well above 1 means the window received
many more requests than it could draw. Frame times don't show the discarded
work because the frames actually drawn may be fast.

The HUD doesn't grade `INV`. Its baseline depends on how the app requests
redraws. An animation requesting a frame per tick and a data stream invalidating
the view on every message can both legitimately average more than 1.

### Process resources

A background thread samples CPU, memory, and GPU use. These coarse samples can
vary too quickly to read, so each number is a trailing three-second mean.
Resource sampling isn't available on the web.

`CPU` uses a single-core scale like `top`, Activity Monitor, and Task Manager's
per-process column. A fully occupied logical core counts as 100%. A process
using one and a half cores reports 150%. A reading of 140% means 1.4 cores.
Dividing by the core count would make
the same work appear as 12% on a four-core laptop and 2% on a 24-core desktop.
That scale can make a UI thread saturating one core look idle.

`MEM` reports memory attributable to the process. The resident set size (RSS)
also counts read-only pages of mapped shared libraries. In a windowed app that
can include hundreds of megabytes of graphics code that the process didn't
allocate and can't release. Other windows map the same code, so starting another
program can change the reading.

The HUD uses platform counters and falls back to RSS when no suitable counter
is available:

- On macOS, `proc_pid_rusage` returns `ri_phys_footprint`. Activity Monitor's
  Memory column and jetsam use the same counter.
- On Windows, `GetProcessMemoryInfo` returns private committed memory in
  `PrivateUsage`. Task Manager shows this as commit size.
- On Linux, `RssAnon` in `/proc/self/status` measures resident anonymous memory.
  It includes the heap, stacks, and private anonymous mappings but excludes
  mapped files. `Private_Dirty` in `smaps_rollup` is closer to the other
  platforms' measures. Reading it takes about 425 µs instead of 5 µs because it
  walks every mapping under the address space lock. The HUD avoids that overhead
  at the cost of missing a few megabytes of relocations.

`GPU` reports only this process's share. A device-wide reading would include
work outside the app's control. The HUD reads per-process counters without a
vendor SDK or elevated privileges:

- On macOS, Activity Monitor's GPU column uses `accumulatedGPUTime` for the
  process's accelerator clients in the IO registry.
- On Windows, the HUD filters `GPU Engine` PDH counters to this process's
  instances as Task Manager does for its GPU column.
- On Linux, the HUD reads `drm-engine-*` in `/proc/self/fdinfo` as `nvtop` and
  `intel_gpu_top` do.

On Windows and Linux several engines can run at once. The HUD reports the
busiest engine type instead of adding them up. This keeps the value within 100%
while the GPU still has spare capacity.

If the HUD can't access a per-process counter, it omits the GPU row rather than
showing zero. The web has no counter. On Intel Macs the accelerator clients
don't publish `AppUsage`. Some Linux drivers also lack a counter in `fdinfo`.
For example, NVIDIA's proprietary driver uses NVML instead.

## Example

```bash
cargo run -p fps_monitor
```

The example ports the three.js `webgl_lines_colors` demo. It draws Hilbert curves
smoothed with a centripetal Catmull-Rom spline. Adjust the number of curves to
see how the trace responds to rendering load.
