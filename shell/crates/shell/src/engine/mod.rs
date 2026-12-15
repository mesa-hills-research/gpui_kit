//! Only the engine handles JavaScript values. The rest of the shell works with
//! descriptions and treats `ViewType` and `ViewObject` as opaque handles. That
//! keeps snapshots, materialization, styles, themes, docking, and hot reload
//! independent of the engine.
//!
//! QuickJS is the only engine. This module re-exports concrete types rather
//! than defining a trait. Another engine would require changes here and would
//! have to supply the methods the rest of the shell calls. See
//! `docs/gpui-shell.md` §20 for the cost of calls between Rust and JavaScript.
//!
//! # Host configuration
//!
//! An engine must implement `set_storage_path` and `set_development_mode`.
//! There are no fallback implementations that could silently ignore a host
//! setting. Application grants belong to [`crate::capability`]. The engine
//! reads those decisions.
//!
//! # Rendering
//!
//! `build_snapshot` calls the script's `render` when a view needs a new
//! description. The builder resets the scratch arena exposed by `arena_mut` at
//! the start and takes it at the end. Read the published description from
//! [`crate::snapshot::RenderSnapshot`] instead.
//!
//! A repaint alone must not trigger `render`. Benchmark C checks this with
//! `metrics().read().script_renders()`. Other callbacks can still enter the VM
//! during layout. For example, `render_virtual_items` describes the rows GPUI
//! needs rather than the entire collection. It runs under `ScopePhase::Layout`
//! without calling `render`, registering handlers, creating retained state, or
//! allowing `notify`. See `crate::materialize`.

#[cfg(not(feature = "quickjs"))]
compile_error!("enable a scripting engine: `quickjs` is the default and the only one today");

#[cfg(feature = "quickjs")]
pub(crate) mod quickjs;
/// The view class handle used by dock tests.
#[cfg(test)]
pub(crate) use quickjs::ViewType;
#[cfg(feature = "quickjs")]
pub use quickjs::{LoadedApplication, ShellRuntime, ViewObject};

/// Sets the backing file for script storage.
#[cfg(feature = "quickjs")]
pub fn set_storage_path(path: std::path::PathBuf) {
    quickjs::host::set_storage_path(path);
}

/// Relaxes the sandbox for a development session.
#[cfg(feature = "quickjs")]
pub fn set_development_mode(enabled: bool) {
    quickjs::sandbox::set_development_mode(enabled);
}
