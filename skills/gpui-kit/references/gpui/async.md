# Async & Background Tasks

[Overview](#overview) · [Quick Start](#quick-start) · [Core Patterns](#core-patterns) · [Common Pitfalls](#common-pitfalls)

## Overview

GPUI's async runtime runs foreground tasks on the UI thread and background tasks on worker threads. Always update entities on the UI thread. Use `cx.spawn` for foreground tasks and `cx.background_spawn` for CPU-intensive work.

## Quick Start

### Foreground Tasks (UI Updates)

On a `Context<Self>`, `cx.spawn` passes a `WeakEntity<Self>` and `&mut AsyncApp` to the closure:

```rust
impl MyComponent {
    fn fetch_data(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let data = fetch_from_api().await;

            this.update(cx, |state, cx| {
                state.data = Some(data);
                cx.notify();
            }).ok();
        }).detach();
    }
}
```

Outside an entity, call `cx.spawn` on `&mut App`. The closure receives only `&mut AsyncApp`:

```rust
cx.spawn(async move |cx: &mut AsyncApp| {
    // No entity reference
}).detach();
```

### Window Access with `spawn_in`

Use `spawn_in` when a task needs the window. It passes an `AsyncWindowContext` to the closure so you can call `update_in`:

```rust
impl MyComponent {
    fn animate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            this.update_in(cx, |state, window, cx| {
                state.frame += 1;
                cx.notify();
            }).ok();
        }).detach();
    }
}
```

### Background Tasks

```rust
impl MyComponent {
    fn process_file(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // Run the computation on a worker thread.
            let result = cx
                .background_spawn(async move { heavy_computation() })
                .await;

            // Update the UI on the foreground thread.
            this.update(cx, |state, cx| {
                state.result = result;
                cx.notify();
            }).ok();
        })
        .detach();
    }
}
```

### Task Management

```rust
struct MyView {
    _task: Task<()>,  // Prefix with _ if stored but not accessed
}

impl MyView {
    fn new(cx: &mut Context<Self>) -> Self {
        let _task = cx.spawn(async move |this, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;

                this.update(cx, |state, cx| {
                    state.tick();
                    cx.notify();
                }).ok();
            }
        });

        Self { _task }
    }
}
```

## Core Patterns

### Fetch Data from `Context<Self>`

```rust
cx.spawn(async move |this, cx: &mut AsyncApp| {
    let data = fetch_data().await?;
    this.update(cx, |state, cx| {
        state.data = Some(data);
        cx.notify();
    })?;
    Ok::<_, anyhow::Error>(())
}).detach();
```

### Update the UI After a Background Task

```rust
cx.spawn(async move |this, cx: &mut AsyncApp| {
    let result = cx.background_spawn(async move { heavy_work() }).await;
    this.update(cx, |state, cx| {
        state.result = result;
        cx.notify();
    }).ok();
})
.detach();
```

### Periodic Tasks

```rust
cx.spawn(async move |this, cx: &mut AsyncApp| {
    loop {
        cx.background_executor().timer(Duration::from_secs(5)).await;

        this.update(cx, |state, cx| {
            state.tick();
            cx.notify();
        }).ok();
    }
}).detach();
```

### Task Cancellation

Dropping a `Task` cancels it. Store the task in a struct to keep it running for the lifetime of the struct.

## Common Pitfalls

### Don't Re-enter the Same Entity in `defer_in`

`cx.defer_in(window, callback)` defers work on the current entity. GPUI locks that entity again to run the callback. Calling `entity.update(cx, …)` on the same entity inside the callback causes a re-entrancy panic:

```
cannot update … while it is already being updated
```

```rust
fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
    cx.defer_in(window, |list_state, window, cx| {
        parent.update(cx, |this, cx| {
            this.inner_list.update(cx, |_, _| {}); // Panics if inner_list is the deferred entity.
        });
    });
}
```

```rust
fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
    cx.defer_in(window, |list_state, window, cx| {
        list_state.delegate_mut().some_method();

        // The parent is a different entity.
        parent.update(cx, |this, cx| { /* … */ });

        list_state.delegate_mut().update_snapshot(new_val);
    });
}
```

Inside `defer_in`, use the `&mut T` passed to the callback. Never call `entity.read(cx)` or `entity.update(cx, …)` on that same entity. You can still update a different entity.

### Don't Update Entities from a Background Task

```rust
cx.background_spawn(async move {
    entity.update(cx, |state, cx| { // Compile error
        state.data = data;
    });
});
```

### Await Background Work on the UI Thread

```rust
cx.spawn(async move |this, cx| {
    let data = cx.background_spawn(async move { load_data() }).await;
    this.update(cx, |state, cx| {
        state.data = data;
        cx.notify();
    }).ok();
})
.detach();
```

GPUI has no `Task::then`. Await the background task inside `cx.spawn`. On a
`Context<Self>`, the closure receives `(WeakEntity<Self>, &mut AsyncApp)`,
not the result of the background task.

