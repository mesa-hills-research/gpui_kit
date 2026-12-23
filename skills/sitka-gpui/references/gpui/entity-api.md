# Entity API Reference

[Entity Types](#entity-types) · [Entity Creation](#entity-creation) · [Entity Operations](#entity-operations) · [Context Methods](#context-methods-for-entities) · [Async Operations](#async-operations) · [Entity Lifecycle](#entity-lifecycle) · [EntityId](#entityid) · [Error Handling](#error-handling) · [Type Conversions](#type-conversions)

## Entity Types

### `Entity<T>`

An `Entity<T>` is a strong reference to state of type `T`. In the table, `R` is the closure's return type.

| Method | Returns | Purpose |
| --- | --- | --- |
| `entity_id()` | `EntityId` | Get the entity's unique ID. |
| `downgrade()` | `WeakEntity<T>` | Create a weak reference. |
| `read(cx)` | `&T` | Borrow the state for reading. |
| `read_with(cx, f)` | `R` | Read the state with access to `App`. |
| `update(cx, f)` | `R` | Modify the state with access to `Context<T>`. |
| `update_in(cx, f)` | `C::Result<R>` | Modify the state with access to both `Window` and `Context<T>`. |

`read_with` and `update` return the closure's result directly, even in async contexts. For `update_in`, the visual context `C` determines the return type. `AsyncWindowContext` returns `anyhow::Result<R>` and `VisualTestContext` returns `R`.

Updating the same entity while an update is in progress panics. Always use the inner `cx` passed to the closure to avoid borrowing the outer context twice.

### `WeakEntity<T>`

A `WeakEntity<T>` lets you refer to an entity without keeping it alive. Use weak references in closures and callbacks, for optional relationships between components, and to avoid reference cycles.

| Method | Returns | Purpose |
| --- | --- | --- |
| `upgrade()` | `Option<Entity<T>>` | Get a strong reference if the entity still exists. |
| `read_with(cx, f)` | `Result<R>` | Read the state. |
| `update(cx, f)` | `Result<R>` | Modify the state. |
| `update_in(cx, f)` | `Result<R>` | Modify the state with access to the window. |

If the entity has been released, `upgrade()` returns `None` and reads and updates return an error. `update_in` also returns an error if the entity has no current window.

### `AnyEntity`

A dynamically typed handle for storing entities of different types together.

### `AnyWeakEntity`

A dynamically typed weak handle.

## Entity Creation

### cx.new()

Call `cx.new()` on `&mut App` or another app context to create an `Entity<T>`. The closure receives `&mut Context<T>` and returns the initial state `T`:

```rust
let entity = cx.new(|cx| MyState {
    count: 0,
    name: "Default".to_string(),
});
```

## Entity Operations

### Reading State

#### read()

Use `read()` for simple field access when you don't need to call context methods:

```rust
let count = my_entity.read(cx).count;
```

#### read_with()

Use `read_with()` for more complex reads, to call context methods, or to return multiple values. The closure receives both the state and the app context:

```rust
let count = my_entity.read_with(cx, |state, cx| {
    state.count
});

let (count, theme) = my_entity.read_with(cx, |state, cx| {
    (state.count, cx.theme().clone())
});
```

### Updating State

#### update()

`update()` gives the closure mutable access to the state and its `Context<T>`:

```rust
my_entity.update(cx, |state, cx| {
    state.count += 1;
    cx.notify(); // Trigger re-render
});
```

Inside the closure you can use any `Context<T>` method. Call `cx.notify()` to request a redraw, `cx.entity()` to get the current entity, `cx.emit(event)` to emit an event, or `cx.spawn(task)` to start an async task.

#### update_in()

Use `update_in()` with a visual context like `AsyncWindowContext` or `VisualTestContext` when an update needs the window. The closure can check focus or read the window bounds:

```rust
my_entity.update_in(cx, |state, window, cx| {
    state.focused = window.is_window_active();
    cx.notify();
});
```

## Context Methods for Entities

### cx.entity()

Get a handle to the entity being updated:

```rust
impl MyComponent {
    fn some_method(&mut self, cx: &mut Context<Self>) {
        let current_entity = cx.entity();  // Entity<MyComponent>
        let weak = current_entity.downgrade();
    }
}
```

### cx.observe()

Observe changes to another entity. `cx.observe()` returns a `Subscription`. Call `.detach()` to keep the observer active for the lifetime of the entities:

```rust
cx.observe(&entity, |this, observed_entity, cx| {
    // Runs when observed_entity calls cx.notify().
    println!("Entity changed");
}).detach();
```

### cx.subscribe()

Subscribe to events from another entity. Call `.detach()` on the returned `Subscription` to keep listening for the lifetime of the entities:

```rust
cx.subscribe(&entity, |this, emitter, event: &SomeEvent, cx| {
    match event {
        SomeEvent::DataChanged => {
            cx.notify();
        }
    }
}).detach();
```

### cx.observe_new()

Register a callback for each new entity of a given type:

```rust
cx.observe_new::<MyState>(|_state, _window, cx| {
    println!("New entity created: {:?}", cx.entity_id());
}).detach();
```

## Async Operations

### cx.spawn()

Start a foreground task on the UI thread. Always use a weak entity reference in spawned tasks to avoid reference cycles:

```rust
cx.spawn(async move |this, cx| {
    // `this`: WeakEntity<T>
    // `cx`: &mut AsyncApp

    let result = some_async_work().await;

    let _ = this.update(cx, |state, cx| {
        state.data = result;
        cx.notify();
    });
}).detach();
```

### cx.background_spawn()

Run the task on a background thread. You can't update an entity directly from that thread:

```rust
cx.background_spawn(async move {
    let result = heavy_computation().await;
    // To update an entity, use a channel or spawn a foreground task.
}).detach();
```

## Entity Lifecycle

### Creation

`cx.new()` creates the entity and registers it with the app immediately.

### Reference Counting

Each `Entity<T>` counts as a strong reference. Cloning it increases the reference count. Creating a `WeakEntity<T>` leaves the strong count unchanged.

### Disposal

Dropping the last strong reference queues the entity for release. GPUI runs any release observers before dropping the entity at the end of the app update:

```rust
{
    let entity = cx.new(|cx| MyState::default());
}
```

To prevent leaks, avoid cycles of strong references. Use `WeakEntity` in closures and callbacks and for references from children to parents.

## EntityId

Each entity has a unique ID. Use it in logs, when debugging, or as a hash map key. You can also compare two entities by ID without borrowing their state:

```rust
let id: EntityId = entity.entity_id();

if entity1.entity_id() == entity2.entity_id() {
    // Same entity
}
```

## Error Handling

### WeakEntity Operations

Reads and updates through a `WeakEntity` return `Result`. Handle the error or explicitly ignore it:

```rust
let weak = entity.downgrade();

match weak.read_with(cx, |state, cx| state.count) {
    Ok(count) => println!("Count: {}", count),
    Err(e) => eprintln!("Entity no longer exists: {}", e),
}

let _ = weak.update(cx, |state, cx| {
    state.count += 1;
    cx.notify();
}).ok(); // Ignore errors
```

### Update Panics

An update inside another update of the same entity panics:

```rust
entity.update(cx, |state1, cx| {
    entity.update(cx, |state2, cx| {
        // Panics because this entity is already borrowed.
    });
});
```

Finish the first update before starting the next one, or update a different entity.

## Type Conversions

### Downgrade a Strong Reference

```rust
let entity: Entity<T> = cx.new(|cx| T::default());
let weak: WeakEntity<T> = entity.downgrade();
```

### Upgrade a Weak Reference

```rust
let weak: WeakEntity<T> = entity.downgrade();
let strong: Option<Entity<T>> = weak.upgrade();
```

### AnyEntity

```rust
let any: AnyEntity = entity.into();
let typed: Result<Entity<T>, AnyEntity> = any.downcast::<T>();
```

## Best Practice Guidelines

### Always Use the Inner `cx`

```rust
entity.update(cx, |state, inner_cx| {
    inner_cx.notify();
});

entity.update(cx, |state, inner_cx| {
    cx.notify(); // Compile error. The outer context is already borrowed.
});
```

### Weak References in Closures

```rust
let weak = cx.entity().downgrade();
callback(move || {
    let _ = weak.update(cx, |state, cx| {
        cx.notify();
    });
});

// If the entity keeps this callback, the strong reference creates a cycle.
let strong = cx.entity();
callback(move || {
    strong.update(cx, |state, cx| {
        cx.notify();
    });
});
```

### Sequential Updates

Prefer sequential updates. If you nest them, the inner update can re-enter the first entity:

```rust
entity1.update(cx, |state, cx| { /* ... */ });
entity2.update(cx, |state, cx| { /* ... */ });

entity1.update(cx, |_, cx| {
    entity2.update(cx, |_, cx| {
        // Re-entering the first entity here would panic.
    });
});
```
