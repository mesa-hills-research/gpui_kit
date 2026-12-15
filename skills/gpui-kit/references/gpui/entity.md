# Entity State Management

[Overview](#overview) · [Quick Start](#quick-start) · [Core Principles](#core-principles) · [Common Use Cases](#common-use-cases) · [Extended References](#reference-documentation)

## Overview

An `Entity<T>` is a handle for safely reading and updating state of type `T`. Each handle counts as a strong reference. A `WeakEntity<T>` doesn't keep the entity alive, so reads and updates through a weak handle return `Result`.

| Method | Returns |
| --- | --- |
| `entity.read(cx)` | A shared reference `&T` |
| `entity.read_with(cx, f)` | The result `R` of calling `f` with read-only access to the state |
| `entity.update(cx, f)` | The result `R` of calling `f` with mutable access to the state |
| `entity.downgrade()` | A weak reference `WeakEntity<T>` |
| `entity.entity_id()` | The unique `EntityId` |

## Quick Start

### Creating and Using Entities

```rust
let counter = cx.new(|cx| Counter { count: 0 });

let count = counter.read(cx).count;

counter.update(cx, |state, cx| {
    state.count += 1;
    cx.notify(); // Trigger re-render
});

// Capture a weak reference in callbacks.
let weak = counter.downgrade();
let _ = weak.update(cx, |state, cx| {
    state.count += 1;
    cx.notify();
});
```

### In Components

```rust
struct MyComponent {
    shared_state: Entity<SharedData>,
}

impl MyComponent {
    fn new(cx: &mut App) -> Entity<Self> {
        let shared = cx.new(|_| SharedData::default());

        cx.new(|cx| Self {
            shared_state: shared,
        })
    }

    fn update_shared(&mut self, cx: &mut Context<Self>) {
        self.shared_state.update(cx, |state, cx| {
            state.value = 42;
            cx.notify();
        });
    }
}
```

### Async Operations

On a `Context<Self>`, `cx.spawn` passes a `WeakEntity<Self>` and `&mut AsyncApp` to the closure:

```rust
impl MyComponent {
    fn fetch_data(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let data = fetch_from_api().await;

            let _ = this.update(cx, |state, cx| {
                state.data = Some(data);
                cx.notify();
            });
        }).detach();
    }
}
```

## Core Principles

### Always Use Weak References in Closures

```rust
// A weak reference prevents a reference cycle.
let weak = cx.entity().downgrade();
callback(move || {
    let _ = weak.update(cx, |state, cx| cx.notify());
});

// A strong reference can keep the entity alive indefinitely.
let strong = cx.entity();
callback(move || {
    strong.update(cx, |state, cx| cx.notify());
});
```

### Use the Inner Context

```rust
entity.update(cx, |state, inner_cx| {
    inner_cx.notify();
});

entity.update(cx, |state, inner_cx| {
    cx.notify(); // Compile error. The outer context is already borrowed.
});
```

### Avoid Nested Entity Updates

By default, finish one `entity.update(cx, …)` call before starting another. GPUI locks an entity for the entire update or render pass. Trying to update it again during that pass always panics:

```
cannot update … while it is already being updated
```

```rust
entity_a.update(cx, |state, cx| {
    entity_a.update(cx, |_, _| {}); // Panics because entity_a is already locked.
});
```

GPUI locks each entity separately, so updating `entity_b` during an update of `entity_a` usually works. If the callback for `entity_b` accesses `entity_a` through its handle, GPUI panics. This applies even if the callback goes through other entities first.

```rust
entity_a.update(cx, |_, cx| {
    entity_b.update(cx, |_, _| {});
});

entity_a.update(cx, |_, cx| {
    entity_b.update(cx, |_, cx| {
        entity_a.update(cx, |_, _| {}); // Panics because entity_a is still locked.
    });
});
```

If you're unsure whether the calls form a cycle, update the second entity after the first update returns.

### Avoid Re-entrancy in `defer_in`

`cx.defer_in(window, callback)` schedules work on the current entity. GPUI locks the entity again to run the callback, so the same rule applies. Use the mutable reference passed to the callback instead of reading or updating the entity through its handle:

```rust
impl SomeDelegate for MyAdapter {
    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        cx.defer_in(window, |list_state, window, cx| {
            parent.update(cx, |this, cx| {
                this.list.update(cx, |_, _| {}); // Panics if this.list is the deferred entity.
            });
        });
    }
}

impl SomeDelegate for MyAdapter {
    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        cx.defer_in(window, |list_state, window, cx| {
            list_state.delegate_mut().some_hook();

            parent.update(cx, |this, cx| { /* … */ });

            list_state.delegate_mut().update_snapshot(new_val);
        });
    }
}
```

### Use Snapshots in Render Callbacks

`render_item` and other rendering hooks run during the entity's render pass. Never call `entity.read(cx)` or `entity.update(cx, …)` on an external entity from these hooks. Read from a plain `snapshot` field instead. Update that field outside the render pass immediately after each mutation:

```rust
// This read panics if GPUI is already rendering or updating the parent.
fn render_item(&mut self, ix: IndexPath, window: &mut Window, cx: &mut Context<ListState<Self>>) -> … {
    let checked = parent_entity.read(cx).selection.contains(&ix);
}

fn render_item(&mut self, ix: IndexPath, window: &mut Window, cx: &mut Context<ListState<Self>>) -> … {
    let checked = self.selection_snapshot.iter().any(|(sel_ix, _)| sel_ix == &ix);
}
```

## Common Use Cases

- Keep reactive state in a component.
- Share state across components.
- Coordinate parents and children through weak references.
- Update state when async work finishes.
- Observe changes in other entities.

## Reference Documentation

- [Entity types, methods, lifecycle, and errors](entity-api.md)
- [Models, views, communication between entities, and observers](entity-patterns.md)
- [Common pitfalls, memory use, performance, and async tasks](entity-best-practices.md)
- [Collections, registries, debouncing, and state machines](entity-advanced.md)
