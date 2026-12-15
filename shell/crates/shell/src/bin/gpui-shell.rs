//! The `gpui-shell` command uses an empty component catalog.
//!
//! [`gpui_shell::host`] also lets embedding binaries supply a name and catalog
//! while sharing argument parsing, capabilities, assets, theming, checks, and
//! diagnostics.

fn main() {
    gpui_shell::host::main_with_components(gpui_shell::FrozenComponentRegistry::default());
}
