//! The `Tree` binding accepts typed children. Separate modules register
//! `List`, `DataTable`, `Select`, and `Combobox` with delegates and lazy renderers.
//! `Select` and `Combobox` use the searchable list internally for lookup,
//! search, and selection. It has no standalone view.
//!
//! The shell exposes `VirtualList` through `gpui-base` rather than this registry.

pub(super) use super::support::{bool_method, require_child};

pub(super) use super::typed_child::{Carrier, take};

mod tree;
use gpui_shell::{ComponentRegistry, RegistryError};
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use tree::test_probe;
pub(super) fn register(registry: &mut ComponentRegistry) -> Result<(), RegistryError> {
    tree::register(registry)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_is_only_honest_tree_surface() {
        let mut r = ComponentRegistry::new(
            gpui_shell::COMPONENT_REGISTRY_API_VERSION,
            gpui_shell::DEFAULT_COMPONENT_MODULE,
        )
        .unwrap();
        register(&mut r).unwrap();
        assert_eq!(
            r.freeze()
                .unwrap()
                .descriptors()
                .map(|d| d.name())
                .collect::<Vec<_>>(),
            ["TreeItem", "Tree"]
        );
    }
}
