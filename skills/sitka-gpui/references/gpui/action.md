# Actions & Keybindings

[Overview](#overview) · [Quick Start](#quick-start) · [Key Formats](#key-formats) · [Menu Bar Shortcuts](#menu-bar-shortcuts) · [Action Naming](#action-naming) · [Context-Aware Bindings](#context-aware-bindings) · [Best Practices](#best-practices)

## Overview

Declare an action with `actions!` or `#[derive(Action)]`. Bind a key to it with `cx.bind_keys()` and register the handler on an element with `.on_action()`. Use `.key_context()` to limit where a binding applies.

## Quick Start

### Simple Actions

```rust
use sitka_gpui::actions;

actions!(editor, [MoveUp, MoveDown, Save, Quit]);

const CONTEXT: &str = "Editor";

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", MoveUp, Some(CONTEXT)),
        KeyBinding::new("down", MoveDown, Some(CONTEXT)),
        KeyBinding::new("cmd-s", Save, Some(CONTEXT)),
        KeyBinding::new("cmd-q", Quit, Some(CONTEXT)),
    ]);
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::save))
    }
}

impl Editor {
    fn move_up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<Self>) {
        // Handle move up
        cx.notify();
    }

    fn move_down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        // Save logic
        cx.notify();
    }
}
```

### Actions with Parameters

```rust
#[derive(Clone, PartialEq, Action, Deserialize, schemars::JsonSchema)]
#[action(namespace = editor)]
pub struct InsertText {
    pub text: String,
}

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = editor, no_json)]
pub struct Digit(pub u8);

cx.bind_keys([
    KeyBinding::new("0", Digit(0), Some(CONTEXT)),
    KeyBinding::new("1", Digit(1), Some(CONTEXT)),
    // ...
]);

impl Editor {
    fn on_digit(&mut self, action: &Digit, _: &mut Window, cx: &mut Context<Self>) {
        self.insert_digit(action.0, cx);
    }
}
```

## Key Formats

```rust
// Modifiers
"cmd-s"         // Command on macOS, the Windows key on Windows, or Super on Linux
"secondary-s"   // Command (macOS) / Ctrl (Windows/Linux)
"ctrl-c"        // Control
"alt-f"         // Alt
"shift-tab"     // Shift
"cmd-ctrl-f"    // Multiple modifiers

// Keys
"a-z", "0-9"    // Letters and numbers
"f1-f12"        // Function keys
"up", "down", "left", "right"
"enter", "escape", "space", "tab"
"backspace", "delete"
"-", "=", "[", "]", etc.  // Special characters
```

## Menu Bar Shortcuts

Bind keys before you call `cx.set_menus`. It copies shortcuts from the current
keymap into the native menu. If you bind a key later, the menu item won't show
the shortcut or respond to it until you rebuild the menu. GPUI provides no
event to trigger the rebuild.

```rust
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-n", NewChat, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-q", Quit, None),
    ]);

    cx.set_menus(vec![Menu {
        name: "File".into(),
        disabled: false,
        items: vec![
            MenuItem::action("New Chat", NewChat),
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Quit", Quit),
        ],
    }]);
}
```

Call `cx.set_menus` again whenever bindings or labels change. For example,
rebuild the menu after loading a user's keymap or switching to a locale that
changes item names.

For `Undo`, `Redo`, `Cut`, `Copy`, and `Paste`, give the item an `OsAction`.
The platform forwards it to the focused text control, so you don't need your
own `on_action` handler.

## Action Naming

Prefer a verb followed by a noun. `Save` is a common exception:

```rust
actions!([
    OpenFile,
    CloseWindow,
    ToggleSidebar,
    Save,
]);
```

## Context-Aware Bindings

```rust
const EDITOR_CONTEXT: &str = "Editor";
const MODAL_CONTEXT: &str = "Modal";

// Same key, different contexts
cx.bind_keys([
    KeyBinding::new("escape", CloseModal, Some(MODAL_CONTEXT)),
    KeyBinding::new("escape", ClearSelection, Some(EDITOR_CONTEXT)),
]);

div()
    .key_context(EDITOR_CONTEXT)
    .child(editor_content)
```

## Best Practices

### Set a Key Context

```rust
div()
    .key_context("MyComponent")
    .on_action(cx.listener(Self::handle))
```

### Name Actions Clearly

```rust
actions!([
    SaveDocument,
    CloseTab,
    TogglePreview,
]);
```

### Handle Actions with Listeners

```rust
// Name the handler after the action.
impl MyComponent {
    fn on_action_save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        // Handle save
        cx.notify();
    }
}

div().on_action(cx.listener(Self::on_action_save))
```

