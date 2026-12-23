//! The same quote board rendered in Rust and JavaScript.
//!
//! The left panel uses Sitka components. The right panel runs the script in
//! `shell/crates/story/js/quotes/`. The motion demo in `js/motion/` runs in a
//! separate view so it adds no work to the quote list.
//!
//! Both panels read one `Entity<Market>`. The story registers the `market` host
//! module before starting the runtime so the script can read and update it.
//!
//! ```text
//!   Rust panel ──┐                                  ┌── main.js
//!   (rows drawn  │                                  │   (rows drawn
//!    with        ▼                                  ▼    with div/text)
//!    Label)   Entity<Market>  ◀── import "market" ───┐
//!                    │            quotes / ticks / watch
//!                    │ cx.notify()
//!                    ▼
//!              cx.observe(...) ──▶ re-renders both halves
//! ```
//!
//! # Comparing renders and repaints
//!
//! By default the feed updates the whole board every 50 ms. The counters
//! show how many frames GPUI draws and how often the script renders each
//! second. Select **Repaint only** to redraw the last description without
//! changing the data. Frames continue as the script render rate falls to zero.
//!
//! # Editing the script
//!
//! The story reads the script from disk on startup and when you press
//! **Reload script**. You can edit JavaScript without rebuilding Rust.
//!
//! The shell generates `sitka-gpui.d.ts` for editor completion and type checks.
//! The story declares the `market` exports in `MARKET_TYPES` and checks them at
//! registration. The standalone shell command below generates the runtime
//! declarations without the story's host module:
//!
//! ```bash
//! cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- types shell/crates/story/js/quotes
//! ```
//!
//! Only plain data crosses the boundary. `quotes()` returns an array of records.
//! `watch(symbol)` takes a string and returns a boolean or throws an exception.
//! The script can't pass callbacks to Rust, and Rust can't pass entity handles
//! back. Read theme tokens from `cx.theme()` during each render.

use std::{path::PathBuf, rc::Rc, time::Duration};

use gpui_shell::Watcher;
use gpui_shell::{
    RuntimeMetrics, ScriptView, ShellRoot, ShellRuntime,
    host_modules::{HostError, HostModule, HostObject, HostValue},
};
use sitka_gpui::base::Button as BaseButton;
use sitka_gpui::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
    button::Button,
    h_flex,
    label::Label,
    tab::{Tab, TabBar},
    v_flex,
};
use sitka_gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, Hsla, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
    prelude::FluentBuilder as _, px, relative, rems,
};

use gpui_component_story::{Story, section};

/// One instrument on the quote board.
#[derive(Clone)]
struct Quote {
    symbol: SharedString,
    name: SharedString,
    /// Price changes are relative to the session open, not the previous frame.
    open: f32,
    last: f32,
    volume: u64,
    watched: bool,
}

impl Quote {
    fn change(&self) -> f32 {
        self.last - self.open
    }

    fn change_percent(&self) -> f32 {
        if self.open == 0. {
            0.
        } else {
            self.change() / self.open * 100.
        }
    }

    /// Returns 1 for a gain, -1 for a loss, and 0 for a flat price. Both
    /// panels use the same threshold to choose the text color.
    fn direction(&self) -> i32 {
        match self.change() {
            change if change > 0.0005 => 1,
            change if change < -0.0005 => -1,
            _ => 0,
        }
    }
}

/// The quote board shared by Rust and JavaScript.
///
/// Host functions can't borrow the story directly. They capture a handle to
/// this entity so they can update it and notify observers.
pub struct Market {
    quotes: Vec<Quote>,
    /// Number of feed ticks. The script displays the last count it read.
    ticks: u64,
    /// A fixed seed makes the price sequence repeatable in tests.
    seed: u64,
}

/// Ten rows of six cells each. The board rebuilds every row without
/// virtualization, so it measures a watchlist rather than a large table.
/// The fixed-width symbol column fits both US tickers and Hong Kong codes.
const BOARD: [(&str, &str, f32); 10] = [
    ("AAPL.US", "Apple", 214.29),
    ("NVDA.US", "NVIDIA", 118.11),
    ("MSFT.US", "Microsoft", 421.53),
    ("TSLA.US", "Tesla", 249.83),
    ("AMZN.US", "Amazon", 186.34),
    ("GOOGL.US", "Alphabet", 165.27),
    ("META.US", "Meta", 502.18),
    ("700.HK", "Tencent", 372.40),
    ("9988.HK", "Alibaba", 78.15),
    ("0005.HK", "HSBC", 62.05),
];

impl Market {
    fn open() -> Self {
        Self {
            quotes: BOARD
                .into_iter()
                .map(|(symbol, name, open)| Quote {
                    symbol: symbol.into(),
                    name: name.into(),
                    open,
                    last: open,
                    volume: 0,
                    watched: false,
                })
                .collect(),
            ticks: 0,
            seed: 0x2545_f491_4f6c_dd1d,
        }
    }

    /// Updates prices and volumes across the whole board. Updating only one row
    /// would let a subtree cache hide the cost of a full rebuild.
    fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        for index in 0..self.quotes.len() {
            let drift = self.next_signed();
            let traded = self.next_unsigned() % 4_000;
            let quote = &mut self.quotes[index];
            // Use proportional changes so the movements look similar across prices.
            quote.last = (quote.last * (1. + drift * 0.0012)).max(0.01);
            quote.volume = quote.volume.wrapping_add(traded);
        }
    }

    /// Generates a repeatable sequence with xorshift64 and no dependencies.
    fn next_unsigned(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    /// Returns a value from -1.0 to 1.0.
    fn next_signed(&mut self) -> f32 {
        (self.next_unsigned() % 2_001) as f32 / 1_000. - 1.
    }

    fn watched_count(&self) -> usize {
        self.quotes.iter().filter(|quote| quote.watched).count()
    }

    /// Sets the watch flag to the value supplied by the Rust button.
    fn set_watched(&mut self, symbol: &str, watched: bool) {
        if let Some(quote) = self.quotes.iter_mut().find(|quote| quote.symbol == symbol) {
            quote.watched = watched;
        }
    }

    /// Toggles the watch flag for the symbol supplied by the script. Returns
    /// the new flag or an error listing the known symbols.
    fn watch(&mut self, symbol: &str) -> Result<bool, HostError> {
        match self
            .quotes
            .iter_mut()
            .find(|quote| quote.symbol.as_ref() == symbol)
        {
            Some(quote) => {
                quote.watched = !quote.watched;
                Ok(quote.watched)
            }
            None => {
                let known = self
                    .quotes
                    .iter()
                    .map(|quote| quote.symbol.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(HostError::new(format!(
                    "no quote for `{symbol}`; the board holds {known}"
                )))
            }
        }
    }

    /// Returns the number of rows whose watch flag changed.
    fn watch_all(&mut self, watched: bool) -> usize {
        let mut changed = 0;
        for quote in &mut self.quotes {
            if quote.watched != watched {
                quote.watched = watched;
                changed += 1;
            }
        }
        changed
    }

    /// Copies just the symbols and percentage changes for the summary. The
    /// background task owns this data because it can't access the app.
    fn movers(&self) -> Vec<(String, f32)> {
        self.quotes
            .iter()
            .map(|quote| (quote.symbol.to_string(), quote.change_percent()))
            .collect()
    }

    /// Returns the board as an array of records. Format the numbers in Rust
    /// so both panels round prices and percentages the same way.
    fn to_host_value(&self) -> HostValue {
        HostValue::Array(
            self.quotes
                .iter()
                .map(|quote| {
                    HostValue::from(
                        HostObject::new()
                            .field("symbol", quote.symbol.to_string())
                            .field("name", quote.name.to_string())
                            .field("last", format!("{:.2}", quote.last))
                            .field("change", format!("{:+.2}", quote.change()))
                            .field("percent", format!("{:+.2}%", quote.change_percent()))
                            .field("volume", thousands(quote.volume))
                            .field("direction", quote.direction())
                            .field("watched", quote.watched),
                    )
                })
                .collect(),
        )
    }
}

/// Formats volume for both panels, for example `1234567` as `1,234,567`.
fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The feed controls whether GPUI updates the quotes or just redraws the
/// view. A hover, scroll, cursor blink, or animation can also trigger a repaint
/// without a change to the underlying data. Both intervals are in milliseconds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Feed {
    Idle,
    /// Updates the board and invalidates the script view unless it's paused.
    Quotes(u64),
    /// Notifies the script view without changing anything it reads.
    Repaint(u64),
}

impl Feed {
    fn interval(self) -> Option<Duration> {
        match self {
            Feed::Idle => None,
            Feed::Quotes(ms) | Feed::Repaint(ms) => Some(Duration::from_millis(ms.max(1))),
        }
    }

    fn detail(self) -> String {
        match self {
            Feed::Idle => "nothing is driving the board".to_owned(),
            Feed::Quotes(ms) => format!("every price moves every {ms} ms"),
            Feed::Repaint(ms) => format!("the view is redrawn every {ms} ms"),
        }
    }

    fn caption(self) -> String {
        match self {
            Feed::Idle => "Off".to_owned(),
            Feed::Quotes(ms) => format!("Quotes · {ms} ms"),
            Feed::Repaint(ms) => format!("Repaint only · {ms} ms"),
        }
    }
}

/// The board as it appeared when the Rust panel paused.
///
/// The Rust panel reads the entity on each render, so it needs a copy to
/// keep displaying the same data. Pausing the script just stops invalidating
/// its last description when prices change.
#[derive(Clone)]
struct Frozen {
    quotes: Vec<Quote>,
    watched: usize,
    ticks: u64,
}

impl Frozen {
    fn capture(market: &Market) -> Self {
        Self {
            quotes: market.quotes.clone(),
            watched: market.watched_count(),
            ticks: market.ticks,
        }
    }
}

/// The board starts with the quotes feed running.
const OPENING_FEED: Feed = Feed::Quotes(50);

/// Feed options in display order.
const FEEDS: [(&str, Feed); 4] = [
    ("feed-off", Feed::Idle),
    ("feed-quotes-50", Feed::Quotes(50)),
    ("feed-quotes-16", Feed::Quotes(16)),
    ("feed-repaint-16", Feed::Repaint(16)),
];

/// Sample once a second to smooth out short-term fluctuations in the rates.
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

/// The entry file the script application directory must contain.
#[cfg(test)]
const ENTRY: &str = "main.js";

/// Resolves the script directory relative to this crate, regardless of the
/// working directory.
fn script_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("js/quotes")
}

/// Returns the directory of the separate native motion demo.
fn motion_script_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("js/motion")
}

/// Exposes only the `market` host module to the story. Scripts can't load
/// native code themselves. With the default empty registry, importing
/// `market` fails (see §17.6 of `docs/gpui-shell.md`).
fn install_host_modules(market: &Entity<Market>) {
    gpui_shell::export_module(market_module(market))
        .expect("`market` is free, and MARKET_TYPES describes what is registered");
}

fn market_module(market: &Entity<Market>) -> HostModule {
    let read = market.clone();
    let ticks = market.clone();
    let flip = market.clone();
    let bulk = market.clone();
    let summary = market.clone();

    HostModule::new("market")
        .declarations(MARKET_TYPES)
        .function("quotes", move |_| {
            with_app(|cx| read.read(cx).to_host_value())
        })
        // Read the tick count separately so the panel can show the last tick
        // it rendered. Repaints alone leave that number unchanged.
        .function("ticks", move |_| {
            with_app(|cx| HostValue::from(ticks.read(cx).ticks as f64))
        })
        .function("watch", move |arguments| {
            let symbol = arguments.string(0)?;
            with_app(|cx| {
                flip.update(cx, |market, cx| {
                    let watched = market.watch(&symbol)?;
                    // GPUI delivers the notification after the call returns.
                    // Updating both panels then avoids re-entering the script engine.
                    cx.notify();
                    Ok(HostValue::from(watched))
                })
            })?
        })
        // A synchronous summary would block rendering while the feed runs.
        .async_function("summary", move |_| {
            // Read the entity and get the executor on the main thread.
            let (movers, executor) =
                with_app(|cx| (summary.read(cx).movers(), cx.background_executor().clone()))?;

            // Simulate slow work on the background executor using owned data.
            Ok(async move {
                executor.timer(Duration::from_millis(900)).await;
                Ok(summarise(movers))
            })
        })
        .function("watch_all", move |arguments| {
            let watched = arguments.boolean(0)?;
            with_app(|cx| {
                bulk.update(cx, |market, cx| {
                    let changed = market.watch_all(watched);
                    if changed > 0 {
                        cx.notify();
                    }
                    HostValue::from(changed as f64)
                })
            })
        })
}

/// TypeScript declarations for the `market` module. At startup, `export_module`
/// checks that the declared exports match the registered functions.
const MARKET_TYPES: &str = r#"
/** One row of the board, as it crosses the boundary. */
export interface Quote {
  symbol: string;
  name: string;
  /** Already formatted by Rust, so both halves round the same way. */
  last: string;
  change: string;
  percent: string;
  volume: string;
  /** 1 up, -1 down, 0 unchanged. */
  direction: number;
  watched: boolean;
}

/** Every row on the board. */
export function quotes(): Quote[];
/** How many feed ticks have landed. */
export function ticks(): number;
/** Flips one row's watched flag and answers the new value. */
export function watch(symbol: string): boolean;
/** Sets every row, and answers how many actually moved. */
export function watch_all(watched: boolean): number;

/** A slow read of the board, computed off the main thread. */
export interface Summary {
  leader: string;
  leader_percent: string;
  laggard: string;
  laggard_percent: string;
  average_percent: string;
}

/**
 * The session's movers.
 *
 * Deliberately slow, and deliberately a promise: the board keeps ticking while
 * this is in flight, which is what a synchronous host function could not do.
 */
export function summary(): Promise<Summary>;
"#;

/// Builds the summary record on the background executor. It needs only the
/// copied data, so it can run without the app, window, or script engine.
fn summarise(movers: Vec<(String, f32)>) -> HostValue {
    let best = movers
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .cloned()
        .unwrap_or_default();
    let worst = movers
        .iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .cloned()
        .unwrap_or_default();
    let average = if movers.is_empty() {
        0.
    } else {
        movers.iter().map(|(_, percent)| percent).sum::<f32>() / movers.len() as f32
    };

    HostObject::new()
        .field("leader", best.0)
        .field("leader_percent", format!("{:+.2}%", best.1))
        .field("laggard", worst.0)
        .field("laggard_percent", format!("{:+.2}%", worst.1))
        .field("average_percent", format!("{average:+.2}%"))
        .into()
}

/// Borrows the current app for a host call. Host functions receive only their
/// arguments, so the shell supplies the app through the active call scope.
/// Returns an error outside a script call.
fn with_app<R>(read: impl FnOnce(&mut App) -> R) -> Result<R, HostError> {
    gpui_shell::with_current_app(read).ok_or_else(|| {
        HostError::new("the board is only reachable while a script call is in progress")
    })
}

pub struct ShellStory {
    focus_handle: FocusHandle,
    market: Entity<Market>,
    /// Keeps the JavaScript context alive while the views are mounted.
    runtime: Option<Rc<ShellRuntime>>,
    /// Owns the quote application's policy and generation while its view is mounted.
    script_root: Option<Entity<ShellRoot>>,
    script: Option<Entity<ScriptView>>,
    /// Keeps the motion demo out of the quote board's render path.
    motion_root: Option<Entity<ShellRoot>>,
    motion: Option<Entity<ScriptView>>,
    /// Replacing the watcher on reload stops polling the old view. A detached
    /// watcher would keep polling it.
    _script_watch: Option<Watcher>,
    _motion_watch: Option<Watcher>,
    /// Last load error to display even if the previous script is still loaded.
    script_error: Option<SharedString>,
    motion_error: Option<SharedString>,
    feed: Feed,
    /// Changing the generation stops the old feed loop on its next tick.
    feed_generation: u64,
    /// Last counter sample. The difference between samples gives the rate.
    sampled: RuntimeMetrics,
    rate: RuntimeMetrics,
    /// Snapshot displayed while the Rust panel is paused.
    frozen: Option<Frozen>,
    /// Stops market changes from invalidating the script's description.
    script_paused: bool,
}

impl Story for ShellStory {
    fn title() -> &'static str {
        "Shell"
    }

    fn description() -> &'static str {
        "Run a ticking JavaScript quote board beside a Rust one, sharing state \
         through a native module."
    }

    fn new_view(window: &mut Window, cx: &mut App) -> Entity<impl Render> {
        Self::view(window, cx)
    }
}

impl ShellStory {
    pub fn view(window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self::new(window, cx))
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Skip `gpui_shell::init` to preserve the Base tokens from the gallery's
        // theme. The script reads them through `cx.theme()` on each render. The
        // runtime builds its style reflection table on first use.
        let market = cx.new(|_| Market::open());
        install_host_modules(&market);

        // The feed and both panels update the same entity.
        cx.observe(&market, |this, _, cx| {
            if let Some(script) = &this.script.clone().filter(|_| !this.script_paused) {
                // The script reads the market through a host call. Use `refresh` to
                // rerun it. A plain `notify` would redraw the previous snapshot.
                script.update(cx, |view, cx| view.refresh(cx));
            }
            cx.notify();
        })
        .detach();

        let mut story = Self {
            focus_handle: cx.focus_handle(),
            market,
            runtime: None,
            script_root: None,
            script: None,
            motion_root: None,
            motion: None,
            _script_watch: None,
            _motion_watch: None,
            script_error: None,
            motion_error: None,
            feed: Feed::Idle,
            feed_generation: 0,
            sampled: RuntimeMetrics::default(),
            rate: RuntimeMetrics::default(),
            frozen: None,
            script_paused: false,
        };

        match ShellRuntime::new(cx) {
            Ok(runtime) => {
                story.runtime = Some(runtime);
                story.reload(window, cx);
                story.reload_motion(window, cx);
            }
            Err(error) => story.script_error = Some(error.to_string().into()),
        }

        story.sample_metrics(cx);
        story.set_feed(OPENING_FEED, cx);
        story
    }

    /// Samples the runtime once a second while the story is alive. Sampling
    /// continues with the feed off so the counters still show repaints.
    fn sample_metrics(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SAMPLE_INTERVAL).await;
                let alive = this.update(cx, |this, cx| {
                    let Some(runtime) = &this.runtime else {
                        return;
                    };
                    let reading = runtime.read_metrics();
                    this.rate = reading.since(&this.sampled);
                    this.sampled = reading;
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Switches feeds and starts a new loop unless the feed is off. Takes a
    /// fresh baseline to measure this feed without resetting the shared counters.
    fn set_feed(&mut self, feed: Feed, cx: &mut Context<Self>) {
        self.feed_generation += 1;
        self.feed = feed;

        self.sampled = match &self.runtime {
            Some(runtime) => runtime.read_metrics(),
            None => RuntimeMetrics::default(),
        };
        self.rate = RuntimeMetrics::default();
        cx.notify();

        let Some(interval) = feed.interval() else {
            return;
        };
        let generation = self.feed_generation;

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let running = this.update(cx, |this, cx| {
                    if this.feed_generation != generation {
                        return false;
                    }
                    this.tick(cx);
                    true
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Stops or restarts the Rust half.
    fn toggle_rust(&mut self, cx: &mut Context<Self>) {
        self.frozen = match self.frozen {
            Some(_) => None,
            None => Some(Frozen::capture(self.market.read(cx))),
        };
        cx.notify();
    }

    /// Pauses the script or refreshes it immediately on resume so it needn't
    /// wait for the next tick.
    fn toggle_script(&mut self, cx: &mut Context<Self>) {
        self.script_paused = !self.script_paused;
        if !self.script_paused
            && let Some(script) = &self.script
        {
            script.update(cx, |view, cx| view.refresh(cx));
        }
        cx.notify();
    }

    /// Advances the current feed by one tick.
    fn tick(&mut self, cx: &mut Context<Self>) {
        match self.feed {
            Feed::Idle => {}
            // The market observer refreshes the script when the board changes.
            Feed::Quotes(_) => self.market.update(cx, |market, cx| {
                market.tick();
                cx.notify();
            }),
            // Repaint the current snapshot without entering the VM.
            Feed::Repaint(_) => {
                if let Some(script) = &self.script {
                    script.update(cx, |_, cx| cx.notify());
                }
            }
        }
    }

    /// Loads the script from disk and replaces the root and view on success.
    /// The market entity survives the reload, so prices and watch flags persist.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };

        let loaded = runtime
            .try_load(script_directory(), window, cx)
            .and_then(|root| {
                let view = root
                    .read(cx)
                    .content()
                    .clone()
                    .downcast::<ScriptView>()
                    .map_err(|_| {
                        anyhow::anyhow!("the quote application did not mount a script view")
                    })?;

                #[cfg(debug_assertions)]
                {
                    self._script_watch = runtime.watch(&root, window, cx).ok();
                }
                Ok((root, view))
            });

        match loaded {
            Ok((root, view)) => {
                self.script_root = Some(root);
                self.script = Some(view);
                self.script_error = None;
            }
            Err(error) => self.script_error = Some(error.to_string().into()),
        }

        cx.notify();
    }

    /// Loads the motion demo in a separate view. It shares the runtime with the
    /// quote board but doesn't read the market.
    fn reload_motion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };

        let loaded = runtime
            .try_load(motion_script_directory(), window, cx)
            .and_then(|root| {
                let view = root
                    .read(cx)
                    .content()
                    .clone()
                    .downcast::<ScriptView>()
                    .map_err(|_| {
                        anyhow::anyhow!("the motion application did not mount a script view")
                    })?;

                #[cfg(debug_assertions)]
                {
                    self._motion_watch = runtime.watch(&root, window, cx).ok();
                }
                Ok((root, view))
            });

        match loaded {
            Ok((root, view)) => {
                self.motion_root = Some(root);
                self.motion = Some(view);
                self.motion_error = None;
            }
            Err(error) => self.motion_error = Some(error.to_string().into()),
        }

        cx.notify();
    }
}

/// Column widths in rems. Keep these in sync with `COLUMN` in `ui.js` so the
/// panels stay aligned as the window's text size changes.
const SYMBOL_COLUMN: f32 = 4.875;
const PRICE_COLUMN: f32 = 4.25;
const PERCENT_COLUMN: f32 = 4.125;
const VOLUME_COLUMN: f32 = 5.125;
/// Width of the watch marker and its empty header cell. Both reserve the
/// same space to keep column headings aligned.
const WATCH_MARKER: f32 = 0.375;

/// Match the compact row padding and gap in `ui.js`. Columns line up even
/// when there's little space between rows.
const ROW_PADDING: f32 = 0.125;
const ROW_GAP: f32 = 0.125;

/// Gap between the heading, header, rows, rule, and actions (`SPACE.md` in `ui.js`).
const BLOCK_GAP: f32 = 0.75;
/// Horizontal row padding (`SPACE.sm` in `ui.js`).
const ROW_INSET: f32 = 0.5;

/// Match `TYPE` in `ui.js`. Named sizes differ between the two frameworks and
/// would give the boards different heights.
const TITLE_SIZE: f32 = 0.8125;
const BODY_SIZE: f32 = 0.6875;
const LINE_HEIGHT: f32 = 1.4;

impl ShellStory {
    /// Lays out the Rust board with the same sections and gaps as `main.js`.
    fn rust_panel(
        &self,
        quotes: &[Quote],
        watched: usize,
        ticks: u64,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .w_full()
            .gap(rems(BLOCK_GAP))
            .child(self.rust_heading(quotes.len(), watched, ticks, cx))
            .child(self.rust_header(cx))
            .child(
                v_flex()
                    .w_full()
                    .gap(rems(ROW_GAP))
                    .children(quotes.iter().map(|quote| self.rust_row(quote, cx))),
            )
            .child(rule(cx))
            .child(self.rust_actions(quotes.len(), watched, cx))
    }

    fn rust_heading(
        &self,
        total: usize,
        watched: usize,
        ticks: u64,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .w_full()
            .items_start()
            .justify_between()
            .gap(rems(ROW_INSET))
            .child(
                v_flex()
                    .gap(rems(0.125))
                    .child(title("Live quotes", cx))
                    .child(muted(
                        "Drawn by shell_story.rs · prices read from Entity<Market>",
                        cx,
                    )),
            )
            .child(
                v_flex()
                    .items_end()
                    .gap(rems(0.125))
                    .child(body(format!("{watched} / {total} watched"), cx))
                    .child(muted(format!("tick {ticks}"), cx)),
            )
    }

    fn rust_actions(&self, total: usize, watched: usize, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(rems(ROW_INSET))
            // The heading shows the count. Only the empty watchlist needs a message.
            .child(muted(
                if watched == 0 {
                    "Nothing on the watchlist"
                } else {
                    ""
                },
                cx,
            ))
            .child(
                h_flex()
                    .gap(rems(0.25))
                    // Neither toolbar action takes priority, so outline both.
                    .child(
                        Button::new("watch-all")
                            .xsmall()
                            .outline()
                            .label("Watch all")
                            .disabled(watched == total)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.market.update(cx, |market, cx| {
                                    market.watch_all(true);
                                    cx.notify();
                                });
                            })),
                    )
                    .child(
                        Button::new("watch-none")
                            .xsmall()
                            .outline()
                            .label("Clear")
                            .disabled(watched == 0)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.market.update(cx, |market, cx| {
                                    market.watch_all(false);
                                    cx.notify();
                                });
                            })),
                    ),
            )
    }

    fn rust_header(&self, cx: &Context<Self>) -> impl IntoElement {
        let caption = |value: &'static str, width: f32, right: bool| {
            div()
                .w(rems(width))
                .flex_none()
                .when(right, |this| this.text_right())
                .child(muted(value, cx))
        };

        h_flex()
            .w_full()
            .items_center()
            .gap(rems(ROW_INSET))
            .px(rems(ROW_INSET))
            .pb(rems(0.25))
            .border_b_1()
            .border_color(cx.theme().border)
            .child(caption("Symbol", SYMBOL_COLUMN, false))
            .child(div().flex_1())
            .child(caption("Last", PRICE_COLUMN, true))
            .child(caption("Change", PERCENT_COLUMN, true))
            .child(caption("Volume", VOLUME_COLUMN, true))
            .child(div().w(rems(WATCH_MARKER)).flex_none())
    }

    fn rust_row(&self, quote: &Quote, cx: &Context<Self>) -> impl IntoElement {
        let symbol = quote.symbol.clone();
        let watched = quote.watched;
        let moved = direction_color(quote.direction(), cx);

        // Use the same Base button as the script. Both rows support keyboard
        // navigation, and neither inherits the component button's height or padding.
        BaseButton::new(SharedString::from(format!("quote-{symbol}")))
            .accessibility_label(format!("Watch {}", quote.name))
            .hover(|mut style| {
                style.background = Some(cx.theme().muted.into());
                style
            })
            .flex()
            .w_full()
            .items_center()
            .gap(rems(ROW_INSET))
            .px(rems(ROW_INSET))
            .py(rems(ROW_PADDING))
            .rounded(cx.theme().radius)
            .on_click(cx.listener(move |this, _, _, cx| {
                let symbol = symbol.clone();
                this.market.update(cx, |market, cx| {
                    market.set_watched(&symbol, !watched);
                    cx.notify();
                });
            }))
            .child(
                div()
                    .w(rems(SYMBOL_COLUMN))
                    .flex_none()
                    .child(body(quote.symbol.clone(), cx).font_medium()),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .child(muted(quote.name.clone(), cx)),
            )
            .child(
                div()
                    .w(rems(PRICE_COLUMN))
                    .flex_none()
                    .text_right()
                    .child(body(format!("{:.2}", quote.last), cx).text_color(moved)),
            )
            .child(
                div()
                    .w(rems(PERCENT_COLUMN))
                    .flex_none()
                    .text_right()
                    .child(body(format!("{:+.2}%", quote.change_percent()), cx).text_color(moved)),
            )
            .child(
                div()
                    .w(rems(VOLUME_COLUMN))
                    .flex_none()
                    .text_right()
                    .child(muted(thousands(quote.volume), cx)),
            )
            .child(
                div()
                    .w(rems(WATCH_MARKER))
                    .h(rems(WATCH_MARKER))
                    .flex_none()
                    .rounded_full()
                    .when(watched, |this| this.bg(cx.theme().primary)),
            )
    }

    /// Shows the current rates rather than totals since the window opened.
    fn readout(&self, cx: &Context<Self>) -> impl IntoElement {
        let script = self.rate.script_renders();
        let frames = self.rate.materializations();

        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .gap_6()
                    .child(reading(
                        "Script renders",
                        format!("{script}/s"),
                        // Separate JavaScript time from time spent in host calls
                        // like `quotes()`.
                        format!(
                            "{:.2} ms describing · {:.2} ms in host calls",
                            millis(self.rate.mean_script_only()),
                            millis(self.rate.mean_native()),
                        ),
                        cx,
                    ))
                    .child(reading(
                        "Frames drawn",
                        format!("{frames}/s"),
                        format!("{:.2} ms each", millis(self.rate.mean_materialize())),
                        cx,
                    ))
                    .child(reading("Feed", self.feed.caption(), self.feed.detail(), cx)),
            )
            .when(self.frozen.is_some() || self.script_paused, |this| {
                this.child(muted(
                    match (self.frozen.is_some(), self.script_paused) {
                        (true, true) => {
                            "Both halves are paused. The feed still runs, so the counters show \
                             what the window costs when neither board is following it."
                        }
                        (true, false) => {
                            "The Rust half is paused: it is drawing a copy of what it last read, \
                             because its render has no snapshot of its own to hold."
                        }
                        _ => {
                            "The script half is paused: nobody is telling it its description went \
                             stale, so it keeps drawing the one it already published — and the \
                             script render count is zero while the board next to it moves."
                        }
                    },
                    cx,
                ))
            })
            .child(muted(
                format!(
                    "Slowest single script render this run: {:.2} ms",
                    millis(self.sampled.slowest_script_render()),
                ),
                cx,
            ))
            .child(muted(shape_repeats(&self.rate), cx))
            .child(
                Label::new(match self.feed {
                    Feed::Idle => {
                        "No feed: hovering the script panel draws frames and runs no script."
                    }
                    Feed::Quotes(_) => {
                        "The script reads the prices, so every tick invalidates its snapshot: \
                         script renders track the feed, not the frame rate."
                    }
                    Feed::Repaint(_) => {
                        "Nothing the script reads changed, so every tick repaints the snapshot it \
                         already published: frames climb, script renders stay at zero."
                    }
                })
                .text_xs()
                .text_color(cx.theme().muted_foreground),
            )
    }

    fn script_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .gap_2()
            .when_some(self.script_error.clone(), |this, message| {
                this.child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .p_2()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().danger)
                        .child(Label::new("The script did not load").text_xs())
                        .child(
                            Label::new(message)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
            })
            .children(self.script.clone())
    }

    fn motion_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .gap_2()
            .when_some(self.motion_error.clone(), |this, message| {
                this.child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .p_2()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().danger)
                        .child(Label::new("The motion script did not load").text_xs())
                        .child(
                            Label::new(message)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
            })
            .children(self.motion.clone())
    }
}

/// Pauses or resumes one panel. The label already indicates the state,
/// so the button doesn't need a selected style.
fn pause_button(
    id: &'static str,
    paused: bool,
    on_click: impl Fn(&sitka_gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .xsmall()
        .outline()
        .label(if paused { "Resume" } else { "Pause" })
        .on_click(on_click)
}

/// Matches the title, label, and muted text styles in `ui.js`.
fn title(value: impl Into<SharedString>, cx: &Context<ShellStory>) -> Label {
    Label::new(value)
        .text_size(rems(TITLE_SIZE))
        .line_height(relative(1.3))
        .font_semibold()
        .text_color(cx.theme().foreground)
}

fn body(value: impl Into<SharedString>, cx: &Context<ShellStory>) -> Label {
    Label::new(value)
        .text_size(rems(BODY_SIZE))
        .line_height(relative(LINE_HEIGHT))
        .text_color(cx.theme().foreground)
}

fn muted(value: impl Into<SharedString>, cx: &Context<ShellStory>) -> Label {
    Label::new(value)
        .text_size(rems(BODY_SIZE))
        .line_height(relative(LINE_HEIGHT))
        .text_color(cx.theme().muted_foreground)
}

/// Draws a one-pixel rule between the rows and the actions.
fn rule(cx: &Context<ShellStory>) -> impl IntoElement {
    div().w_full().h(px(1.)).flex_none().bg(cx.theme().border)
}

/// Uses the Rust theme's success, danger, and foreground colors for gains,
/// losses, and flat prices. The script defines its own green for gains.
fn direction_color(direction: i32, cx: &Context<ShellStory>) -> Hsla {
    match direction {
        1 => cx.theme().success,
        -1 => cx.theme().danger,
        _ => cx.theme().foreground,
    }
}

/// The thread-local registry holds closures that capture the market entity.
/// Clear it when the story closes or GPUI will report a leaked handle.
impl Drop for ShellStory {
    fn drop(&mut self) {
        gpui_shell::clear_exported_modules();
    }
}

impl Focusable for ShellStory {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ShellStory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Only the Rust panel needs a copy. The paused script keeps its last
        // published description.
        let shown = match &self.frozen {
            Some(frozen) => frozen.clone(),
            None => Frozen::capture(self.market.read(cx)),
        };
        let (quotes, watched, ticks) = (shown.quotes, shown.watched, shown.ticks);

        v_flex()
            .size_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_4()
                    .child(
                        div().flex_1().child(
                            section("Rust")
                                .sub_title(pause_button(
                                    "pause-rust",
                                    self.frozen.is_some(),
                                    cx.listener(|this, _, _, cx| this.toggle_rust(cx)),
                                ))
                                .v_flex()
                                .child(self.rust_panel(&quotes, watched, ticks, cx)),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            section("JavaScript · gpui-shell")
                                .sub_title(
                                    h_flex()
                                        .gap(rems(0.25))
                                        .child(pause_button(
                                            "pause-script",
                                            self.script_paused,
                                            cx.listener(|this, _, _, cx| this.toggle_script(cx)),
                                        ))
                                        .child(
                                            Button::new("reload-script")
                                                .xsmall()
                                                .outline()
                                                .label("Reload script")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.reload(window, cx);
                                                })),
                                        ),
                                )
                                .v_flex()
                                .child(self.script_panel(cx)),
                        ),
                    ),
            )
            .child(
                section("Render frequency")
                    .description(
                        "A script render and a GPUI frame are not the same event. Change the feed \
                         and watch the two counters come apart.",
                    )
                    // The four segments are choices for one setting, not four commands.
                    .sub_title(
                        div().min_w_0().flex_1().max_w(rems(32.)).child(
                            TabBar::new("feed")
                                .w_full()
                                .segmented()
                                .selected_index(
                                    FEEDS
                                        .iter()
                                        .position(|(_, feed)| *feed == self.feed)
                                        .unwrap_or(0),
                                )
                                .on_click(cx.listener(|this, index: &usize, _, cx| {
                                    if let Some((_, feed)) = FEEDS.get(*index) {
                                        this.set_feed(*feed, cx);
                                    }
                                }))
                                .children(FEEDS.map(|(_, feed)| Tab::new().label(feed.caption()))),
                        ),
                    )
                    .v_flex()
                    .child(self.readout(cx)),
            )
            .child(
                section("Native motion · gpui-shell")
                    .description(
                        "A separate ScriptView with pixel targets. Clicking a control retargets \
                         transition or spring tracks; GPUI owns every in-between frame.",
                    )
                    .sub_title(
                        Button::new("reload-motion-script")
                            .xsmall()
                            .outline()
                            .label("Reload motion")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload_motion(window, cx);
                            })),
                    )
                    .v_flex()
                    .child(self.motion_panel(cx)),
            )
            .child(
                section("Where the boundary is")
                    .description(
                        "The script holds no host object. Market data crosses the one native \
                         module this story registered; appearance comes from gpui-shell's \
                         call-scoped context.",
                    )
                    .v_flex()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1()
                            .child(boundary_line(
                                "native(\"market\")",
                                "quotes() · ticks() · watch(symbol) · watch_all(on)",
                                cx,
                            ))
                            .child(boundary_line(
                                "cx.theme()",
                                "read-only semantic colors, spacing, radius and mode",
                                cx,
                            ))
                            .child(boundary_line(
                                "Editing main.js",
                                "needs no rebuild: press Reload script above",
                                cx,
                            )),
                    ),
            )
    }
}

/// Displays a counter between its label and explanation. Keep the number
/// prominent so readers can compare rates at a glance.
fn reading(
    caption: &'static str,
    value: String,
    detail: String,
    cx: &Context<ShellStory>,
) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            Label::new(caption)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .child(Label::new(value).font_semibold())
        .child(
            Label::new(detail)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Reports how often a rebuild produced the same structure as the previous
/// one. This rate bounds the potential hit rate of a template cache. The
/// counter itself skips no work (see §20.7 of `docs/gpui-shell.md`).
fn shape_repeats(rate: &RuntimeMetrics) -> String {
    let compared = rate.structure_repeats() + rate.structure_changes();
    match rate.structure_repeat_rate() {
        Some(share) => format!(
            "Shape repeated on {} of {compared} rebuilds ({:.0}%): the values moved and the \
             structure did not.",
            rate.structure_repeats(),
            share * 100.0,
        ),
        None => "No rebuild has had a previous description to compare with yet.".to_string(),
    }
}

/// Pairs a host call with its description. Align the names in one column
/// so they're easy to scan.
fn boundary_line(
    call: &'static str,
    detail: &'static str,
    cx: &Context<ShellStory>,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .child(Label::new(call).text_xs().font_medium().w_48())
        .child(
            Label::new(detail)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
}

#[cfg(test)]
mod tests {
    use std::ops::Deref as _;

    // Keep the built-in `#[test]` in scope because the glob imports GPUI's macro too.
    use core::prelude::v1::test;
    use sitka_gpui::*;

    use super::*;

    struct ScriptRoot {
        view: Entity<ScriptView>,
    }

    impl Render for ScriptRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.view.clone().into_any_element()
        }
    }

    /// The background task needs only the data copied on the main thread, so
    /// we can test it without setting up an app.
    #[test]
    fn the_summary_names_the_session_extremes() {
        let value = summarise(vec![
            ("AAPL.US".into(), 1.5),
            ("MSFT.US".into(), -2.25),
            ("NVDA.US".into(), 0.75),
        ]);

        let field = |name: &str| {
            value
                .get(name)
                .and_then(HostValue::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        assert_eq!(field("leader"), "AAPL.US");
        assert_eq!(field("leader_percent"), "+1.50%");
        assert_eq!(field("laggard"), "MSFT.US");
        assert_eq!(field("laggard_percent"), "-2.25%");
        assert_eq!(field("average_percent"), "+0.00%");
    }

    /// Checks the empty board case to guard against division by zero.
    #[test]
    fn the_summary_of_an_empty_board_is_still_a_record() {
        let value = summarise(Vec::new());
        assert_eq!(
            value.get("average_percent").and_then(HostValue::as_str),
            Some("+0.00%")
        );
    }

    /// Only the market needs a host module. Theme tokens come from the live
    /// call context. Validation catches mismatches between `MARKET_TYPES` and
    /// the registered function names.
    #[sitka_gpui::test]
    fn story_host_registry_only_grants_market(cx: &mut TestAppContext) {
        let market = cx.new(|_| Market::open());
        let module = market_module(&market);

        assert_eq!(module.name(), "market");
        assert_eq!(
            module.function_names(),
            vec!["quotes", "summary", "ticks", "watch", "watch_all"]
        );
        // The script awaits only the summary. Its generated declaration must
        // return a promise.
        assert!(
            module.is_async("summary"),
            "main.js awaits summary(), and the generated binding differs by this"
        );
        for synchronous in ["quotes", "ticks", "watch", "watch_all"] {
            assert!(!module.is_async(synchronous), "{synchronous}");
        }
        module
            .validate()
            .expect("the declared types match the registered functions");
    }

    /// Checks the path from the market entity through the host module to
    /// `ticks()`. A refresh reruns the script, but a repaint alone must not.
    #[sitka_gpui::test]
    fn a_quote_tick_re_runs_the_script_and_a_repaint_does_not(cx: &mut TestAppContext) {
        // The first render already reads `cx.theme()`.
        cx.update(sitka_gpui::init);
        let window = cx.add_window(|window, cx| ShellStory::new(window, cx));
        let story = cx.update(|cx| window.entity(cx)).expect("the story");
        let mut context = VisualTestContext::from_window(*window.deref(), cx);

        let (runtime, script) = story.read_with(&mut context, |story, _| {
            assert!(
                story.script_error.is_none(),
                "the story's script did not load: {:?}",
                story.script_error
            );
            (story.runtime.clone(), story.script.clone())
        });
        let runtime = runtime.expect("a runtime");
        let script = script.expect("a script view");

        draw(&mut context, &script);
        assert!(
            description(&mut context, &script).contains("tick 0"),
            "the script should be painting the tick count"
        );

        let baseline = runtime.read_metrics().script_renders();

        // A quote tick invalidates the description.
        tick(&mut context, &story, Feed::Quotes(50));
        draw(&mut context, &script);
        assert_eq!(
            runtime.read_metrics().script_renders(),
            baseline + 1,
            "a quote tick must re-run the script"
        );
        assert!(description(&mut context, &script).contains("tick 1"));

        // Repaints leave the script's inputs unchanged.
        for _ in 0..8 {
            tick(&mut context, &story, Feed::Repaint(16));
            draw(&mut context, &script);
        }
        assert_eq!(
            runtime.read_metrics().script_renders(),
            baseline + 1,
            "eight repaints must not enter the VM"
        );
        assert!(
            description(&mut context, &script).contains("tick 1"),
            "and the description must be the one already published"
        );
    }

    /// Checks whether price changes usually preserve the structure of the
    /// board's ten six-cell rows. A high repeat rate is a prerequisite for
    /// the template cache discussed in §20.7 of `docs/gpui-shell.md`.
    ///
    /// The threshold allows some variation. A change to a watch flag, for
    /// example, can change the structure rather than just the values.
    #[sitka_gpui::test]
    fn a_quote_feed_mostly_repeats_the_panel_s_shape(cx: &mut TestAppContext) {
        cx.update(sitka_gpui::init);
        let window = cx.add_window(|window, cx| ShellStory::new(window, cx));
        let story = cx.update(|cx| window.entity(cx)).expect("the story");
        let mut context = VisualTestContext::from_window(*window.deref(), cx);

        let (runtime, script) = story.read_with(&mut context, |story, _| {
            (
                story.runtime.clone().expect("a runtime"),
                story.script.clone().expect("a script view"),
            )
        });

        draw(&mut context, &script);
        let baseline = runtime.read_metrics();

        for _ in 0..40 {
            tick(&mut context, &story, Feed::Quotes(50));
            draw(&mut context, &script);
        }

        let reading = runtime.read_metrics().since(&baseline);
        let compared = reading.structure_repeats() + reading.structure_changes();
        println!(
            "\n[F] shape repeats on the story's own board — {} of {compared} rebuilds ({:.0}%)",
            reading.structure_repeats(),
            reading.structure_repeat_rate().unwrap_or_default() * 100.0,
        );

        assert!(compared >= 30, "the feed should have rebuilt the panel");
        assert!(
            reading.structure_repeat_rate().unwrap_or_default() > 0.8,
            "a moving price is a value, not a structure: {} of {compared} rebuilds repeated",
            reading.structure_repeats(),
        );
    }

    /// Checks that each panel can pause independently. Rust freezes a copy,
    /// while the script stops receiving invalidations from the market.
    #[sitka_gpui::test]
    fn each_half_pauses_on_its_own(cx: &mut TestAppContext) {
        cx.update(sitka_gpui::init);
        let window = cx.add_window(|window, cx| ShellStory::new(window, cx));
        let story = cx.update(|cx| window.entity(cx)).expect("the story");
        let mut context = VisualTestContext::from_window(*window.deref(), cx);

        let (runtime, script) = story.read_with(&mut context, |story, _| {
            (
                story.runtime.clone().expect("a runtime"),
                story.script.clone().expect("a script view"),
            )
        });
        draw(&mut context, &script);

        // While the script is paused, the feed runs without entering the VM.
        story.update(&mut context, |story, cx| story.toggle_script(cx));
        let baseline = runtime.read_metrics().script_renders();
        for _ in 0..8 {
            tick(&mut context, &story, Feed::Quotes(50));
            draw(&mut context, &script);
        }
        assert_eq!(
            runtime.read_metrics().script_renders(),
            baseline,
            "a paused script half must not run"
        );
        assert!(description(&mut context, &script).contains("tick 0"));

        // The Rust panel still reads the live board.
        story.read_with(&mut context, |story, cx| {
            assert!(story.frozen.is_none());
            assert_eq!(story.market.read(cx).ticks, 8);
        });

        // Resuming must catch up before the next tick.
        story.update(&mut context, |story, cx| story.toggle_script(cx));
        draw(&mut context, &script);
        assert!(
            description(&mut context, &script).contains("tick 8"),
            "resuming must refresh rather than wait for the feed"
        );

        // The paused Rust panel keeps its copy while the feed updates the market.
        story.update(&mut context, |story, cx| story.toggle_rust(cx));
        let frozen_at = story
            .read_with(&mut context, |story, _| story.frozen.clone())
            .expect("a frozen copy")
            .ticks;
        for _ in 0..4 {
            tick(&mut context, &story, Feed::Quotes(50));
        }
        story.read_with(&mut context, |story, cx| {
            assert_eq!(
                story.frozen.as_ref().expect("still frozen").ticks,
                frozen_at,
                "the copy must not follow the feed"
            );
            assert_eq!(story.market.read(cx).ticks, frozen_at + 4);
        });
    }

    /// Checks that two runs produce the same sequence of prices.
    #[sitka_gpui::test]
    fn the_feed_is_deterministic(_: &mut TestAppContext) {
        let mut first = Market::open();
        let mut second = Market::open();
        for _ in 0..64 {
            first.tick();
            second.tick();
        }

        let prices = |market: &Market| {
            market
                .quotes
                .iter()
                .map(|quote| format!("{:.4}", quote.last))
                .collect::<Vec<_>>()
        };
        assert_eq!(prices(&first), prices(&second));
        assert!(
            prices(&first) != prices(&Market::open()),
            "sixty-four ticks should have moved something"
        );
    }

    /// Keeps the motion demo separate from the quote list. Native motion
    /// requires numeric pixel targets for animated lengths.
    #[test]
    fn quote_and_motion_scripts_keep_their_contracts_separate() {
        let quote_source = std::fs::read_to_string(script_directory().join(ENTRY))
            .expect("the checked-in shell story script");
        let quote_ui_source = std::fs::read_to_string(script_directory().join("ui.js"))
            .expect("the checked-in shell story presentation helpers");
        let motion_source = std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("js/motion/main.js"),
        )
        .expect("the checked-in motion story script");

        for forbidden in ["motionLab", "motion-transition", ".transition(", ".spring("] {
            assert!(
                !quote_source.contains(forbidden),
                "the performance quote script must not contain `{forbidden}`"
            );
        }

        for required in [
            "motion-transition",
            "motion-spring",
            "motion-trigger",
            "motion-policy-segment",
            "Run motion",
            "AAPL",
            "$228.26",
            "+1.84%",
            "Live",
            "✓",
            ".selected(active)",
            ".transition(\"left\"",
            ".transition(\"opacity\"",
            ".spring(\"left\"",
            ".spring(\"opacity\"",
        ] {
            assert!(
                motion_source.contains(required),
                "the independent motion script must demonstrate `{required}`"
            );
        }

        for rem_target in [
            ".left(active ? \"",
            ".w(active ? \"",
            ".top(active ? \"",
            ".left(\"",
            ".w(\"",
            ".top(\"",
        ] {
            assert!(
                !motion_source.contains(rem_target),
                "motion target `{rem_target}` must be numeric pixels"
            );
        }
        assert!(
            !motion_source.contains("rem"),
            "the motion script must not reintroduce relative-length targets"
        );
        for forbidden in ["const colors = cx.theme()", "palette()", "refreshPalette"] {
            assert!(
                !motion_source.contains(forbidden),
                "the motion example must read theme values directly through cx.theme(); found `{forbidden}`"
            );
        }
        assert!(
            motion_source.contains("cx.theme().colors.foreground"),
            "the motion example must demonstrate explicit nested theme-token access"
        );
        for source in [&quote_source, &quote_ui_source] {
            for forbidden in ["palette()", "refreshPalette", "const colors = cx.theme()"] {
                assert!(
                    !source.contains(forbidden),
                    "the quote example must not cache or alias its theme; found `{forbidden}`"
                );
            }
        }
        assert!(
            quote_ui_source.contains("cx.theme().colors.foreground"),
            "the quote helpers must read semantic colors from the current context"
        );
        assert!(
            motion_source.contains(".left(active ? REST_LEFT + TRAVEL : REST_LEFT)"),
            "the motion card must travel between the two stations the track marks"
        );
        assert!(
            motion_source.contains(".overflow_hidden()"),
            "the stage must clip: its children are absolute, and the panel's width is not ours"
        );
        for forbidden in ["colors.primary", "colors.primary_foreground"] {
            assert!(
                !motion_source.contains(forbidden),
                "the motion demo must use quiet semantic surfaces, not `{forbidden}`"
            );
        }
        assert!(
            !motion_source.contains(".disabled(active)"),
            "the selected motion policy must remain focusable and clickable"
        );
    }

    /// Checks that a pointer event changes the motion target in its own view.
    /// GPUI then animates the card without re-entering QuickJS.
    #[sitka_gpui::test]
    fn standalone_motion_view_retargets_native_frames(cx: &mut TestAppContext) {
        cx.update(sitka_gpui::init);
        let window = cx.add_window(|window, cx| ShellStory::new(window, cx));
        let story = cx.update(|cx| window.entity(cx)).expect("the story");

        let (runtime, motion) = cx.update(|cx| {
            let story = story.read(cx);
            assert!(
                story.motion_error.is_none(),
                "the independent motion script did not load: {:?}",
                story.motion_error
            );
            assert!(story.script.is_some(), "the separate quote view");
            (
                story.runtime.clone().expect("a runtime"),
                story.motion.clone().expect("the independent motion view"),
            )
        });

        // Mount the view as a window root to test GPUI mouse dispatch.
        // `VisualTestContext::draw` can capture a snapshot but doesn't install
        // mouse hitboxes.
        let motion_root = motion.clone();
        let (_, context) = cx.add_window_view(move |_, _| ScriptRoot { view: motion_root });
        context.update(|window, cx| window.draw(cx).clear(cx));

        assert!(description(context, &motion).contains("Native motion"));
        assert!(description(context, &motion).contains("AAPL"));
        assert!(description(context, &motion).contains("$228.26"));
        assert!(description(context, &motion).contains("Live"));

        let baseline = runtime.read_metrics().script_renders();
        // Click the 36 px Run motion button after the policy selector through
        // GPUI hit testing, without calling the handler directly.
        context.simulate_click(point(px(270.), px(64.)), Modifiers::default());
        context.update(|window, cx| window.draw(cx).clear(cx));
        assert!(description(context, &motion).contains("Send back"));
        assert_eq!(
            runtime.read_metrics().script_renders(),
            baseline + 1,
            "a motion retarget rebuilds only the independent motion script"
        );

        let pending = context.update(|window, cx| window.simulate_next_frame(cx));
        assert!(
            pending >= 1,
            "pixel motion targets must schedule native frames"
        );
        assert_eq!(
            runtime.read_metrics().script_renders(),
            baseline + 1,
            "sampling native frames must not re-enter QuickJS"
        );
    }

    /// Selecting a policy must leave the card in place. The selected segment
    /// stays interactive, and only the Run motion button changes the target.
    #[sitka_gpui::test]
    fn selecting_a_motion_policy_does_not_run_the_motion(cx: &mut TestAppContext) {
        cx.update(sitka_gpui::init);
        let window = cx.add_window(|window, cx| ShellStory::new(window, cx));
        let story = cx.update(|cx| window.entity(cx)).expect("the story");
        let (runtime, motion) = cx.update(|cx| {
            let story = story.read(cx);
            (
                story.runtime.clone().expect("a runtime"),
                story.motion.clone().expect("the independent motion view"),
            )
        });

        let motion_root = motion.clone();
        let (_, context) = cx.add_window_view(move |_, _| ScriptRoot { view: motion_root });
        context.update(|window, cx| window.draw(cx).clear(cx));
        assert!(description(context, &motion).contains("Transition ✓"));
        assert!(description(context, &motion).contains("Run motion"));

        let baseline = runtime.read_metrics().script_renders();
        context.simulate_click(point(px(145.), px(64.)), Modifiers::default());
        context.update(|window, cx| window.draw(cx).clear(cx));

        assert!(description(context, &motion).contains("Spring ✓"));
        assert!(description(context, &motion).contains("Run motion"));
        assert_eq!(runtime.read_metrics().script_renders(), baseline + 1);
        assert_eq!(
            context.update(|window, cx| window.simulate_next_frame(cx)),
            0,
            "selecting a policy must not retarget the card"
        );
    }

    fn tick(context: &mut VisualTestContext, story: &Entity<ShellStory>, feed: Feed) {
        story.update(context, |story, cx| {
            story.feed = feed;
            story.tick(cx);
        });
    }

    fn draw(context: &mut VisualTestContext, script: &Entity<ScriptView>) {
        let script = script.clone();
        context.draw(
            sitka_gpui::Point::default(),
            sitka_gpui::size(sitka_gpui::px(520.), sitka_gpui::px(420.)),
            move |_, _| script.into_any_element(),
        );
    }

    /// Reads the published description without entering the VM.
    fn description(context: &mut VisualTestContext, script: &Entity<ScriptView>) -> String {
        context.update(|_, cx| {
            script
                .read(cx)
                .snapshot()
                .map(gpui_shell::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    }
}
