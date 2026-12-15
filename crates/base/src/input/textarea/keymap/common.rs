//! All schemes share these keys for text editing. The arrows, Home, End, Page
//! Up, and Page Down move the caret. Hold Shift to select. Backspace, Delete,
//! Enter, Tab, and Escape also have the same meaning across schemes.

use gpui::KeyBinding;

use super::{KeymapPlatform, bind};
use crate::actions::{SelectDown, SelectLeft, SelectRight, SelectUp};
use crate::input::{
    Backspace, Delete, Enter, Escape, IndentInline, MoveDown, MoveEnd, MoveHome, MoveLeft,
    MovePageDown, MovePageUp, MoveRight, MoveUp, OutdentInline, SelectToEndOfLine,
    SelectToStartOfLine, ShowContextMenu,
};

/// The shared keys on `platform`, bound in `context`. They differ only in
/// the modifier of the secondary Enter, Cmd on macOS and Ctrl elsewhere.
///
/// A scheme puts them in its table with its own context, or in a narrower one
/// such as Vim's insert mode.
pub(super) fn bindings(platform: KeymapPlatform, context: &str) -> Vec<KeyBinding> {
    vec![
        bind("backspace", Backspace, context),
        bind("shift-backspace", Backspace, context),
        bind("delete", Delete, context),
        bind("shift-delete", Delete, context),
        bind(
            "enter",
            Enter {
                secondary: false,
                shift: false,
            },
            context,
        ),
        bind(
            "shift-enter",
            Enter {
                secondary: false,
                shift: true,
            },
            context,
        ),
        bind(
            &format!("{}-enter", platform.primary()),
            Enter {
                secondary: true,
                shift: false,
            },
            context,
        ),
        bind("escape", Escape, context),
        bind("shift-f10", ShowContextMenu, context),
        bind("menu", ShowContextMenu, context),
        bind("up", MoveUp, context),
        bind("down", MoveDown, context),
        bind("left", MoveLeft, context),
        bind("right", MoveRight, context),
        bind("pageup", MovePageUp, context),
        bind("pagedown", MovePageDown, context),
        bind("tab", IndentInline, context),
        bind("shift-tab", OutdentInline, context),
        bind("shift-left", SelectLeft, context),
        bind("shift-right", SelectRight, context),
        bind("shift-up", SelectUp, context),
        bind("shift-down", SelectDown, context),
        bind("home", MoveHome, context),
        bind("end", MoveEnd, context),
        bind("shift-home", SelectToStartOfLine, context),
        bind("shift-end", SelectToEndOfLine, context),
    ]
}
