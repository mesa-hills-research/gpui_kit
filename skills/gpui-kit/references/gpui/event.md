# Events & Subscriptions

[Overview](#overview) · [Quick Start](#quick-start) · [Common Patterns](#common-patterns) · [subscribe_in](#window-access-with-subscribe_in) · [observe_window_activation](#observe_window_activation) · [observe_global](#observe_global) · [Subscription Lifetime](#subscription-lifetime) · [Best Practices](#best-practices)

## Overview

Components can emit typed events and subscribe to events from other entities. Use an observer to react to changes in an entity's state. Use global events to coordinate components across the app.

## Quick Start

### Define and Emit Events

```rust
#[derive(Clone)]
enum MyEvent {
    DataUpdated(String),
    ActionTriggered,
}

impl EventEmitter<MyEvent> for MyComponent {}

impl MyComponent {
    fn update_data(&mut self, data: String, cx: &mut Context<Self>) {
        self.data = data.clone();

        cx.emit(MyEvent::DataUpdated(data));
        cx.notify();
    }
}
```

### Subscribe to Events

```rust
impl Listener {
    fn new(source: Entity<MyComponent>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            cx.subscribe(&source, |this, emitter, event: &MyEvent, cx| {
                match event {
                    MyEvent::DataUpdated(data) => {
                        this.handle_update(data.clone(), cx);
                    }
                    MyEvent::ActionTriggered => {
                        this.handle_action(cx);
                    }
                }
            }).detach();

            Self { source }
        })
    }
}
```

### Observe Entity Changes

```rust
impl Observer {
    fn new(target: Entity<Target>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            cx.observe(&target, |this, observed, cx| {
                // Runs when the observed entity calls cx.notify().
                println!("Target changed");
                cx.notify();
            }).detach();

            Self { target }
        })
    }
}
```

## Common Patterns

### Parent-Child Communication

```rust
impl Parent {
    fn notify_children(&mut self, cx: &mut Context<Self>) {
        cx.emit(ParentEvent::Updated);
        cx.notify();
    }
}

impl Child {
    fn new(parent: Entity<Parent>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            cx.subscribe(&parent, |this, parent, event, cx| {
                this.handle_parent_event(event, cx);
            }).detach();

            Self { parent }
        })
    }
}
```

### Broadcast Global Events

```rust
struct EventBus {
    listeners: Vec<WeakEntity<Box<dyn Listener>>>,
}

impl EventBus {
    fn broadcast(&mut self, event: GlobalEvent, cx: &mut Context<Self>) {
        self.listeners.retain(|weak| {
            weak.update(cx, |listener, cx| {
                listener.on_event(&event, cx);
            }).is_ok()
        });
    }
}
```

### Observe State Changes

```rust
cx.observe(&entity, |this, observed, cx| {
    let state = observed.read(cx);
    this.sync_with_state(state, cx);
}).detach();
```

## Window Access with `subscribe_in`

Use `subscribe_in` when the subscription callback needs `&mut Window`:

```rust
struct MyComponent {
    _subscriptions: Vec<Subscription>,
}

impl MyComponent {
    fn new(input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let _subscriptions = vec![
            cx.subscribe_in(input, window, |this, state, event, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => this.on_submit(window, cx),
                    InputEvent::Change => {
                        let val = state.read(cx).value();
                        this.on_change(val, cx);
                    }
                    _ => {}
                }
            }),
        ];
        Self { _subscriptions }
    }
}
```

`cx.subscribe(&entity, |this, source, event, cx| ...)` passes no window. With `cx.subscribe_in`, pass `window` after `&entity`. The callback receives the window just before `cx`.

## observe_window_activation

```rust
let _sub = cx.observe_window_activation(window, |this, window, cx| {
    if window.is_window_active() {
        this.start_polling(cx);
    } else {
        this.stop_polling(cx);
    }
});
```

## observe_global

```rust
cx.observe_global::<Theme>(|_this, cx| {
    cx.notify();
}).detach();
```

## Subscription Lifetime

Dropping a `Subscription` cancels it. To keep it active, detach it or store it in the component:

```rust
// Detach to keep listening until either entity is dropped.
cx.subscribe(&entity, |this, _, event, cx| {
    // ...
}).detach();

// Store the subscription to cancel it when the component unmounts.
struct MyView {
    _subscriptions: Vec<Subscription>,
}
// _subscriptions.push(cx.subscribe(...));
```

## Best Practices

### Detach Permanent Subscriptions

```rust
cx.subscribe(&entity, |this, source, event, cx| {
    // Handle event
}).detach();
```

### Use an Enum for Event Types

```rust
#[derive(Clone)]
enum AppEvent {
    DataChanged { id: usize, value: String },
    ActionPerformed(ActionType),
    Error(String),
}
```

### Avoid Event Loops

```rust
// Mutual subscriptions can cause an infinite loop.
entity1.subscribe(entity2) → emits event
entity2.subscribe(entity1) → emits event → infinite loop!
```

