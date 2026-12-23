# Focus & Keyboard Navigation

[Overview](#overview) · [Quick Start](#quick-start) · [Focus Events](#focus-events) · [Keyboard Navigation](#keyboard-navigation) · [Common Patterns](#common-patterns) · [Best Practices](#best-practices)

## Overview

Use a `FocusHandle` to move focus to an element and check whether it has focus. Register `on_focus` and `on_blur` callbacks to respond to changes. Tab moves to the next tab stop and Shift-Tab moves to the previous one.

## Quick Start

### Creating Focus Handles

```rust
struct FocusableComponent {
    focus_handle: FocusHandle,
}

impl FocusableComponent {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
        }
    }
}
```

### Making Elements Focusable

```rust
impl Render for FocusableComponent {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_enter))
            .child("Focusable content")
    }
}

impl FocusableComponent {
    fn on_enter(&mut self, _: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        // Handle Enter key when focused
        cx.notify();
    }
}
```

### Focus Management

```rust
impl MyComponent {
    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    fn blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.blur(cx);
    }
}
```

## Focus Events

Register the callbacks once when you create the component. In `render`, use `is_focused` to choose the background:

```rust
impl Render for MyInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_focused = self.focus_handle.is_focused(window);

        div()
            .track_focus(&self.focus_handle)
            .when(is_focused, |el| {
                el.bg(cx.theme().accent)
            })
            .child(self.render_content())
    }
}

impl MyInput {
    fn watch_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_focus(&self.focus_handle, window, Self::on_focus).detach();
        cx.on_blur(&self.focus_handle, window, Self::on_blur).detach();
    }

    fn on_focus(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn on_blur(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
    }
}
```

## Keyboard Navigation

### Tab Order

`cx.focus_handle()` sets `tab_stop` to `false` by default. To make the element
a tab stop, call `.tab_stop(true)` on the handle before passing it to
`track_focus`. Calling `.tab_index()` or `.tab_stop()` on the element doesn't
change a handle you supply.

```rust
// In the owning entity's constructor:
let focus1 = cx.focus_handle().tab_stop(true);          // Tab order: 1
let focus2 = cx.focus_handle().tab_stop(true);          // Tab order: 2
let hidden = cx.focus_handle();                         // focusable, never a Tab stop

div()
    .child(div().track_focus(&focus1).child("first"))
    .child(div().track_focus(&focus2).child("second"))
    .child(div().track_focus(&hidden).child("container"))
```

Each frame, GPUI rebuilds the tab order from the elements it paints with
tracked handles. It uses tree order unless `tab_index` changes the order
within a `tab_group`.

A stateless component can keep its focus handle in keyed state across renders,
as `Button` does. To keep the tab order stable and make the handle a tab stop,
use `window.use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true))`
in `render`.

A row with `track_focus` and `on_click` needs no extra key bindings. When the
user presses and releases Enter or Space without modifiers while the row has
focus, `on_click` receives `ClickEvent::Keyboard` on release.

### Focus Within Containers

```rust
impl Container {
    fn focus_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(first) = self.children.first() {
            first.update(cx, |child, cx| {
                child.focus_handle.focus(window, cx);
            });
        }
    }

    fn focus_next(&mut self, cx: &mut Context<Self>) {
        // Custom focus navigation logic
    }
}
```

## Common Patterns

### Focus on Mount

```rust
impl MyDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();

        focus_handle.focus(window, cx);

        Self { focus_handle }
    }
}
```

### Keep Focus in a Modal

```rust
impl Modal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" {
                    this.focus_next_in_modal(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.render_content())
    }
}
```

### Conditional Focus

Use keyed state to focus the search field when search becomes active, rather than on every render:

```rust
impl Searchable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.search_active {
            window.use_keyed_state("search-focus", cx, |window, cx| {
                self.focus_handle.focus(window, cx);
            });
        }
        div()
            .track_focus(&self.focus_handle)
            .child(self.search_input())
    }
}
```

## Best Practices

### Track Focus on Interactive Elements

```rust
input()
    .track_focus(&self.focus_handle)
    .on_action(cx.listener(Self::on_enter))
```

### Show Keyboard Focus

Use the Kit's focus ring so custom controls match `Button` and `Input`:

```rust
use sitka_gpui::component::ThemeStyled as _;

let is_focused = self.focus_handle.is_focused(window);

div()
    .track_focus(&self.focus_handle)
    .when(is_focused, |el| el.focus_ring_style(window, cx))
```

The ring extends 3 px beyond the element. An ancestor with `overflow_hidden()`
can clip it, so leave enough room or draw the ring inside the element.

### Don't Omit `track_focus`

```rust
// Without track_focus, the div has no focus handle for keyboard navigation.
div()
    .on_action(cx.listener(Self::on_enter))
```

