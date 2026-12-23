# Context Management

[Overview](#overview) · [Quick Start](#quick-start) · [Common Operations](#common-operations) · [Context Hierarchy](#context-hierarchy) · [cx.listener](#binding-callbacks-with-cxlistener) · [subscribe_in](#window-access-with-subscribe_in) · [observe_window_activation](#observe_window_activation) · [observe_global](#observe_global) · [defer / defer_in](#defer-and-defer_in) · [Naming Convention](#context-naming-convention)

## Overview

| Context | Use it for |
| --- | --- |
| `App` | Global app state and entity creation |
| `Window` | Window operations, painting, and layout |
| `Context<T>` | Operations on the current entity of type `T` |
| `AsyncApp` | Foreground async tasks |
| `AsyncWindowContext` | Async tasks that need the window |

## Quick Start

### Component State with `Context<T>`

```rust
impl MyComponent {
    fn update_state(&mut self, cx: &mut Context<Self>) {
        self.value = 42;
        cx.notify(); // Trigger re-render

        cx.spawn(async move |_this, cx| {
            // Async work
        }).detach();

        let entity = cx.entity();
    }
}
```

### Global State with `App`

```rust
fn main() {
    sitka_gpui::application().run(|cx: &mut App| {
        sitka_gpui::init(cx);

        let entity = cx.new(|cx| MyState::default());

        // open_window wraps the view in a Root.
        sitka_gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| MyView))
            .expect("failed to open window");
    });
}
```

### `Window`

```rust
impl Render for MyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_active = window.is_window_active();
        let bounds = window.bounds();

        div().child("Content")
    }
}
```

### `AsyncApp`

In this example, `cx` is an `App` and `entity` is a `WeakEntity`. `cx.spawn` passes an `AsyncApp` to the task:

```rust
cx.spawn(async move |cx: &mut AsyncApp| {
    let data = fetch_data().await;

    entity.update(cx, |state, inner_cx| {
        state.data = data;
        inner_cx.notify();
    }).ok();
}).detach();
```

## Common Operations

### Entity Operations

```rust
let entity = cx.new(|cx| MyState::default());

entity.update(cx, |state, cx| {
    state.value = 42;
    cx.notify();
});

let value = entity.read(cx).value;
```

### Notifications and Events

```rust
// Trigger re-render
cx.notify();

cx.emit(MyEvent::Updated);

cx.observe(&entity, |this, observed, cx| {
    // React to changes
}).detach();

cx.subscribe(&entity, |this, source, event, cx| {
    // Handle event
}).detach();
```

### Window Operations

```rust
let active = window.is_window_active();
let bounds = window.bounds();
let scale = window.scale_factor();

window.remove_window();
```

### Async Operations

```rust
cx.spawn(async move |cx| {
    // Async work with entity access
}).detach();

cx.background_spawn(async move {
    // Heavy computation
}).detach();
```

## Context Hierarchy

```
App (Global)
  └─ Window (Per-window)
       └─ Context<T> (Per-component)
            └─ AsyncApp (In async tasks)
                 └─ AsyncWindowContext (Async + Window)
```

## Binding Callbacks with `cx.listener`

Use `cx.listener` for `on_click`, `on_action`, and other element event handlers. It gives the handler mutable access to the current entity:

```rust
impl Render for MyView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .on_action(cx.listener(Self::on_save))
            .child(
                Button::new("btn")
                    .on_click(cx.listener(|this, _event, _window, cx| {
                        this.count += 1;
                        cx.notify();
                    }))
            )
    }
}

impl MyView {
    fn on_save(&mut self, _: &Save, _window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
    }
}
```

`cx.listener(Self::method)` has the same effect as a closure that calls `self.method(...)`.

## Window Access with `subscribe_in`

Use `subscribe_in` instead of `subscribe` when the callback needs `&mut Window`:

```rust
let _subscription = cx.subscribe_in(&input, window, |this, state, event, window, cx| {
    match event {
        InputEvent::Change => {
            let val = state.read(cx).value();
            this.on_input_change(val, window, cx);
        }
        _ => {}
    }
});
// Keep _subscription in the component until it unmounts.
```

`subscribe(&entity, |this, source, event, cx| ...)` passes no window. With `subscribe_in`, pass `window` after `&entity`. The callback receives the window just before `cx`.

## observe_window_activation

Run a callback when the window becomes active or inactive:

```rust
let _sub = cx.observe_window_activation(window, |this, window, cx| {
    if window.is_window_active() {
        this.resume(cx);
    } else {
        this.pause(cx);
    }
});
```

## observe_global

Call `observe_global` on the entity's context to redraw the component when the theme changes:

```rust
cx.observe_global::<Theme>(|_this, cx| {
    cx.notify();
}).detach();
```

## defer and defer_in

Use `defer` to run code after the current update. Use `defer_in` if you also need the window and the current entity:

```rust
cx.defer(|cx| {
    // The update has finished. This callback receives no window.
});

cx.defer_in(window, |this, window, cx| {
    // Use `this` directly. Calling `update` on the same entity panics.
    this.some_method(window, cx);
});
```

## Context Naming Convention

Always name the context `cx`, regardless of its type:

```rust
fn new(window: &mut Window, cx: &mut App) {}
impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) {}
}
cx.spawn(async move |this, cx: &mut AsyncApp| {})
```
