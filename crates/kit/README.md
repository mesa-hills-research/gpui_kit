# Sitka

Add one dependency to build desktop apps with GPUI:

```toml
[dependencies]
sitka-gpui = "0.10"
```

`sitka-gpui` depends on matching versions of the GPUI crates. Import GPUI with
`use sitka_gpui::*;` instead of adding a separate GPUI dependency. You can also
access each layer by name:

| Path                    | Crate                | Feature          |
| ----------------------- | -------------------- | ---------------- |
| `sitka_gpui::*`         | `gpui`               | always           |
| `sitka_gpui::platform`  | `gpui_platform`      | always           |
| `sitka_gpui::base`      | `gpui-base`          | always           |
| `sitka_gpui::component` | `gpui-component`     | `component` (on) |
| `sitka_gpui::assets`    | `sitka-gpui-assets`  | `assets` (on)    |
| `sitka_gpui::writing`   | `sitka-gpui-writing` | `writing`        |

`sitka_gpui::application()` opens the platform and `sitka_gpui::init()`
initializes the enabled layers:

```rust
use sitka_gpui::component::button::*;
use sitka_gpui::*;

struct Hello;

impl Render for Hello {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(Button::new("ok").primary().label("Let's Go!"))
    }
}

fn main() {
    sitka_gpui::application().run(|cx| {
        sitka_gpui::init(cx);
        sitka_gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
            .expect("failed to open window");
    });
}
```

The `inspector`, `decimal`, `tree-sitter`, `tree-sitter-languages`, and individual
`tree-sitter-<language>` features have the same names in `sitka-gpui` and `gpui-component`.
The independent `profiler` feature enables GPUI frame-event instrumentation. It's
off by default.

Enable `test-support` under `[dev-dependencies]` for GPUI's test harness, including
`#[sitka_gpui::test]`, `TestAppContext`, `VisualTestContext`, and native rendering support.
It also exposes the following UI test helpers:
`sitka_gpui::test::{TestWindowExt, TestAppContextExt, TestSupportExt, ElementSnapshot}`.
Use them to render real components in headless windows, simulate input, and check
state, focus, layout, and app callbacks. Snapshots read native accessibility properties
so you don't need to supply state manually.

`sitka_gpui::TestSupportExt` is available even without the feature. You can leave
`.test_support()` in production render chains because it returns the original element
in normal builds. See [UI integration testing](TESTING.md).
