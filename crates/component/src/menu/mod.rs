use gpui::App;

mod app_menu_bar;
mod context_menu;
mod dropdown_menu;
mod menu_behavior;
mod menu_highlight;
mod menu_item;
mod popup_menu;

pub use app_menu_bar::{AltTap, AppMenuBar, FocusAppMenuBar};
pub use context_menu::{ContextMenu, ContextMenuExt, ContextMenuState};
pub use dropdown_menu::DropdownMenu;
pub use popup_menu::{PopupMenu, PopupMenuItem};

pub(crate) fn init(cx: &mut App) {
    app_menu_bar::init(cx);
    popup_menu::init(cx);
}
