//! `Scroll` and `Scrollbar` share a retained `gpui::ScrollHandle`.
//!
//! `Scroll` wraps the behavior of `ScrollableElement`. The extension trait itself
//! has no constructor. `Scrollbar` renders the native Base element.

mod scroll;

use gpui_shell::{ComponentRegistry, RegistryError};

pub(super) fn register(registry: &mut ComponentRegistry) -> Result<(), RegistryError> {
    scroll::register(registry)
}

#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use scroll::test_probe;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_bounded_to_capability_and_real_surfaces() {
        let mut registry = ComponentRegistry::new(
            gpui_shell::COMPONENT_REGISTRY_API_VERSION,
            gpui_shell::DEFAULT_COMPONENT_MODULE,
        )
        .unwrap();
        register(&mut registry).unwrap();
        let frozen = registry.freeze().unwrap();
        assert_eq!(
            frozen
                .states()
                .map(|state| state.export())
                .collect::<Vec<_>>(),
            ["ScrollbarHandle"]
        );
        assert_eq!(
            frozen
                .descriptors()
                .map(|item| item.name())
                .collect::<Vec<_>>(),
            ["Scroll", "Scrollbar"]
        );
    }
}
