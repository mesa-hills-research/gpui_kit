# GPUI Kit

Add one dependency to build desktop apps with GPUI:

```toml
[dependencies]
mhr-gpui-kit = "0.8"
```

`mhr-gpui-kit` depends on matching versions of the GPUI crates. Import GPUI with
`use gpui_kit::*;` instead of adding a separate GPUI dependency. You can also
access each layer by name:

| Path                  | Crate              | Feature          |
| --------------------- | ------------------ | ---------------- |
| `gpui_kit::*`         | `gpui`             | always           |
| `gpui_kit::platform`  | `gpui_platform`    | always           |
| `gpui_kit::base`      | `gpui-base`        | always           |
| `gpui_kit::component` | `gpui-component`   | `component` (on) |
| `gpui_kit::assets`    | `gpui-kit-assets`  | `assets` (on)    |
| `gpui_kit::writing`   | `gpui-kit-writing` | `writing`        |

`gpui_kit::application()` opens the platform and `gpui_kit::init()`
initializes the enabled layers:

```rust
use gpui_kit::component::button::*;
use gpui_kit::*;

struct Hello;

impl Render for Hello {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(Button::new("ok").primary().label("Let's Go!"))
    }
}

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
            .expect("failed to open window");
    });
}
```

The `inspector`, `decimal`, `tree-sitter`, `tree-sitter-languages`, and individual
`tree-sitter-<language>` features have the same names in `gpui-kit` and `gpui-component`.
The independent `profiler` feature enables GPUI frame-event instrumentation. It's
off by default.

Enable `test-support` under `[dev-dependencies]` for GPUI's test harness, including
`#[gpui_kit::test]`, `TestAppContext`, `VisualTestContext`, and native rendering support.
It also exposes the following UI test helpers:
`gpui_kit::test::{TestWindowExt, TestAppContextExt, TestSupportExt, ElementSnapshot}`.
Use them to render real components in headless windows, simulate input, and check
state, focus, layout, and app callbacks. Snapshots read native accessibility properties
so you don't need to supply state manually.

`gpui_kit::TestSupportExt` is available even without the feature. You can leave
`.test_support()` in production render chains because it returns the original element
in normal builds. See [UI integration testing](TESTING.md).
