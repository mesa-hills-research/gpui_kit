//! Bindings for images and editors. The chart module registers concrete chart
//! types separately. `Plot` is a Rust painting trait, not a constructor.

pub(super) use super::support::bool_method;

mod editor;
mod image;

use gpui_shell::{ComponentRegistry, RegistryError};

pub(super) fn register(registry: &mut ComponentRegistry) -> Result<(), RegistryError> {
    image::register(registry)?;
    editor::register(registry)?;
    Ok(())
}
