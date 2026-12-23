# Entity Best Practices

[Avoiding Common Pitfalls](#avoiding-common-pitfalls) · [Performance Optimization](#performance-optimization) · [Entity Lifecycle Management](#entity-lifecycle-management) · [Entity Observation Best Practices](#entity-observation-best-practices) · [Async Best Practices](#async-best-practices) · [Testing Best Practices](#testing-best-practices) · [Performance Checklist](#performance-checklist)

## Avoiding Common Pitfalls

### Avoid Re-entrant Entity Access

GPUI locks an entity for the entire render or update pass. Calling `read` or `update` on the same entity through its handle during that pass panics:

```
cannot update … while it is already being updated
```

```rust
entity_a.update(cx, |_, cx| {
    entity_a.update(cx, |_, _| {}); // Panics because entity_a is already locked.
});

entity_a.update(cx, |_, cx| {
    entity_b.update(cx, |_, _| {});
});
```

You can update a different entity inside an update as long as the second update doesn't re-enter the first entity.

### Avoid Re-entrancy in `defer_in`

`cx.defer_in(window, callback)` schedules work on the current entity. GPUI locks the entity again to run the callback, so the same restriction applies:

```rust
fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
    cx.defer_in(window, |list_state, window, cx| {
        parent.update(cx, |this, cx| {
            this.list.update(cx, |_, _| {}); // Panics if this.list is the deferred entity.
        });
    });
}
```

Use the mutable reference passed to the callback instead of the entity handle:

```rust
fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
    cx.defer_in(window, |list_state, window, cx| {
        list_state.delegate_mut().on_will_change(&mut op, &snapshot);

        let new_sel = parent.update(cx, |this, cx| {
            this.state.apply_change(op);
            cx.notify();
            this.state.selection.clone()
        });

        if let Ok(sel) = new_sel {
            list_state.delegate_mut().update_snapshot(sel.clone());
            list_state.delegate_mut().on_confirm(&sel);
        }
    });
}
```

### Render Callbacks Must Not Access External Entities

`render_item` and other rendering hooks run during the entity's render pass. Never call `entity.read(cx)` or `entity.update(cx, …)` on an external entity from these hooks. If GPUI is already rendering or updating that entity, the call panics.

Read from a plain `snapshot` field instead. Update it outside the render pass immediately after each mutation:

```rust
// Reading the parent here panics if GPUI is rendering or updating it.
fn render_item(&mut self, ix: IndexPath, …) -> … {
    let checked = parent.read(cx).selection.contains(&ix);
}

fn render_item(&mut self, ix: IndexPath, …) -> … {
    let checked = self.selection_snapshot.iter().any(|(sel_ix, _)| sel_ix == &ix);
}
// Refresh the snapshot after every mutation outside render.
list.update(cx, |l, _| l.delegate_mut().update_snapshot(new_snapshot));
```

### Use Weak References in Closures

If an entity owns a closure that holds a strong reference back to it, the resulting reference cycle can leak memory.

```rust
impl MyComponent {
    fn setup_callback(&mut self, cx: &mut Context<Self>) {
        let entity = cx.entity();

        some_callback(move || {
            entity.update(cx, |state, cx| {
                cx.notify();
            });
        });
    }
}
```

Capture a weak reference instead:

```rust
impl MyComponent {
    fn setup_callback(&mut self, cx: &mut Context<Self>) {
        let weak_entity = cx.entity().downgrade();

        some_callback(move || {
            let _ = weak_entity.update(cx, |state, cx| {
                cx.notify();
            });
        });
    }
}
```

### Use the Inner Context in Closures

An `update` call already borrows the outer context. Using it again in the closure causes a borrow error:

```rust
entity.update(cx, |state, inner_cx| {
    cx.notify(); // Compile error. The outer context is already borrowed.
    cx.spawn(...);
});
```

Always use the `cx` passed to the closure:

```rust
entity.update(cx, |state, inner_cx| {
    inner_cx.notify();
    inner_cx.spawn(...);
});
```

### Use Weak References for Parent Props

Strong entity references in props can cause ownership problems. For example, a child can keep its parent alive:

```rust
struct ChildComponent {
    parent: Entity<ParentComponent>,
}
```

Give the child a weak reference to its parent instead:

```rust
struct ChildComponent {
    parent: WeakEntity<ParentComponent>,
}

impl ChildComponent {
    fn notify_parent(&mut self, cx: &mut Context<Self>) {
        if let Ok(_) = self.parent.update(cx, |parent_state, cx| {
            cx.notify();
        }) {
            // The parent was still alive.
        }
    }
}
```

## Performance Optimization

### Minimize Calls to `cx.notify()`

`cx.notify()` requests a redraw. When possible, batch updates and notify once at the end.

```rust
impl MyComponent {
    fn update_multiple_fields(&mut self, cx: &mut Context<Self>) {
        self.field1 = new_value1;
        cx.notify(); // Unnecessary intermediate notification

        self.field2 = new_value2;
        cx.notify(); // Unnecessary intermediate notification

        self.field3 = new_value3;
        cx.notify();
    }
}
```

```rust
impl MyComponent {
    fn update_multiple_fields(&mut self, cx: &mut Context<Self>) {
        self.field1 = new_value1;
        self.field2 = new_value2;
        self.field3 = new_value3;
        cx.notify();
    }
}
```

### Conditional Updates

Notify only when the state changes.

```rust
impl MyComponent {
    fn set_value(&mut self, new_value: i32, cx: &mut Context<Self>) {
        if self.value != new_value {
            self.value = new_value;
            cx.notify();
        }
    }
}
```

### Use `read_with` for Complex Operations

Prefer `read_with` over separate `read` calls.

```rust
// One call to read gives you a shared reference to the whole state.
let state_ref = entity.read(cx);
let value1 = state_ref.field1;
let value2 = state_ref.field2;

// Use read_with to limit the borrow to the closure.
let (value1, value2) = entity.read_with(cx, |state, cx| {
    (state.field1, state.field2)
});
```

### Reuse Entities

Creating entities takes time. When possible, create each entity once and reuse it across renders.

```rust
impl Render for MyList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().children(
            self.items.iter().map(|item| {
                // This allocates an entity per item on every render.
                let entity = cx.new(|_| item.clone());
                ItemView { entity }
            })
        )
    }
}
```

```rust
struct MyList {
    item_entities: Vec<Entity<Item>>,
}

impl MyList {
    fn add_item(&mut self, item: Item, cx: &mut Context<Self>) {
        let entity = cx.new(|_| item);
        self.item_entities.push(entity);
        cx.notify();
    }
}
```

## Entity Lifecycle Management

### Clean Up Weak References

Periodically remove weak references to released entities from collections.

```rust
struct Container {
    weak_children: Vec<WeakEntity<Child>>,
}

impl Container {
    fn cleanup_invalid_children(&mut self, cx: &mut Context<Self>) {
        let before_count = self.weak_children.len();
        self.weak_children.retain(|weak| weak.upgrade().is_some());
        let after_count = self.weak_children.len();

        if before_count != after_count {
            cx.notify();
        }
    }
}
```

### Entity Cloning and Sharing

Cloning an `Entity<T>` increases its strong reference count.

```rust
let entity1: Entity<MyState> = cx.new(|_| MyState::default());
let entity2 = entity1.clone(); // Reference count: 2
let entity3 = entity1.clone(); // Reference count: 3

drop(entity1); // Reference count: 2
drop(entity2); // Reference count: 1
drop(entity3); // The count reaches zero. GPUI queues the entity for release.
```

### Release Resources

Release resources in `Drop` or provide an explicit cleanup method.

```rust
struct ManagedResource {
    handle: Option<FileHandle>,
}

impl ManagedResource {
    fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.handle.take() {
            handle.close();
            cx.notify();
        }
    }
}

impl Drop for ManagedResource {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.close();
        }
    }
}
```

## Entity Observation Best Practices

### Detach Permanent Subscriptions

Call `.detach()` to keep a subscription active for as long as both entities exist.

```rust
impl MyComponent {
    fn new(other_entity: Entity<OtherComponent>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            cx.observe(&other_entity, |this, observed, cx| {
                cx.notify();
            }).detach();

            Self { /* fields */ }
        })
    }
}
```

### Avoid Observation Cycles

Don't make two entities observe each other. Each notification can trigger another one.

```rust
entity1.update(cx, |_, cx| {
    cx.observe(&entity2, |_, _, cx| {
        cx.notify(); // May trigger entity2's observer
    }).detach();
});

entity2.update(cx, |_, cx| {
    cx.observe(&entity1, |_, _, cx| {
        cx.notify(); // The observers can keep triggering one another.
    }).detach();
});
```

## Async Best Practices

### Always Use Weak References in Async Tasks

```rust
impl MyComponent {
    fn fetch_data(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak_entity, cx| {
            let data = fetch_from_api().await;

            // Entity may have been dropped during fetch
            let _ = weak_entity.update(cx, |state, cx| {
                state.data = Some(data);
                cx.notify();
            });
        }).detach();
    }
}
```

### Handle Async Errors

```rust
impl MyComponent {
    fn fetch_data(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak_entity, cx| {
            match fetch_from_api().await {
                Ok(data) => {
                    let _ = weak_entity.update(cx, |state, cx| {
                        state.data = Some(data);
                        state.error = None;
                        cx.notify();
                    });
                }
                Err(e) => {
                    let _ = weak_entity.update(cx, |state, cx| {
                        state.error = Some(e.to_string());
                        cx.notify();
                    });
                }
            }
        }).detach();
    }
}
```

### Cancellation Patterns

Make long-running tasks cancellable. In this example, starting a new request cancels the previous one.

```rust
struct DataFetcher {
    current_task: Option<Task<anyhow::Result<()>>>,
    data: Option<String>,
}

impl DataFetcher {
    fn fetch_data(&mut self, url: String, cx: &mut Context<Self>) {
        self.current_task = None; // Dropping task cancels it

        let task = cx.spawn(async move |weak_entity, cx| {
            let data = fetch_from_url(&url).await?;

            let _ = weak_entity.update(cx, |state, cx| {
                state.data = Some(data);
                cx.notify();
            });

            Ok::<(), anyhow::Error>(())
        });

        self.current_task = Some(task);
    }
}
```

## Testing Best Practices

### Use `TestAppContext` for Entity Tests

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use sitka_gpui::TestAppContext;

    #[sitka_gpui::test]
    fn test_entity_update(cx: &mut TestAppContext) {
        let entity = cx.new(|_| MyState { count: 0 });

        entity.update(cx, |state, cx| {
            state.count += 1;
            assert_eq!(state.count, 1);
        });

        let count = entity.read_with(cx, |state, _| state.count);
        assert_eq!(count, 1);
    }
}
```

### Test Entity Observation

```rust
#[sitka_gpui::test]
fn test_entity_observation(cx: &mut TestAppContext) {
    let observed = cx.new(|_| MyState { value: 0 });
    let observer = cx.new(|cx| Observer::new(observed.clone(), cx));

    observed.update(cx, |state, cx| {
        state.value = 42;
        cx.notify();
    });

    observer.read_with(cx, |state, _| state.assert_observed());
}
```

## Performance Checklist

Before shipping code that uses entities, check each of these rules:

- [ ] Capture `WeakEntity` rather than a strong reference in closures and callbacks.
- [ ] Run updates in sequence instead of nesting them.
- [ ] Use the inner `cx` in update closures.
- [ ] Batch changes before calling `cx.notify()`.
- [ ] Remove invalid weak references periodically.
- [ ] Use `read_with` for complex reads.
- [ ] Detach subscriptions and observers that should stay active.
- [ ] Use weak references in async tasks.
- [ ] Avoid observation cycles between entities.
- [ ] Handle errors in async operations.
- [ ] Release resources in `Drop` or an explicit cleanup method.
- [ ] Test the entity lifecycle and interactions between entities.
