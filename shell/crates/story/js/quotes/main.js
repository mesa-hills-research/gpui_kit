// The JavaScript panel of the Shell story. Run it from the repository root:
//
//   cargo run --manifest-path shell/Cargo.toml -p gpui-shell-story
//
// The story reads this file on startup and when you press Reload script.
// Edit the panel without rebuilding Rust.
//
// Rust owns the board in an Entity<Market>. The story registers the market
// module before starting the runtime. Each quote tick rebuilds ten rows of
// six cells, 20 times a second by default. The counters below the panels
// compare the cost of a rebuild with the cost of redrawing the same data.

import { View } from "sitka-gpui";
import { h_flex, v_flex } from "gpui-base";
import {
  quotes as readQuotes,
  summary as readSummary,
  ticks as readTicks,
  watch,
  watch_all,
} from "market";
/** @import { Quote } from "market" */
import {
  ROW,
  SPACE,
  action,
  header,
  label,
  muted,
  quoteRow,
  rule,
  surface,
  title,
} from "./ui.js";

export default class QuoteBoard extends View {
  render(cx) {
    const quotes = readQuotes();
    const watched = quotes.filter((quote) => quote.watched).length;

    // Repaint only reuses the last description, so the displayed tick count
    // stays put even as GPUI draws more frames.
    const ticks = readTicks();

    return surface()
      .child(this.heading(quotes.length, watched, ticks, cx))
      .child(header(cx))
      .child(this.rows(quotes, cx))
      .child(rule(cx))
      .child(this.actions(quotes.length, watched, cx));
  }

  /**
   * @param {number} total
   * @param {number} watched
   * @param {number} ticks
   * @param {import("sitka-gpui").Context} cx
   */
  heading(total, watched, ticks, cx) {
    return h_flex()
      .w_full()
      .items_start()
      .justify_between()
      .gap(ROW.inset)
      .child(
        v_flex()
          .gap(SPACE.xxs)
          .child(title("Live quotes", cx))
          .child(muted("Drawn by main.js · prices imported from \"market\"", cx)),
      )
      .child(
        v_flex()
          .items_end()
          .gap(SPACE.xxs)
          .child(label(`${watched} / ${total} watched`, cx))
          .child(muted(`tick ${ticks}`, cx)),
      );
  }

  /**
   * @param {Quote[]} quotes
   * @param {import("sitka-gpui").Context} cx
   */
  rows(quotes, cx) {
    if (quotes.length === 0) {
      return muted("The Rust panel is holding no quotes.", cx);
    }

    return v_flex()
      .w_full()
      .gap(ROW.gap)
      .children(
        // Rust notifies observers of the change. Both panels update without
        // an extra `cx.notify()` here.
        quotes.map((quote) => quoteRow(quote, () => watch(quote.symbol), cx)),
      );
  }

  /**
   * @param {number} total
   * @param {number} watched
   * @param {import("sitka-gpui").Context} cx
   */
  actions(total, watched, cx) {
    return h_flex()
      .w_full()
      .items_center()
      .justify_between()
      .gap(ROW.inset)
      // Show the summary or its loading state here. Otherwise, mention
      // only an empty watchlist because the heading already shows the count.
      .child(muted(this.summaryLine(watched), cx))
      .child(
        h_flex()
          .gap(SPACE.xs)
          .child(
            action("summary", "Summary", (_event, cx) => this.loadSummary(cx), cx, {
              disabled: this.loading === true,
            }),
          )
          .child(
            action("watch-all", "Watch all", () => watch_all(true), cx, {
              disabled: watched === total,
            }),
          )
          .child(
            action("watch-none", "Clear", () => watch_all(false), cx, {
              disabled: watched === 0,
            }),
          ),
      );
  }

  /**
   * @param {number} watched
   * @returns {string}
   */
  summaryLine(watched) {
    if (this.loading) return "Reading the session…";
    if (this.summary) {
      const { leader, leader_percent, laggard, laggard_percent, average_percent } = this.summary;
      return `${leader} ${leader_percent} · ${laggard} ${laggard_percent} · avg ${average_percent}`;
    }
    return watched === 0 ? "Nothing on the watchlist" : "";
  }

  /**
   * Requests the summary without blocking the feed. Rust registers
   * `summary` with `async_function` so the work runs off the main thread
   * and JavaScript gets a promise.
   *
   * @param {import("sitka-gpui").Context} cx
   */
  loadSummary(cx) {
    this.loading = true;
    this.summary = null;
    cx.notify();

    cx.spawn(async (cx) => {
      try {
        this.summary = await readSummary();
      } catch (error) {
        this.summary = null;
        console.error(`summary failed: ${error.message}`);
      }
      this.loading = false;
      cx.notify();
    });
  }
}
