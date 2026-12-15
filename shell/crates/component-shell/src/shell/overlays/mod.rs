//! Bindings for popovers, hover cards, and dropdown menus.
//!
//! `Popover` and `HoverCard` build content after materialization, so their slot
//! factories must support repeated calls. `DropdownMenu` builds a native popup
//! from item labels and callbacks without exposing a delegate or menu tree.
//!
//! The window effects module opens dialogs, alert dialogs, and sheets on click.
//! Opening them during materialization would repeat the effect on every render.
//! The lifecycle module registers `Tooltip`.

use gpui_shell::{ComponentRegistry, RegistryError};

pub(super) fn register(registry: &mut ComponentRegistry) -> Result<(), RegistryError> {
    hover_card::register(registry)?;
    popover::register(registry)?;
    dropdown_menu::register(registry)
}

mod dropdown_menu;
mod hover_card;
mod popover;
