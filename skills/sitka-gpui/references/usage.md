# Using Sitka

[Setup](#setup) · [Component types](#component-types) · [Common components](#common-components) · [Theming](#theming) · [Layout helpers](#layout-helpers) · [Overlay layers](#overlay-layers-dialogs-sheets-notifications) · [Shared traits](#shared-traits)

## Setup

See the [tested application recipe](recipes.md) for a complete example and the command to check it. Store subscription handles on the owning view. A handle stored only in a constructor's local variable is dropped when the constructor returns.

### 1. Cargo.toml

```toml
[dependencies]
# Includes GPUI, platform support, Base, Component, and the default icons.
# Shell is a separate host dependency.
sitka-gpui = "0.10"
```

### 2. Initialization

```rust
fn main() {
    sitka_gpui::application()
        .with_assets(sitka_gpui::assets::Assets)
        .run(move |cx| {
            sitka_gpui::init(cx); // Call this first.

            // Root enables dialogs, sheets, notifications, tooltips, and menus.
            sitka_gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| MyApp))
                .expect("Failed to open window");
        });
}
```

Use `sitka_gpui::open_window` for application windows. It mounts `Root` as the window's root view.

---

## Component Types

### Stateless (most components)

Build these components directly in `render` without storing state:

```rust
use sitka_gpui::component::button::{Button, ButtonVariants};

impl Render for MyView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Button::new("btn").primary().label("Submit")
            .on_click(|_, _, _| println!("clicked"))
    }
}
```

### Stateful (Input, Select, Combobox, etc.)

Store an `Entity<State>` in the view:

```rust
use sitka_gpui::component::input::{Input, InputState};

struct MyView {
    name: Entity<InputState>,
}

impl MyView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            name: cx.new(|cx| InputState::new(window, cx).placeholder("Your name")),
        }
    }
}

impl Render for MyView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Input::new(&self.name)
    }
}
```

---

## Common Components

### Button

```rust
use sitka_gpui::component::button::{Button, ButtonGroup, ButtonVariants};

// Variants
Button::new("btn").label("Default")
Button::new("btn").primary().label("Primary")
Button::new("btn").danger().label("Delete")
Button::new("btn").warning().label("Warning")
Button::new("btn").success().label("Success")
Button::new("btn").ghost().label("Ghost")
Button::new("btn").link().label("Link")

// States
Button::new("btn").label("Text").disabled(true)
Button::new("btn").label("Text").loading(true)
Button::new("btn").label("Text").selected(true)

// With icon
Button::new("btn").icon(IconName::Plus).label("Add")

// Sizes
Button::new("btn").xsmall().label("XS")
Button::new("btn").small().label("S")
Button::new("btn").large().label("L")

// Group
ButtonGroup::new("group")
    .child(Button::new("a").label("A"))
    .child(Button::new("b").label("B"))
    .on_click(|indices, _, _| { /* selected indices */ })
```

### Input

```rust
use sitka_gpui::component::input::{Input, InputState};

// Create the state once in the constructor or initializer.
let input = cx.new(|cx| InputState::new(window, cx)
    .placeholder("Enter text...")
    .default_value("Hello")
);

// Render
Input::new(&input)
Input::new(&input).cleanable(true)           // clear button
Input::new(&input).disabled(true)
Input::new(&input).prefix(Icon::new(IconName::Search).small())
Input::new(&input).suffix(Button::new("b").ghost().icon(IconName::Close).xsmall())
Input::new(&input).content_type(InputContentType::Password)
Input::new(&input).mask_toggle()             // password reveal toggle
Input::new(&input).appearance(false)         // hide the default border and background

let value = input.read(cx).value();

// Keep this subscription in the owning view (for example, `_subscriptions`).
self._subscriptions.push(cx.subscribe_in(&input, window, |view, state, event, window, cx| {
    match event {
        InputEvent::Change => { let v = state.read(cx).value(); }
        InputEvent::PressEnter { .. } => { /* submit */ }
        InputEvent::Focus | InputEvent::Blur => {}
    }
}));
```

### Select

```rust
use sitka_gpui::component::select::{Select, SelectState};

// Simple string list
let state = cx.new(|cx| {
    SelectState::new(vec!["Apple", "Orange", "Banana"], Some(IndexPath::default()), window, cx)
});

// Render
Select::new(&state)
Select::new(&state).placeholder("Pick one")

let selected = state.read(cx).selected_value();
```

### Checkbox / Switch / Radio

```rust
use sitka_gpui::component::{checkbox::Checkbox, switch::Switch};

// Stateless (controlled)
Checkbox::new("cb").checked(self.checked)
    .on_change(cx.listener(|this, checked, _, cx| {
        this.checked = *checked;
        cx.notify();
    }))

Switch::new("sw").checked(self.enabled)
    .on_change(cx.listener(|this, checked, _, cx| {
        this.enabled = *checked;
        cx.notify();
    }))
```

### Icon

```rust
use sitka_gpui::component::{Icon, IconName};

Icon::new(IconName::Check)
Icon::new(IconName::Search).small()
Icon::new(IconName::Plus).large().text_color(cx.theme().primary)
```

### Dialog

```rust
use sitka_gpui::component::dialog::{Dialog, DialogAction, DialogClose, DialogFooter};

// Pass an element to footer, not a closure. DialogClose dismisses the dialog.
window.open_dialog(cx, |dialog, _, _| {
    dialog
        .title("Export Report")
        .child("Choose a destination for the exported file.")
        .footer(
            DialogFooter::new()
                .gap_2()
                .child(DialogClose::new().child(
                    Button::new("cancel").label("Cancel").outline(),
                ))
                .child(DialogAction::new().child(
                    Button::new("export").label("Export").primary(),
                )),
        )
});
```

### AlertDialog

Use `AlertDialog` instead of `Dialog` to confirm a consequential action.
It has no close button, and clicking the overlay won't dismiss it. Name the
object in the title and the result on the confirmation button. Follow the
Design Guides for wording.

```rust
use sitka_gpui::component::button::ButtonVariant;

window.open_alert_dialog(cx, |alert, _, _| {
    alert
        .title("Remove “Roadmap”?")
        .description("Files on disk aren’t deleted.")
        .confirm()
        .ok_text("Remove")
        .ok_variant(ButtonVariant::Danger)
        .on_ok(|_, _, _| true)
});
```

Pass a single `DialogButtonProps` value to `button_props` to set the same
properties. Only the fields you supply override earlier settings. This
preserves `confirm` and earlier callbacks unless you override them.

### Notification

```rust
// Simple string message
window.push_notification("Saved successfully!", cx);

// With type variant
window.push_notification(
    Notification::info("File uploaded").title("Upload complete"),
    cx,
);
```

### Tabs

```rust
use sitka_gpui::component::tab::{Tab, TabBar};

TabBar::new("tabs")
    .child(Tab::new().child("Overview"))
    .child(Tab::new().child("Settings"))
    .child(Tab::new().child("Logs"))
```

### Tooltip

```rust
// Add .tooltip() to an element with an ID.
div()
    .id("my-btn")
    .tooltip(|window, cx| Tooltip::new("Delete item").build(window, cx))
    .child("Delete")

// A Button accepts the tooltip text directly.
Button::new("btn").icon(IconName::Delete).tooltip("Delete")
```

### Form

```rust
use sitka_gpui::component::form::{v_form, h_form, field};

// Vertical form
v_form()
    .child(field().label("Name").child(Input::new(&self.name)))
    .child(field().label("Email").child(Input::new(&self.email)))
    .footer(Button::new("submit").primary().label("Submit"))

// Horizontal label alignment
h_form()
    .child(field().label("Username").child(Input::new(&self.username)))
```

### List (searchable, virtualized)

```rust
use sitka_gpui::component::list::{List, ListState, ListDelegate, ListItem, ListEvent};

// Implement ListDelegate for your data type before creating the state.
let list_state = cx.new(|cx| ListState::new(MyDelegate::new(), window, cx));

// Render
List::new(&list_state)
// Keep this subscription alongside list_state in the owning view.
self._subscriptions.push(cx.subscribe(&list_state, |this, _, event, cx| {
    if let ListEvent::Select(index_path) = event {
        // handle selection
    }
}));
```

---

## Theming

```rust
use sitka_gpui::component::ActiveTheme as _;

// Access colors
cx.theme().primary
cx.theme().background
cx.theme().foreground
cx.theme().border
cx.theme().popover
cx.theme().muted
cx.theme().danger

// Use in styles
div()
    .bg(cx.theme().popover)
    .text_color(cx.theme().foreground)
    .border_color(cx.theme().border)
```

### Switch Theme

```rust
use sitka_gpui::component::{Theme, ThemeMode};

// Load the theme registered for dark mode.
Theme::change(ThemeMode::Dark, None, cx);
// Or switch modes as part of a larger edit.
Theme::update(cx, |theme| theme.mode = ThemeMode::Dark);

// Load a named theme
Theme::update(cx, |theme| theme.apply_config(&theme_config));

// update keeps colors, tokens, and the Base theme in sync.
Theme::update(cx, |theme| theme.radius = px(8.));
```

---

## Layout Helpers

`sitka_gpui::component` adds layout helpers to GPUI:

```rust
h_flex()    // div().flex().flex_row().items_center()
v_flex()    // div().flex().flex_col()

// Common patterns
h_flex().gap_2().items_center()
    .child(Icon::new(IconName::User))
    .child(sitka_gpui::component::label::Label::new("Username"))

v_flex().gap_4().p_4()
    .child(Input::new(&self.name))
    .child(Input::new(&self.email))
    .child(Button::new("submit").primary().label("Submit"))
```

---

## Overlay Layers (Dialogs, Sheets, Notifications)

`sitka_gpui::open_window` returns `Result<(AnyWindowHandle, Entity<V>)>`. The window's `Root` always renders dialogs, sheets, and notifications above the view. You can call `window.open_dialog(..)` without mounting a layer yourself. When upgrading to 0.7.0, delete calls to the removed `Root::render_*_layer` methods.

The application defines quit and close-window actions, key bindings, and confirmation flows. For a complete tested example, see [`examples/ai_recipes/src/bootstrap.rs`](../../../examples/ai_recipes/src/bootstrap.rs).

---

## Shared Traits

Builder methods return the component so you can chain calls. Constructors vary by [component family](conventions.md). Controls take a stable ID, retained controls take state, and compound parts may take no arguments.

- `Sizable`: `.xsmall()` / `.small()` / `.medium()` (default) / `.large()`
- `Disableable`: `.disabled(bool)`
- `Selectable`: `.selected(bool)`
- `Styled`: any GPUI style methods (`.w()`, `.bg()`, `.p_2()`, etc.)

For other components, read the module in the
[`sitka-gpui-component` docs](https://docs.rs/sitka-gpui-component) or its
source. Also read the gallery page under `crates/story/src/stories/` in the
[repository](https://github.com/mesa-hills-research/gpui_kit).
