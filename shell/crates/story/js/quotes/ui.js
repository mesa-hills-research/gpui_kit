// Presentation for the JavaScript quote board. The gpui-base Button handles
// hit testing, focus, and hover without imposing a visual style. Read colors
// and radii from `cx.theme()` during each render to follow theme changes.

import { div } from "sitka-gpui";
import { h_flex, v_flex, Button } from "gpui-base";
/** @import { AbsoluteLength, ClickEvent, Context } from "sitka-gpui" */
/** @import { Quote } from "market" */

/// Match the rem values in `shell_story.rs` so the panels stay aligned as the
/// window's text size changes. Keep borders and the divider one pixel wide.
/** @type {Record<"xxs" | "xs" | "sm" | "md" | "lg" | "xl", AbsoluteLength>} */
export const SPACE = {
  xxs: "0.125rem",
  xs: "0.25rem",
  sm: "0.5rem",
  md: "0.75rem",
  lg: "1rem",
  xl: "1.5rem",
};

/** @type {Record<"symbol" | "price" | "percent" | "volume", AbsoluteLength>} */
export const COLUMN = {
  symbol: "4.875rem",
  price: "4.25rem",
  percent: "4.125rem",
  volume: "5.125rem",
};

/** @type {Record<"padding" | "gap" | "inset" | "marker" | "halfMarker", AbsoluteLength>} */
export const ROW = {
  padding: "0.125rem",
  gap: "0.125rem",
  inset: "0.5rem",
  marker: "0.375rem",
  /// A rem string can't be divided by two.
  halfMarker: "0.1875rem",
};

/** @type {{ title: AbsoluteLength, body: AbsoluteLength, lineHeight: number }} */
export const TYPE = { title: "0.8125rem", body: "0.6875rem", lineHeight: 1.4 };

/// Losses use `destructive` and flat prices use `foreground`. The theme has
/// no matching gain token. Choose a green for each appearance instead of
/// using `accent`, a hover background that's nearly white in light mode.
/** @param {Context} cx */
const gain = (cx) => (cx.theme().is_dark ? "#4ade80" : "#16a34a");

/** @param {number} direction @param {Context} cx */
export const directionColor = (direction, cx) => {
  if (direction > 0) return gain(cx);
  if (direction < 0) return cx.theme().colors.destructive;
  return cx.theme().colors.foreground;
};

// Text styles

/** @param {string} value @param {Context} cx */
export const title = (value, cx) =>
  div()
    .text_size(TYPE.title)
    .line_height(1.3)
    .font_semibold()
    .text_color(cx.theme().colors.foreground)
    .child(value);

/** @param {string} value @param {Context} cx */
export const label = (value, cx) =>
  div()
    .text_size(TYPE.body)
    .line_height(TYPE.lineHeight)
    .text_color(cx.theme().colors.foreground)
    .child(value);

/** @param {string} value @param {Context} cx */
export const muted = (value, cx) =>
  div()
    .text_size(TYPE.body)
    .line_height(TYPE.lineHeight)
    .text_color(cx.theme().colors.muted_foreground)
    .child(value);

// Panel layout

/// The surrounding Rust section draws the card, so the panel needs no frame.
export const surface = () => v_flex().w_full().gap(SPACE.md);

// Keep the divider one pixel high at any zoom.
/** @param {Context} cx */
export const rule = (cx) => div().w_full().h(1).flex_none().bg(cx.theme().colors.border);

// Quote board

/** @param {AbsoluteLength} width @param {{ right?: boolean }} [options] */
export const cell = (width, options = {}) => {
  const box = div().w(width).flex_none();
  return options.right ? box.text_right() : box;
};

/// Reserve space for the watch marker in the header so each caption lines
/// up with the values below it.
/** @param {Context} cx */
export const header = (cx) =>
  h_flex()
    .w_full()
    .items_center()
    .gap(ROW.inset)
    .px(ROW.inset)
    .pb(SPACE.xs)
    .border_b(1)
    .border_color(cx.theme().colors.border)
    .child(cell(COLUMN.symbol).child(muted("Symbol", cx)))
    .child(div().flex_1())
    .child(cell(COLUMN.price, { right: true }).child(muted("Last", cx)))
    .child(cell(COLUMN.percent, { right: true }).child(muted("Change", cx)))
    .child(cell(COLUMN.volume, { right: true }).child(muted("Volume", cx)))
    .child(cell(ROW.marker));

/// Use the symbol as the button ID so each instrument keeps its identity
/// when the rows change order.
/**
 * @param {Quote} quote
 * @param {(event: ClickEvent, cx: Context) => void} onClick
 * @param {Context} cx
 */
export const quoteRow = (quote, onClick, cx) =>
  Button.new(`quote-${quote.symbol}`)
    .accessibility_label(`Watch ${quote.name}`)
    .flex()
    .w_full()
    .items_center()
    .gap(ROW.inset)
    .px(ROW.inset)
    .py(ROW.padding)
    .rounded(cx.theme().radius.md)
    .hover((style) => style.bg(cx.theme().colors.muted))
    .on_click(onClick)
    .child(cell(COLUMN.symbol).child(label(quote.symbol, cx).font_medium()))
    .child(div().flex_1().child(muted(quote.name, cx)))
    .child(
      cell(COLUMN.price, { right: true }).child(
        label(quote.last, cx).text_color(directionColor(quote.direction, cx)),
      ),
    )
    .child(
      cell(COLUMN.percent, { right: true }).child(
        label(quote.percent, cx).text_color(directionColor(quote.direction, cx)),
      ),
    )
    .child(cell(COLUMN.volume, { right: true }).child(muted(quote.volume, cx)))
    .child(watchMarker(quote.watched, cx));

/** @param {boolean} watched @param {Context} cx */
export const watchMarker = (watched, cx) =>
  div()
    .w(ROW.marker)
    .h(ROW.marker)
    .flex_none()
    .rounded(ROW.halfMarker)
    .when(watched, (el) => el.bg(cx.theme().colors.primary));

/// Draws an outlined action button.
/**
 * @param {string} id
 * @param {string} caption
 * @param {(event: ClickEvent, cx: Context) => void} onClick
 * @param {Context} cx
 * @param {{ disabled?: boolean }} [options]
 */
export const action = (id, caption, onClick, cx, options = {}) => {
  const { disabled = false } = options;

  return Button.new(id)
    .disabled(disabled)
    .flex()
    .items_center()
    .justify_center()
    .h("1.25rem")
    .px(SPACE.sm)
    .rounded(cx.theme().radius.md)
    .border(1)
    .border_color(cx.theme().colors.border)
    .bg(cx.theme().colors.background)
    .when(disabled, (el) => el.opacity(0.5))
    .when(!disabled, (el) =>
      el.hover((style) => style.bg(cx.theme().colors.muted)).on_click(onClick),
    )
    .child(
      div()
        .text_size(TYPE.body)
        .line_height(1)
        .text_color(cx.theme().colors.foreground)
        .child(caption),
    );
};
