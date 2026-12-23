# Test Reference

[Testing Patterns](#testing-patterns) · [Testing for Re-entrancy](#testing-for-re-entrancy) · [Property Testing](#property-testing) · [Distributed Systems Testing](#distributed-systems-testing) · [Mocking and Isolation](#mocking-and-isolation)

## Testing Patterns

### Basic Entity Testing

Test entity creation, updates, and reads:

```rust
#[sitka_gpui::test]
fn test_counter_entity(cx: &mut TestAppContext) {
    let counter = cx.new(|cx| Counter::new(cx));

    let initial_count = counter.read_with(cx, |counter, _| counter.count);
    assert_eq!(initial_count, 0);

    counter.update(cx, |counter, cx| {
        counter.count = 42;
        cx.notify();
    });

    let updated_count = counter.read_with(cx, |counter, _| counter.count);
    assert_eq!(updated_count, 42);
}
```

### Event Testing

Emit an event and check that the subscriber receives its value:

```rust
#[derive(Clone)]
struct ValueChanged {
    new_value: i32,
}

impl EventEmitter<ValueChanged> for MyComponent {}

#[sitka_gpui::test]
fn test_event_emission(cx: &mut TestAppContext) {
    let component = cx.new(|cx| {
        let mut comp = MyComponent::default();

        cx.subscribe_self(|this, event: &ValueChanged, cx| {
            this.received_value = event.new_value;
            cx.notify();
        }).detach();

        comp
    });

    component.update(cx, |_, cx| {
        cx.emit(ValueChanged { new_value: 123 });
    });

    let received = component.read_with(cx, |comp, _| comp.received_value);
    assert_eq!(received, 123);
}
```

### Action Testing

Dispatch an action through the focus handle and check the updated state:

```rust
actions!(my_app, [Increment, Decrement]);

#[sitka_gpui::test]
fn test_action_dispatch(cx: &mut TestAppContext) {
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| {
            cx.new(|cx| MyComponent::new(cx))
        }).unwrap()
    });

    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let counter = window.root(&mut cx).unwrap();

    let focus_handle = counter.read_with(&cx, |counter, _| counter.focus_handle.clone());
    cx.update(|window, cx| {
        focus_handle.dispatch_action(&Increment, window, cx);
    });

    let count = counter.read_with(&cx, |counter, _| counter.count);
    assert_eq!(count, 1);
}
```

### Async Testing

Test both awaited and detached tasks. Run queued work before checking the result of a detached task:

```rust
impl MyComponent {
    fn load_data(&self, cx: &mut Context<Self>) -> Task<i32> {
        cx.spawn(async move |this, cx| {
            this.update(cx, |comp, _| comp.loading = true).unwrap();
            42
        })
    }

    fn background_update(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let delta = cx.background_spawn(async { 10 }).await;
            this.update(cx, |comp, _| {
                comp.value += delta;
            }).unwrap();
        }).detach();
    }
}

#[sitka_gpui::test]
async fn test_async_operations(cx: &mut TestAppContext) {
    let component = cx.new(|cx| MyComponent::new(cx));

    // Test awaited task
    let result = component.update(cx, |comp, cx| comp.load_data(cx)).await;
    assert_eq!(result, 42);

    // Test detached task
    component.update(cx, |comp, cx| comp.background_update(cx));

    // The detached task runs only after the test yields.
    let value_before = component.read_with(cx, |comp, _| comp.value);
    assert_eq!(value_before, 0);

    cx.run_until_parked();

    let value_after = component.read_with(cx, |comp, _| comp.value);
    assert_eq!(value_after, 10);
}
```

### Timer Testing

Let the task start its timer, then advance the test clock and run the task again:

```rust
impl MyComponent {
    fn delayed_action(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;

            this.update(cx, |comp, cx| {
                comp.action_performed = true;
                cx.notify();
            }).unwrap();
        }).detach();
    }
}

#[sitka_gpui::test]
async fn test_timers(cx: &mut TestAppContext) {
    let component = cx.new(|cx| MyComponent::new(cx));

    component.update(cx, |comp, cx| comp.delayed_action(cx));

    let performed = component.read_with(cx, |comp, _| comp.action_performed);
    assert!(!performed);

    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();

    let performed = component.read_with(cx, |comp, _| comp.action_performed);
    assert!(performed);
}
```

### External I/O Testing

For tests involving external systems, use `allow_parking()`:

```rust
#[sitka_gpui::test]
async fn test_external_io(cx: &mut TestAppContext) {
    cx.executor().allow_parking();

    // Simulate external operation
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        tx.send(42).ok();
    });

    let result = rx.await.unwrap();
    assert_eq!(result, 42);
}
```

## Testing for Re-entrancy

Reading or updating an entity through its handle while GPUI is rendering or updating that entity causes a re-entrancy panic. The compiler can't catch it. A list or dropdown can render without a problem and still panic on a click or key press.

Exercise the component through the UI. The test must pass without panicking. `#[should_panic]` would only confirm the bug.

`SelectState` keeps its list state `pub(crate)`. In tests outside `sitka-gpui-component`, open the menu and press keys. Check `selected_value()`, the element snapshot, and the delegate's hooks. `Select` commits through `defer_in` after the key or click handler returns, so use `cx.wait_for` before checking the result.

### Confirm Through the UI

```rust
use sitka_gpui::test::{TestAppContextExt, TestWindowExt};
use sitka_gpui::{
    AnyWindowHandle, AppContext, Context, Entity, TestAppContext, Window,
    component::{
        IndexPath, Root,
        searchable_list::SearchableListChange,
        select::{SearchableVec, Select, SelectDelegate, SelectItem, SelectState},
    },
    div,
    prelude::*,
    px, size,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

struct Form {
    language: Entity<SelectState<SearchableVec<&'static str>>>,
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Select::new(&self.language).id("language").w(px(240.)))
    }
}

#[sitka_gpui::test]
async fn confirming_from_the_keyboard_commits_the_value(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let mut language = None;
    let handle = cx.open_window(size(px(640.), px(480.)), |window, cx| {
        let state = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(vec!["Rust", "Go"]),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        language = Some(state.clone());
        let view = cx.new(|_| Form { language: state });
        Root::new(view, window, cx)
    });
    let language = language.unwrap();

    // Open the menu, move to "Go", and confirm.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.within("language").click("input", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();

    cx.wait_for(handle.into(), Duration::from_millis(500), |window, _| {
        window.find("language").expanded() == Some(false)
            && window.find("language").value() == Some("Go")
    })
    .await;

    cx.update(|cx| assert_eq!(language.read(cx).selected_value(), Some(&"Go")));
}
```

### Record `on_will_change` and `on_confirm`

Use a recording delegate to compare the changes the selection strategy proposes with the final selection. `on_will_change` receives the proposed changes and a mutable reference to the selection. The default implementation applies every change. A custom delegate decides which changes to apply.

`on_will_change` runs while the list entity is borrowed. Neither it nor `on_confirm` receives `cx`. Use `on_confirm` to record the final selection. For side effects that need `cx`, subscribe to `SelectEvent::Confirm`.

```rust
type Log = Rc<RefCell<Vec<String>>>;

/// Records each hook call. Set `accept` to `false` to veto every change.
struct Recording {
    items: Vec<&'static str>,
    accept: bool,
    log: Log,
}

impl SelectDelegate for Recording {
    type Item = &'static str;

    fn items_count(&self, _: usize) -> usize {
        self.items.len()
    }

    fn item(&self, ix: IndexPath) -> Option<&Self::Item> {
        self.items.get(ix.row)
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SelectItem<Value = V>,
        V: PartialEq,
    {
        self.items
            .iter()
            .position(|item| item.value() == value)
            .map(IndexPath::new)
    }

    fn on_will_change(
        &mut self,
        selection: &mut Vec<(IndexPath, Self::Item)>,
        changes: &[SearchableListChange],
    ) {
        for change in changes {
            match *change {
                SearchableListChange::Select { index } => {
                    self.log.borrow_mut().push(format!("select {}", index.row));
                    if self.accept
                        && let Some(item) = self.item(index)
                    {
                        selection.push((index, *item));
                    }
                }
                SearchableListChange::Deselect { index } => {
                    self.log.borrow_mut().push(format!("deselect {}", index.row));
                    if self.accept {
                        selection.retain(|(ix, _)| *ix != index);
                    }
                }
            }
        }
    }

    fn on_confirm(&mut self, final_selection: &[(IndexPath, Self::Item)]) {
        let values: Vec<_> = final_selection.iter().map(|(_, item)| *item).collect();
        self.log.borrow_mut().push(format!("confirm {values:?}"));
    }
}

struct Picker {
    language: Entity<SelectState<Recording>>,
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Select::new(&self.language).id("language").w(px(240.)))
    }
}

fn open_picker(
    cx: &mut TestAppContext,
    accept: bool,
) -> (AnyWindowHandle, Entity<SelectState<Recording>>, Log) {
    cx.update(sitka_gpui::init);
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut language = None;
    let handle = cx.open_window(size(px(640.), px(480.)), |window, cx| {
        let delegate = Recording {
            items: vec!["Rust", "Go"],
            accept,
            log: log.clone(),
        };
        let state = cx.new(|cx| SelectState::new(delegate, Some(IndexPath::new(0)), window, cx));
        language = Some(state.clone());
        let view = cx.new(|_| Picker { language: state });
        Root::new(view, window, cx)
    });
    (handle.into(), language.unwrap(), log)
}

fn confirm_next(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.within("language").click("input", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
}

#[sitka_gpui::test]
async fn hooks_fire_in_order_with_the_final_selection(cx: &mut TestAppContext) {
    let (handle, language, log) = open_picker(cx, true);
    confirm_next(cx, handle);
    cx.wait_for(handle, Duration::from_millis(500), |window, _| {
        window.find("language").expanded() == Some(false)
    })
    .await;
    // Single selection proposes replacing the old item, then commits once.
    assert_eq!(*log.borrow(), ["deselect 0", "select 1", r#"confirm ["Go"]"#]);
    cx.update(|cx| assert_eq!(language.read(cx).selected_value(), Some(&"Go")));
}
```

### Veto a Selection Change

Set `accept: false` on the same delegate to reject every proposed change:

```rust
#[sitka_gpui::test]
async fn a_vetoing_delegate_keeps_the_selection(cx: &mut TestAppContext) {
    let (handle, language, log) = open_picker(cx, false);
    confirm_next(cx, handle);
    cx.wait_for(handle, Duration::from_millis(500), |window, _| {
        window.find("language").expanded() == Some(false)
    })
    .await;
    // The delegate rejects the same changes.
    // `on_confirm` still runs with the original selection.
    assert_eq!(*log.borrow(), ["deselect 0", "select 1", r#"confirm ["Rust"]"#]);
    cx.update(|cx| assert_eq!(language.read(cx).selected_value(), Some(&"Rust")));
    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find("language").value(), Some("Rust"));
    })
    .unwrap();
}
```

### Checks for Every Component That Uses `defer_in`

- [ ] Confirm a choice. The value commits without a panic and `selected_value()` matches the trigger's `value()`.
- [ ] Cancel with Escape and by clicking outside. Both close the menu (`expanded() == Some(false)`) without changing the selection or panicking.
- [ ] Veto the change in `on_will_change`. `on_confirm` still runs and receives the original selection.
- [ ] Edit the selection in `on_will_change`. The final selection reflects the delegate's edit.
- [ ] Confirm repeatedly. After each confirmation, `selected_value()` matches the displayed value.
- [ ] Call `render_item` immediately after a mutation. It must not panic.

## Property Testing

Use random data to test edge cases:

```rust
#[sitka_gpui::test(iterations = 10)]
fn test_counter_random_operations(cx: &mut TestAppContext, mut rng: StdRng) {
    let counter = cx.new(|cx| Counter::new(cx));

    let mut expected = 0i32;
    for _ in 0..100 {
        let delta = rng.random_range(-10..=10);
        expected += delta;

        counter.update(cx, |counter, cx| {
            counter.count += delta;
            cx.notify();
        });
    }

    let actual = counter.read_with(cx, |counter, _| counter.count);
    assert_eq!(actual, expected);
}
```

## Distributed Systems Testing

Send a message from one app context and check that another receives it:

```rust
#[derive(Clone)]
struct NetworkMessage {
    from: String,
    to: String,
    data: i32,
}

#[sitka_gpui::test]
fn test_distributed_apps(cx_a: &mut TestAppContext, cx_b: &mut TestAppContext) {
    let comp_a = cx_a.new(|_| MyComponent::new("A".to_string()));
    let comp_b = cx_b.new(|_| MyComponent::new("B".to_string()));

    comp_a.update(cx_a, |comp, cx| {
        comp.send_message("B", 42, cx);
    });

    cx_a.run_until_parked();

    comp_b.update(cx_b, |comp, _| {
        comp.receive_messages();
    });

    let messages = comp_b.read_with(cx_b, |comp, _| comp.messages.clone());
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].data, 42);
}
```

### Interleaving Testing

Randomize the order of concurrent operations and check both contexts for consistency:

```rust
#[sitka_gpui::test(iterations = 10)]
fn test_concurrent_operations(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
    mut rng: StdRng,
) {
    let comp_a = cx_a.new(|_| MyComponent::new());
    let comp_b = cx_b.new(|_| MyComponent::new());

    for i in 0..20 {
        if rng.random_bool(0.5) {
            comp_a.update(cx_a, |comp, cx| {
                comp.perform_operation(i, cx);
            });
        } else {
            comp_b.update(cx_b, |comp, cx| {
                comp.perform_operation(i, cx);
            });
        }
    }

    cx_a.run_until_parked();

    let state_a = comp_a.read_with(cx_a, |comp, _| comp.state);
    let state_b = comp_b.read_with(cx_b, |comp, _| comp.state);

    assert!(state_a.is_consistent());
    assert!(state_b.is_consistent());
}
```

## Mocking and Isolation

### Network Mocking

Use a mock network to test distributed features in isolation:

```rust
struct MockNetwork {
    messages: Arc<Mutex<Vec<NetworkMessage>>>,
}

impl MockNetwork {
    fn new() -> Self {
        Self {
            messages: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn send(&self, message: NetworkMessage) {
        self.messages.lock().unwrap().push(message);
    }

    fn receive_all(&self) -> Vec<NetworkMessage> {
        self.messages.lock().unwrap().drain(..).collect()
    }
}

#[sitka_gpui::test]
fn test_networked_components(cx: &mut TestAppContext) {
    let network = Arc::new(MockNetwork::new());

    let sender = cx.new(|_| MessageSender::new(network.clone()));
    let receiver = cx.new(|_| MessageReceiver::new(network));

    sender.update(cx, |sender, _| {
        sender.send("Hello");
    });

    receiver.update(cx, |receiver, _| {
        receiver.receive_all();
    });

    let received = receiver.read_with(cx, |receiver, _| receiver.messages.clone());
    assert_eq!(received, vec!["Hello"]);
}
```