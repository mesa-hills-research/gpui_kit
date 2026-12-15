# mhr-gpui-kit-base

[![Crates.io](https://img.shields.io/crates/v/mhr-gpui-kit-base.svg)](https://crates.io/crates/mhr-gpui-kit-base)
[![Documentation](https://docs.rs/mhr-gpui-kit-base/badge.svg)](https://docs.rs/mhr-gpui-kit-base)
[![License](https://img.shields.io/crates/l/mhr-gpui-kit-base.svg)](../../LICENSE-APACHE)

Use `gpui-base` to build your own design system with [GPUI Kit](https://github.com/mesa-hills-research/gpui_kit), a Rust desktop framework built on GPUI. The crate provides interaction behavior, focus management, accessibility semantics, animation, virtual lists, and theme tokens. Your app controls the visual style.

Choose [`gpui-component`](https://crates.io/crates/mhr-gpui-kit-component) for ready-to-use styled components. Choose `gpui-base` to maintain your own component source and styles while sharing stable behavior.

## Where Base Fits in GPUI Kit

GPUI Kit provides two layers you can use directly:

```text
application
├── gpui-component     Complete, styled framework experience
└── custom UI          Application-owned design system
         └── gpui-base Interaction, state, and infrastructure (this crate)
```

Higher layers depend on Base. Base doesn't depend on `gpui-component`. Existing apps can keep using `gpui-component`. A direct dependency on Base is necessary only for custom components or a design system.

## Relationship to the shadcn Ecosystem

GPUI Kit uses a similar structure to [shadcn](https://ui.shadcn.com):

| GPUI ecosystem                       | shadcn ecosystem               |
| ------------------------------------ | ------------------------------ |
| GPUI                                 | HTML + Tailwind CSS            |
| `gpui-base`                          | [Base UI](https://base-ui.com) |
| `gpui-component`                     | shadcn                         |
| `crates/component` in GPUI Kit       | shadcn's default UI            |

## Design Principles

- Base handles clicks, keyboard activation, controlled state, focus, accessibility roles, and shared infrastructure.
- The app or a higher-level component defines layout, size, color, spacing, corner radius, borders, shadows, variants, and animation.
- Themes favor semantic tokens like `primary`, `surface`, and `destructive` over component-specific fields.
- Controls implement GPUI interfaces like `Styled` and `ParentElement` so you can use the GPUI builder API.

The Base API guarantees that controls start unstyled. For example, `Button::new("save")` has no default padding, background, radius, or size.

## Installation

Add `mhr-gpui-kit` to pin the GPUI crates used to build `gpui-base`. The kit
re-exports them as `gpui_kit::gpui` and `gpui_kit::platform`. Base is always
available as `gpui_kit::base`. Disable the default features to skip the styled
layers:

```toml
[dependencies]
mhr-gpui-kit = { version = "0.8", default-features = false }
```

If Cargo reports incompatible GPUI types, check whether your application pulls
GPUI in from somewhere other than `mhr-gpui-kit`.

### Optional Features

| Feature     | Enabled by default | Purpose                                                    |
| ----------- | ------------------ | ---------------------------------------------------------- |
| `inspector` | No                 | Enables inspector support in both `gpui` and `gpui_macros` |

## Initialization

Call `gpui_kit::base::init(cx)` once before creating windows or using Base controls. It installs the global theme and focus trap support.

```rust
use gpui_kit::*;

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::base::init(cx);

        // Create windows and views after initialization.
    });
}
```

If your app calls `gpui_kit::init(cx)`, skip `gpui_kit::base::init(cx)`. The kit already initializes Base.

## Quick Start

Foundation controls can be styled and given children like ordinary GPUI elements:

```rust
use gpui_kit::prelude::*;
use gpui_kit::{Context, IntoElement, Render, Window, px, rgb};
use gpui_kit::base::Button;

struct SaveButton;

impl Render for SaveButton {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Button::new("save")
            .px_3()
            .py_2()
            .rounded(px(6.))
            .bg(rgb(0x2563eb))
            .text_color(rgb(0xffffff))
            .accessibility_label("Save document")
            .on_click(|_, _, _| println!("save"))
            .child("Save")
    }
}
```

Keep each `ElementId` stable within a view so GPUI can preserve focus and element state. `Button` handles pointer, Enter, and Space activation through the same code. Use `disabled` and `selected` for semantic state and `tab_index` and `tab_stop` for focus traversal.

### Controlled State

`Checkbox`, `Radio`, `Switch`, and `Toggle` are controlled components. Their callbacks report the next value. Update your app state and pass the value back on the next render:

```rust
use gpui_kit::prelude::*;
use gpui_kit::{Context, IntoElement, Render, Window};
use gpui_kit::base::{Checkbox, CheckboxIndicator};

struct Settings {
    telemetry: bool,
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let checked = self.telemetry;
        let settings = cx.entity().downgrade();

        Checkbox::new("telemetry")
            .checked(checked)
            .accessibility_label("Send anonymous usage data")
            .on_change(move |state, _, cx| {
                _ = settings.update(cx, |this, cx| {
                    this.telemetry = state == gpui_kit::base::CheckboxState::Checked;
                    cx.notify();
                });
            })
            .child(
                CheckboxIndicator::new()
                    .checked(checked)
                    .child(if checked { "✓" } else { "" }),
            )
            .child("Send anonymous usage data")
    }
}
```

The caller also defines how semantic states look. For example:

```rust
Button::new("menu-trigger")
    .selected(menu_open)
    .disabled(is_busy)
    .styles(|styles| {
        styles
            .selected(|style| style.bg(rgb(0xe2e8f0)))
            .disabled(|style| style.opacity(0.5))
    })
    .child("Menu")
```

Use semantic styles for states like checked, pressed, selected, indeterminate, and disabled. Every control applies styles in this order:

1. Styles set directly in the builder chain
2. State styles like `checked`, `pressed`, `selected`, or `focused`
3. `disabled`

GPUI applies `hover`, `active`, and `focus_visible` over the base style. Semantic state styles work the same way. Each state overrides only the fields it sets, so unrelated builder styles stay intact. The state style applies after the builder style. To give a builder style the highest priority for that state, set it again inside the state:

```rust
Button::new("save")
    .bg(brand)
    .styles(|styles| styles.disabled(|style| style.opacity(0.5).bg(brand)))
```

Base controls cannot suppress `hover` or `active` styles while disabled, because GPUI does not expose those refinements. Guard them at the call site with `when(!disabled, ..)`.

## Capability Overview

### Unstyled Controls

| API                                      | Behavior provided                                                                                     |
| ---------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `Button`                                 | Click and keyboard activation, focus, disabled and selected states, and the Button accessibility role |
| `Checkbox` / `CheckboxIndicator`         | Checked, unchecked, and indeterminate states with corresponding accessibility semantics               |
| `Radio` / `RadioGroup`                   | Radio activation, focus, and a grouping container                                                     |
| `Switch` / `SwitchTrack` / `SwitchThumb` | A controlled switch with independently styled track and thumb parts                                   |
| `Toggle` / `ToggleGroup`                 | A controlled pressed state and grouping container                                                     |
| `Link`                                   | Link semantics and activation with an application-provided `open_with` navigation strategy            |
| `Table` and semantic table parts         | Table, row-group, row, column-header, cell roles, and accessibility indices without layout or styling |
| `Toast` / `ToastStack` / `ToastManager`  | Alert semantics, lifecycle, timers, limits, measured stack geometry, and interaction-aware motion     |

Base doesn't open URLs itself. Your app can use the same `Link` for internal routing, an embedded web view, or the system browser.

### Text Editing

Each text field exposes only the editing features it needs:

| Control                                                                                     | State           | Use                                                                                       |
| ------------------------------------------------------------------------------------------- | --------------- | ----------------------------------------------------------------------------------------- |
| [`Input`](https://docs.rs/mhr-gpui-kit-base/latest/gpui_base/input/struct.Input.html)       | `InputState`    | Single-line values, masking, validation, and number stepping                              |
| [`Textarea`](https://docs.rs/mhr-gpui-kit-base/latest/gpui_base/input/struct.Textarea.html) | `TextareaState` | Ordinary multi-line text, fixed rows, wrapping, and auto-grow                             |
| [`Editor`](https://docs.rs/mhr-gpui-kit-base/latest/gpui_base/input/struct.Editor.html)     | `EditorState`   | Source code, highlighting, gutter, folding, decorations, diagnostics, and LSP integration |

All three controls share the internal `InputBaseState` editing engine. Create
the state for the control you need rather than configuring modes on the engine.

### Focus and Interaction

- `FocusTrapElement` turns an interactive element into a focus trap. Tab and Shift-Tab cycle within the container.
- `active_focus_trap` returns the active focus trap for a window.
- `InteractiveElementExt` adds interaction helpers to GPUI interactive elements.
- `ElementExt` adds post-layout, prepaint observation to parent elements.
- `FocusableExt` draws a focus ring using the application theme.

### Scrolling and Large Data Sets

- `Scrollbar` supports `ScrollHandle`, `UniformListScrollHandle`, `ListState`, and `VirtualListScrollHandle`. It can scroll vertically, horizontally, or on both axes.
- `ScrollbarMode` controls when a scrollbar is visible.
- `v_virtual_list` and `h_virtual_list` render only the visible range while allowing every item to have a different size.
- `VirtualListScrollHandle` reads or updates a virtual list's scroll position.
- `AutoScroll` provides timer-based edge scrolling during drag interactions.

Unlike GPUI's `uniform_list`, a virtual list can display rows or columns of different sizes. Supply each item's height for a vertical list or its width for a horizontal list.

### Animation

`gpui-base` provides two animation APIs:

- Prefer `motion::transition` to animate a value. Choose the property to animate. The API supports duration, delay, custom easing, smooth reversals when the target changes, and reduced-motion preferences.
- The legacy `animation::Transition` API combines fade, slide, and size effects on elements.

Base controls don't animate automatically. Your app chooses which properties to animate and when.

See the [`motion` module](https://docs.rs/mhr-gpui-kit-base/latest/gpui_base/motion/index.html). To run the six interactive demos:

```bash
cargo run -p gpui-base-examples --bin motion
```

### Themes and Styles

- `Theme` stores base-layer global configuration, including semantic tokens and scrollbar defaults.
- `SemanticThemeTokens` contains `colors`, `radius`, `spacing`, `typography`, and `shadow` scales.
- `StateStyle` is a semantic-state style builder compatible with fluent helpers such as `when` and `when_some`.
- `StyledExt` provides common helpers for horizontal and vertical flex layouts, margins and padding, font weights, focus styling, and debug outlines.
- `h_flex`, `v_flex`, and `box_shadow` are common element and style constructors.

The global base theme can be customized after initialization:

```rust
use gpui_kit::{px, rgb};
use gpui_kit::base::Theme;

let theme = Theme::global_mut(cx);
theme.tokens.colors.primary = rgb(0x2563eb).into();
theme.tokens.radius.md = px(8.);
```

Tokens describe the purpose of each style. Base controls stay unstyled until your components read and apply the tokens.

### General Data and Layout Utilities

| API                               | Purpose                                                                 |
| --------------------------------- | ----------------------------------------------------------------------- |
| `History`                         | Browser-style navigation trail with back and forward entries            |
| `UndoHistory`                     | Grouped undo and redo transactions                                      |
| `SliderState`                     | Single or range values, linear or logarithmic scales, and slider events |
| `IndexPath`                       | A section, row, and column index path                                   |
| `Placement` / `Side`              | Placement and layout direction descriptions                             |
| `AxisExt` / `LengthExt` / `Edges` | GPUI geometry extensions and serializable edges                         |

## Relationship to gpui-component

You can use both crates in one app:

|                      | `gpui-base`                                                      | `gpui-component`                                           |
| -------------------- | ---------------------------------------------------------------- | ---------------------------------------------------------- |
| Role                 | Behavior and infrastructure                                      | Complete UI component library                              |
| Default presentation | None                                                             | Included                                                   |
| Visual style owner   | Application                                                      | Component library, customizable through its Theme and APIs |
| Best suited for      | Custom design systems, registry components, and foundation reuse | Building complete desktop applications quickly             |
| Initialization       | `gpui_kit::base::init(cx)`                                       | `gpui_kit::init(cx)`, which includes base initialization   |

Changing imports alone won't migrate an app from `gpui-component`. For example, `gpui_kit::component::button::Button` comes fully styled. With `gpui_kit::base::Button` you supply the children and all styles.

## Platform Support

Platform support follows GPUI and GPUI Kit:

- macOS on Apple Silicon and Intel
- Linux on x86_64
- Windows on x86_64
- WebAssembly support depends on the APIs in use and the GPUI Web runtime

## Development and Verification

Run these commands from the GPUI Kit repository root:

```bash
cargo check -p mhr-gpui-kit-base

cargo test -p mhr-gpui-kit-base

cargo fmt --check

cargo clippy -p mhr-gpui-kit-base -- --deny warnings
```

[Architecture](../../docs/ARCHITECTURE.md) describes how the modules fit together.
[Styling and Motion](../../docs/STYLING-AND-MOTION.md) defines the style and motion
contracts.

## Related Resources

- [GPUI Kit repository](https://github.com/mesa-hills-research/gpui_kit)
- [`mhr-gpui-kit-component` crate](https://crates.io/crates/mhr-gpui-kit-component)
- [`mhr-gpui-kit-base` API documentation](https://docs.rs/mhr-gpui-kit-base)
- [Contributing guide](../../CONTRIBUTING.md)

## License

Apache-2.0. See [`../../LICENSE-APACHE`](../../LICENSE-APACHE).
