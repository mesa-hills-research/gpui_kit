# Layout & Styling

[Overview](#overview) · [Quick Start](#quick-start) · [Common Patterns](#common-patterns) · [Styling Methods](#styling-methods) · [h_flex / v_flex](#h_flex--v_flex-helpers) · [Tailwind Shorthands](#tailwind-style-shorthand) · [Overflow & Scroll](#overflow-and-scroll) · [Absolute Positioning](#absolute-positioning) · [Stacking Order](#stacking-order) · [Theme Integration](#theme-integration) · [Conditional Styling](#conditional-styling) · [Text Styling](#text-styling)

## Overview

GPUI's `Styled` trait lets you chain CSS-like methods for flexbox layout, colors, borders, and shadows. Use `px()`, `rems()`, and `relative()` to specify sizes. Rust checks the types at compile time.

## Quick Start

### Basic Styling

```rust
use sitka_gpui::*;

div()
    .w(px(200.))
    .h(px(100.))
    .bg(rgb(0x2196F3))
    .text_color(rgb(0xFFFFFF))
    .rounded(px(8.))
    .p(px(16.))
    .child("Styled content")
```

### Flexbox Layout

```rust
div()
    .flex()
    .flex_row()  // or flex_col() for column
    .gap(px(8.))
    .items_center()
    .justify_between()
    .children([
        div().child("Item 1"),
        div().child("Item 2"),
        div().child("Item 3"),
    ])
```

### Size Units

```rust
div()
    .w(px(200.))           // Pixels
    .h(rems(10.))          // Relative to font size
    .w(relative(0.5))      // 50% of parent
    .min_w(px(100.))
    .max_w(px(400.))
```

## Common Patterns

### Centered Content

```rust
div()
    .flex()
    .items_center()
    .justify_center()
    .size_full()
    .child("Centered")
```

### Card Layout

```rust
div()
    .w(px(300.))
    .bg(cx.theme().background)
    .rounded(px(8.))
    .shadow_md()
    .p(px(16.))
    .gap(px(12.))
    .flex()
    .flex_col()
    .child(heading())
    .child(content())
```

### Responsive Spacing

```rust
div()
    .p(px(16.))           // Padding all sides
    .px(px(20.))          // Horizontal padding
    .py(px(12.))          // Vertical padding
    .pt(px(8.))           // Top padding
    .gap(px(8.))          // Gap between children
```

## Styling Methods

### Dimensions

```rust
.w(px(200.))              // Width
.h(px(100.))              // Height
.size(px(200.))           // Width and height
.min_w(px(100.))          // Min width
.max_w(px(400.))          // Max width
```

### Colors

```rust
.bg(rgb(0x2196F3))        // Background
.text_color(rgb(0xFFFFFF))
.border_color(rgb(0x000000))
```

### Borders

```rust
.border(px(1.))           // Border width
.rounded(px(8.))          // Border radius
.rounded_t(px(8.))        // Top corners
.border_color(rgb(0x000000))
```

### Spacing

```rust
.p(px(16.))               // Padding
.m(px(8.))                // Margin
.gap(px(8.))              // Gap between flex children
```

### Flexbox

```rust
.flex()                   // Enable flexbox
.flex_row()               // Row direction
.flex_col()               // Column direction
.items_center()           // Align items center
.justify_between()        // Space between items
.flex_grow_1()              // Grow to fill space
```

## h_flex / v_flex Helpers

Prefer `h_flex()` and `v_flex()` to `div().flex()` for standard layouts in `sitka_gpui::component`. `h_flex()` centers children vertically in a row. `v_flex()` arranges them in a column:

```rust
use sitka_gpui::component::{h_flex, v_flex};

// h_flex() = div().flex().flex_row().items_center()
h_flex()
    .gap_2()
    .child(icon)
    .child(label)

// v_flex() = div().flex().flex_col()
v_flex()
    .gap_4()
    .p_4()
    .child(input1)
    .child(input2)
    .child(submit_btn)
```

## Tailwind-style Shorthand

Use Tailwind-style shorthands for spacing and sizes. The pixel values below assume a 16 px rem:

```rust
// Spacing (0=0, 1=4px, 2=8px, 3=12px, 4=16px, ...)
.p_2()    // padding: 8px
.px_4()   // padding x: 16px
.py_3()   // padding y: 12px
.m_2()    // margin: 8px
.gap_3()  // gap: 12px

// Size
.size_full()   // width: 100%, height: 100%
.size_4()      // width: 16px, height: 16px
.w_full()      // width: 100%
.h_full()      // height: 100%
.flex_1()      // flex: 1 1 0 (fill remaining space)
.flex_shrink_0() // prevent shrinking
```

## Overflow and Scroll

```rust
use sitka_gpui::component::scroll::ScrollableElement as _;

div().overflow_hidden()                 // clip content
div().overflow_x_hidden()               // Clip horizontally
div().overflow_y_scrollbar()            // Show a vertical scrollbar
div().id("content").overflow_scroll()   // scroll both axes
```

## Absolute Positioning

```rust
div()
    .relative()                 // position: relative (container)
    .child(
        div()
            .absolute()         // position: absolute
            .top_0()
            .right_0()
            .child("badge")
    )

// Inset helpers
div().absolute().inset_0()      // top/right/bottom/left: 0 (fill parent)
div().absolute().top(px(8.)).left(px(8.))
```

## Stacking Order

```rust
div()
    .relative()
    .child(content)
    .child(
        div()
            .absolute()
            .top_0()
            .right_0()
            .child("badge")
    )
```

Control stacking through the parent-child hierarchy, absolute positioning, and the order of siblings. Later siblings usually paint above earlier ones.

Neither `Styled` nor `Div` provides `z_index(...)`. If you find that method in this repository, check that it belongs to the component you're using.

## Theme Integration

```rust
div()
    .bg(cx.theme().background)
    .text_color(cx.theme().foreground)
    .border_color(cx.theme().border)
    .when(is_hovered, |el| {
        el.bg(cx.theme().list_hover)
    })
```

## Conditional Styling

```rust
use sitka_gpui::prelude::FluentBuilder as _;

div()
    .when(is_active, |el| el.bg(cx.theme().primary))
    .when(!is_active, |el| el.opacity(0.5))
    .when_some(optional_color.as_ref(), |el, color| el.bg(*color))
```

## Text Styling

```rust
div()
    .text_sm()          // font-size: small
    .text_base()        // font-size: base
    .text_lg()          // font-size: large
    .font_bold()        // font-weight: bold
    .line_height(relative(1.375)) // tighter line height
    .truncate()         // overflow: ellipsis, single line
    .whitespace_nowrap()
```
