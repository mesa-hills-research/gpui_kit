//! A command palette with a search field above a filtered list of commands. It
//! supports groups, keybinding hints for actions, and keyboard navigation.
//!
//! [`Command`] defines the entries and how to render them. [`CommandState`]
//! tracks the query, focus, selection, and scroll position.
#[allow(clippy::module_inception)]
mod command;
mod item;
mod state;

pub use command::Command;
pub use item::{CommandEntry, CommandGroup, CommandItem};
pub use state::CommandState;

pub(crate) use state::init;
