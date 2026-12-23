# Testing

[Choose the test level](#choose-the-test-level) · [UI integration workflow](#ui-integration-workflow) · [Complete example](#complete-example) · [Queries and interactions](#queries-and-interactions) · [Frames and async work](#frames-and-async-work) · [Assertion boundaries](#assertion-boundaries) · [Additional resources](#additional-resources)

## UI integration testing

Use the term “UI integration test” for tests of component interactions. A UI
integration test renders real components in a headless window. It sends clicks,
keystrokes, and scroll events, then checks state, focus, layout, and the owner's
callbacks. For example, test that clicking a `Checkbox` toggles the owner's
value and that a disabled checkbox ignores the click.

Use `#[sitka_gpui::test]` to run the test and `sitka_gpui::test` to interact with
and inspect the UI.

## Choose the test level

- Use Rust's built-in `#[test]` for pure logic.
- Use `#[sitka_gpui::test]` and `TestAppContext` for entities, subscriptions,
  actions, and async tasks. `TestAppContext` can also open headless windows.
  Use `VisualTestContext` with existing GPUI window helpers.
- To test an application through its UI, use `sitka_gpui::test::TestWindowExt`
  on the real `Window` and assert the results of native events.

In test modules, import the Kit types explicitly and write `#[sitka_gpui::test]`.
Avoid `use sitka_gpui::*;` because it imports GPUI's `test` macro and can shadow
Rust's built-in `#[test]`.

Enable `test-support` on the application's `sitka-gpui` dev-dependency. Use
exactly the same source and version as the regular dependency. If you use an
older release, check that the installed API includes the helpers. You don't
need a separate testing crate or a GPUI patch.

For a standalone test package beside a Kit checkout, use this manifest:

```toml
[package]
name = "ui-tests"
version = "0.1.0"
edition = "2024"
publish = false

[dev-dependencies]
sitka-gpui = { path = "../gpui_kit/crates/kit", features = ["test-support"] }
```

Headless tests still need the platform's native build dependencies. Run
`cargo generate-lockfile` once for the new package, then
`cargo test --test ui --locked`. In the Kit repository the equivalent command
is `cargo test -p sitka-gpui --features test-support --test ui --locked`.

## UI integration workflow

1. Import the production view and constructor from the application library.
   The view should own its state entities and subscriptions. Define a view
   inside a test only for a self-contained example or a test fixture.
2. Call `cx.update(sitka_gpui::init)` and open a headless window of an explicit
   size. Wrap a Component application in `Root`. It draws dialogs, sheets, and
   notifications above the view, so don't mount overlays in the view itself.
3. Render a frame and find the controls by their existing IDs. To register a
   custom native element, use `TestSupportExt` and call
   `.id("status").test_support()` before `.track_focus(&handle)`. Custom
   wrappers must forward `.test_support()` to the inner element. Registration
   adds no layout container.
4. Send clicks, text, and named keys through `TestWindowExt`. Calling callbacks
   or setting control state directly would bypass the handlers under test.
5. Assert the initial state, the visible result of each meaningful action,
   and the application result. Include a relevant negative case. For example,
   check that a disabled control ignores clicks or invalid input prevents a save.
6. Run the affected test target and report the result. Don't report the work
   as complete until the test compiles, runs, and checks the action's outcome.

## Complete example

Copy this standalone version of `crates/kit/tests/ui.rs` into `tests/ui.rs`.
It defines the view inline so you can run it without checking out the Kit
repository. In an application, import your production view instead.

```rust
use sitka_gpui::test::{TestSupportExt, TestWindowExt};
use sitka_gpui::{
    AppContext, Context, Entity, SharedString, TestAppContext, Window,
    component::{
        Root,
        button::Button,
        input::{Input, InputState},
    },
    div,
    prelude::*,
    px, size,
};

struct Profile {
    name: Entity<InputState>,
    submitted: Option<SharedString>,
}

impl Render for Profile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.submitted.as_ref().map_or_else(
            || SharedString::from("Not saved"),
            |name| SharedString::from(format!("Saved: {name}")),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .p_4()
            .gap_4()
            .child(Input::new(&self.name).id("name").w(px(240.)))
            .child(
                Button::new("save")
                    .label("Save")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.submitted = Some(this.name.read(cx).value());
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("status")
                    .role(sitka_gpui::Role::Status)
                    .test_support()
                    .aria_label(status.clone())
                    .child(status),
            )
    }
}

#[sitka_gpui::test]
fn saves_a_profile_through_the_ui(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let mut profile = None;
    let handle = cx.open_window(size(px(640.), px(480.)), |window, cx| {
        let view = cx.new(|cx| Profile {
            name: cx.new(|cx| InputState::new(window, cx)),
            submitted: None,
        });
        profile = Some(view.clone());
        Root::new(view, window, cx)
    });
    let profile = profile.unwrap();

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("status").label(), Some("Not saved"));

        window.click("name", cx);
        window.input("Ada 中文", cx);
        let name = window.find("name");
        assert_eq!(name.focused(), Some(true));
        assert_eq!(name.value(), Some("Ada 中文"));
        assert!(name.bounds().size.width > px(0.));
        // Named keys share the same Window API and refresh the resulting frame.
        window.press("backspace", cx);
        assert_eq!(window.find("name").value(), Some("Ada 中"));

        window.click("save", cx);
        let status = window.find("status");
        assert!(status.visible());
        assert_eq!(status.label(), Some("Saved: Ada 中"));
        assert!(status.bounds().top() >= window.find("save").bounds().bottom());
    })
    .unwrap();

    // Verify the application result as well as the native properties.
    cx.update(|cx| {
        assert_eq!(profile.read(cx).submitted.as_deref(), Some("Ada 中"));
    });
}
```

## Queries and interactions

Import `TestWindowExt` from `sitka_gpui::test`. To register custom elements, also
import `TestSupportExt` from the same module. Check snapshots with Rust's
`assert!` and `assert_eq!`.

| API | Behavior |
| --- | --- |
| `window.find(id)` | Requires a unique observed target. Errors list the registered paths. |
| `window.try_find(id)` | Returns `None` if the target is absent. Panics if the ID is ambiguous. |
| `window.within(id)` | Resolves a native GPUI identity scope, including an unobserved ancestor. |
| `click`, `right_click`, `double_click`, `hover` | Dispatch real pointer events at the target center. |
| `click_at(id, offset, cx)` | Measures the offset from the top left of the target bounds. |
| `scroll(id, delta, cx)` | Dispatches a GPUI `ScrollDelta` wheel event. |
| `drag_to(from_id, to_id, cx)` | Drags between target centers within the current scope. |
| `window.drag(from, to, cx)` | Drags between points in window coordinates. Use `bounds()` for precise positions or drags across scopes. |
| `press(key, cx)` | Sends named GPUI keys such as `backspace`, `escape`, or `secondary-a`. |
| `input(text, cx)` | Types Unicode characters into the focused control. Click the input first. |

GPUI IDs need only be unique within their native scope. If several controls
use the same local ID, qualify it with `window.within("dialog").find("name")`.
If a submenu also uses the ID `"popup-menu"`, save the outer scope before
opening the submenu. Then query descendants of that scope.

Scoped windows also support pointer operations, `press`, and `input`. The keyboard
helpers require observed focus inside the scope and recheck it between
characters. They don't focus the target or replace its value.

## Frames and async work

A snapshot owns a copy of the data from the last completed frame. It isn't a
live element. Interaction helpers refresh the frame, so fetch a new snapshot
after each interaction. After an external entity update, focus change, or
resize, call `window.render_frame(cx)` before querying.

Return from `update_window` so GPUI can process deferred actions, subscriptions,
and popup updates. Use `cx.run_until_parked()` to run queued work, or import
`TestAppContextExt` to wait for a condition with a timeout:

```rust
cx.wait_for(handle.into(), std::time::Duration::from_secs(1), |window, _| {
    window.try_find("dialog").is_none()
}).await;
```

Call `wait_for` outside the window update. It uses GPUI test time. Let queued
actions run before changing the input they validate. Otherwise an action can
read the new value instead of the one you meant to test.

Check the UI both before and after a timer expires. Advancing the test clock
won't finish an unsynced `Animation` because it uses wall-clock time. Use
reduced motion if available. Otherwise wait for the production animation to
finish before checking the final geometry. Set a timeout that fits the animation.

## Assertion boundaries

- `checked()`, `selected()`, `expanded()`, `value()`, and `label()` come from
  native accessibility properties. `None` means the property is unavailable.
  Masked inputs omit their values by design. Don't duplicate state for tests.
- `disabled()` currently reports `Some(true)` or `None`. To prove a control is
  enabled, perform the interaction and assert the result. Absence of a flag
  is not proof that the control accepts input.
- `focused()` checks the observed native focus scope. It panics if an element
  advertises `Action::Focus` but the test didn't observe a focus binding.
  Register the real binding. Controls without that action can still return
  `None`.
- Use `bounds()` to check containment, relative position, overlap, scrolling,
  and dragging. `visible()` checks geometry, clipping, and observed style.
  A visible control can still be obstructed. Only hit testing determines
  whether a click reaches it.
- Native properties can be wrong too. Pair them with real interactions,
  geometry, and the application result. A label is not rendered text, and a
  correct accessibility value does not establish correct pixels.
- These tests run in-process. Test the packaged app and full OS IME composition
  separately. Pixel comparisons require GPUI's separate renderer. On macOS,
  run the Kit's rendering tests with
  `cargo test -p sitka-gpui --features test-support --test rendering --locked`.

## Additional resources

- [UI integration tests for real Kit components](https://github.com/mesa-hills-research/gpui_kit/tree/main/crates/kit/tests)
  use the same setup.
- [Examples of entity and context tests](test-examples.md)
- [Reference for re-entrancy and property tests](test-reference.md)
