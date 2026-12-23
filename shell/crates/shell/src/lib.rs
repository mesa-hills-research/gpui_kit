//! GPUI Shell runs scriptable applications on `gpui-base`.
//!
//! The scripting interfaces, Standard Runtime compatibility, capability
//! semantics, and module behavior are experimental and may change between
//! minor releases.
//!
//! The host handles rendering, layout, text editing, virtualization, and
//! system capabilities. The script controls composition, presentation, and
//! business logic. See `docs/gpui-shell.md` for the design.
//!
//! # Cargo feature impact
//!
//! The shell generates the JavaScript fluent-style API from GPUI's inspector
//! reflection table, even in release builds. This crate enables
//! `gpui-base/inspector`, so Cargo enables it throughout the host
//! application's dependency graph.

// Keep the engine, spec arena, and materialization details private. Tests that
// need them live in `src/tests` rather than in a separate crate.
//
// Expose the types and functions hosts need through the crate root. For
// example, a host configures capabilities but doesn't resolve paths itself. A
// host module can use `with_current_app` without access to the call stack.
//
// `dock` is public because a Rust host can build a `ScriptPanel` or install a
// `ScriptDockSkin`. The CLI reads plugin manifests before loading an
// application so it can apply the requested permissions.
pub(crate) mod a11y;
pub mod action;
pub(crate) mod assets;
pub(crate) mod capability;
mod component;
mod component_registry;
mod input_tokens;
pub use input_tokens::{
    InlineTokenCallbacks, inline_token_click_data, inline_token_context_data,
    inline_token_hover_data, input_token_state_methods, textarea_token_state_methods,
};
pub(crate) mod dependencies;
pub mod dock;
pub(crate) mod engine;
pub(crate) mod entities;
pub(crate) mod error;
pub mod host;
pub mod host_modules;
pub(crate) mod materialize;
pub mod metrics;
pub(crate) mod path;
pub mod plugin;
pub mod policy;
pub(crate) mod process;
pub mod root;
pub(crate) mod runtime;
pub(crate) mod scope;
mod script_callback;
pub(crate) mod scroll;
pub mod snapshot;
pub(crate) mod spec;
pub(crate) mod storage;
pub(crate) mod style;
#[cfg(test)]
mod tests;
pub(crate) mod theme_tokens;
mod typings;
pub(crate) mod value;
pub mod view;
pub(crate) mod watch;

pub use anyhow;
pub use assets::AppAssets;
pub use capability::{Capabilities, ExecuteGrant, HttpRequestGrant};
pub use component::ComponentArgs;
#[cfg(test)]
pub(crate) use component_registry::ComponentState;
pub use component_registry::{
    ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentArgument,
    ComponentCallback, ComponentCallbackArgument, ComponentDataCallback, ComponentDataValue,
    ComponentDelegateSnapshot, ComponentDescriptor, ComponentElementCallback,
    ComponentElementFactory, ComponentMaterializer, ComponentPayload, ComponentRegistry,
    ConstructorDescriptor, DEFAULT_COMPONENT_MODULE, FrozenComponentRegistry, MaterializeRequest,
    MethodDescriptor, RegistryError, StateDescriptor, StateMethodDescriptor,
};
pub(crate) use component_registry::{ComponentCallbackValue, ComponentId, RecordedComponentMethod};
pub use engine::{LoadedApplication, ShellRuntime};
pub use error::ShellError;
pub use gpui;
pub use host_modules::{
    HostArguments, HostError, HostModule, HostObject, HostResult, HostValue, RESERVED_SPECIFIERS,
};
pub use metrics::RuntimeMetrics;
pub use root::{DialogOptions, ShellRoot, ToastLevel, ToastRequest};
pub use runtime::{
    ExitHandler, ExitRequest, clear_exit_handler, failure_surface, on_exit_request,
    resolve_app_root,
};
pub use scope::{ScopePhase, with_current_app};
pub use snapshot::RenderSnapshot;
pub use view::ScriptView;
pub use watch::Watcher;

use std::path::PathBuf;

use gpui::App;

/// Returns declarations for one frozen component registry without installing
/// process-global component state.
pub fn type_declarations(components: &FrozenComponentRegistry) -> String {
    typings::declarations_with_components(components)
}

/// Writes declarations for one frozen component registry into an application
/// tree without changing another runtime's catalog.
pub fn write_type_declarations_with_components(
    root: &std::path::Path,
    components: &FrozenComponentRegistry,
) -> std::io::Result<Vec<PathBuf>> {
    typings::write_application_with_components(root, components)
}

/// Links the Git dependencies in the application manifest for use in an
/// editor. Returns the links it wrote. If the application has no manifest or
/// declares no dependencies, it returns an empty list.
///
/// `sitka-gpui.d.ts` describes the runtime. The links let an editor resolve
/// imports from other packages and show types, parameter hints, and
/// documentation. Without them, `import { style } from "omarchy-ui"` may work
/// at runtime but fail to resolve in the editor.
///
/// Unlike [`ShellRuntime::write_type_declarations`], this function may need
/// network access to fetch uncached dependencies.
/// [`ShellRuntime::load`] already attempts both steps. Call this function
/// directly in tools that need to report link errors.
pub fn write_dependency_links(root: &std::path::Path) -> anyhow::Result<Vec<PathBuf>> {
    if !root.join(plugin::MANIFEST_FILE).is_file() {
        return Ok(Vec::new());
    }
    let manifest = plugin::PluginManifest::read(root)?;
    if manifest.dependencies().is_empty() {
        return Ok(Vec::new());
    }
    let store = dependencies::GitDependencyStore::for_user()?;
    let dependencies = store.materialize_all(&manifest)?;
    store.link_for_editor(root, &dependencies)
}

/// Sets the capabilities in the default policy.
///
/// By default the policy denies access to files, persistent storage, the
/// clipboard, and processes (design doc §5.7). Grant access according to how
/// much you trust the script. The shell enforces the grant independently of
/// the engine.
///
/// Calls use the default policy unless a more specific policy applies. If you
/// run several applications at once, give each its own [`policy::Policy`] so
/// they can use different grants.
pub fn set_capabilities(capabilities: Capabilities) {
    capability::install(capabilities);
}

/// Sets the application's bundle ID and returns its data directory.
///
/// For an installed application, use a stable ID so the user keeps their
/// settings when you rename, move, or upgrade the application directory. The
/// host supplies the ID because it knows which application it installed. The
/// runtime doesn't read the ID from a manifest.
///
/// Use the returned path when granting filesystem access. The store occupies
/// one file in this directory, leaving room for other application data.
///
/// The same ID identifies dock panels in saved layouts. A layout can still
/// find `shell:<id>/<panel>` after a restart even if the application has
/// moved.
///
/// ```rust,ignore
/// let data = gpui_shell::set_bundle_id("com.example.notes")?;
/// gpui_shell::set_capabilities(Capabilities::new().write_roots([data]));
/// ```
///
/// For a command-line tool or development server that runs a directory
/// directly, use [`bundle_id_for_path`] to derive an ID from its path.
///
/// The runtime appends the ID to the data directory path. To keep the path
/// inside that directory, the ID must be nonempty and must not contain `..`.
/// This function returns an error for either violation or for any character
/// outside `a-z`, `0-9`, `.`, `-`, and `_`.
pub fn set_bundle_id(id: &str) -> anyhow::Result<PathBuf> {
    let directory = runtime::app_data_dir(id)?;
    set_storage_path(directory.join("store.json"));
    policy::update_default(|policy| policy.with_application(id));
    Ok(directory)
}

/// Derives a bundle ID from the directory name and a digest of its full path.
///
/// Repeated runs from the same directory use the same data. Separate
/// directories get separate stores, even for two checkouts of the same source.
pub fn bundle_id_for_path(root: &std::path::Path) -> String {
    runtime::path_identity(root)
}

/// Sets the `localStorage` file in the default policy.
///
/// Use [`set_bundle_id`] unless you need a specific path for a test or a
/// custom storage layout. It calls this function for you.
///
/// Storage is per application. As with [`set_capabilities`], the host
/// controls the default policy. Only the host can choose the file so scripts
/// cannot deliberately share a path.
pub fn set_storage_path(path: PathBuf) {
    engine::set_storage_path(path);
}

/// Enables or disables development mode.
///
/// Enable it for a REPL to restore `eval` and unfreeze the built-in
/// prototypes. Keep it off in shipped applications.
pub fn set_development_mode(enabled: bool) {
    engine::set_development_mode(enabled);
}

/// Initializes the base layer and style reflection table.
///
/// Call this once at startup before running any scripts. If the host uses a
/// component catalog, call [`init_with_components`] instead to install the
/// catalog's globals too.
pub fn init(cx: &mut App) {
    gpui_base::init(cx);
    style::init();
}

/// Initializes the runtime and the catalog it will render.
///
/// Calls the startup function registered with
/// [`ComponentRegistry::with_initializer`] before calling [`init`]. If there
/// is no initializer, it just calls `init`. The runtime needs no knowledge of
/// the component library.
pub fn init_with_components(cx: &mut App, components: &FrozenComponentRegistry) {
    if let Some(initializer) = components.initializer() {
        initializer(cx);
    }
    init(cx);
}

#[cfg(test)]
mod init_tests {
    use gpui::TestAppContext;

    #[gpui::test]
    fn shell_init_installs_the_base_globals_without_a_component_catalog(cx: &mut TestAppContext) {
        cx.update(super::init);

        cx.read(|cx| assert!(cx.has_global::<gpui_base::Theme>()));
    }

    /// The CLI only has the frozen catalog at startup. Its initializer
    /// supplies the component library's runtime setup.
    #[gpui::test]
    fn init_with_components_runs_the_catalog_initializer(cx: &mut TestAppContext) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn record(_: &mut gpui::App) {
            CALLS.fetch_add(1, Ordering::SeqCst);
        }

        let components = crate::ComponentRegistry::new(
            crate::COMPONENT_REGISTRY_API_VERSION,
            crate::DEFAULT_COMPONENT_MODULE,
        )
        .unwrap()
        .with_initializer(record)
        .freeze()
        .unwrap();

        cx.update(|cx| crate::init_with_components(cx, &components));

        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
        cx.read(|cx| assert!(cx.has_global::<gpui_base::Theme>()));
    }

    #[gpui::test]
    fn init_with_components_matches_init_for_a_catalog_without_one(cx: &mut TestAppContext) {
        let components = crate::FrozenComponentRegistry::default();
        assert!(components.initializer().is_none());

        cx.update(|cx| crate::init_with_components(cx, &components));

        cx.read(|cx| assert!(cx.has_global::<gpui_base::Theme>()));
    }
}

/// Exports one Rust module for scripts to import by name.
///
/// Scripts can use only the native extensions the host registers here (design
/// doc §17.6). Loading Rust code directly with `dlopen` would give it all the
/// permissions of the host process.
///
/// ```no_run
/// use gpui_shell::{HostModule, HostValue};
///
/// gpui_shell::export_module(
///     HostModule::new("workspace")
///         .declarations(
///             r#"
///             export function project_name(): string;
///             export function version(): string;
///             "#,
///         )
///         .function("project_name", |_| Ok(HostValue::from("gpui-component")))
///         .function("version", |_| Ok(HostValue::from("0.1.0"))),
/// )?;
/// # Ok::<(), gpui_shell::HostError>(())
/// ```
///
/// Scripts import the module by name just as they import `sitka-gpui` or `path`:
///
/// ```js
/// import { project_name } from "workspace";
/// ```
///
/// # Slow work
///
/// [`HostModule::function`] runs synchronously and can block rendering. For
/// slow operations, pass [`HostModule::async_function`] a closure that returns
/// a future. GPUI runs the future on its background executor and the script
/// receives a promise.
///
/// # Call it before loading the application
///
/// Register modules at startup before `load_app` links the module graph. If a
/// script imports a module you haven't registered yet, linking fails with a
/// list of available modules.
///
/// Imports fix the export names, but you can still replace or withdraw a
/// module after loading. Each imported function looks up its implementation in
/// the registry on every call. The next call uses the replacement or fails if
/// the module has been withdrawn.
///
/// # One module per call
///
/// Register each module once. A second registration under the same name
/// replaces the first. Merging the two would hide duplicate registrations and
/// could leave a partially working module.
///
/// # TypeScript declarations
///
/// Type declarations are optional. Use [`HostModule::declarations`] to
/// include types in the generated `sitka-gpui.d.ts`. Registration checks the
/// declarations against the registered exports and reports mismatched names
/// at startup, before an editor can suggest a deleted function.
///
/// Without declarations, functions accept `HostValue` arguments and return
/// `HostValue` or `Promise<HostValue>`. Component constructors take a string
/// ID and `HostValue` props and return `NativeElement`. Editors still check
/// the module and export names.
///
/// # A host that runs more than one application
///
/// This function registers modules in the thread-local default policy for new
/// views. For a single application, one registry is enough. To isolate
/// plugins, give each its own [`policy::Policy`] and register modules with
/// [`policy::Policy::with_host_module`].
///
/// # Unregistering modules
///
/// Host functions often capture GPUI entity handles to access host state. The
/// registry keeps those handles alive, so call [`clear_exported_modules`] when
/// the host shuts down. Otherwise GPUI reports a handle leak.
///
/// # Errors
///
/// Registration fails before installing the module in either of these cases:
///
/// * The runtime reserves the module name (see [`RESERVED_SPECIFIERS`]).
///   Built-ins and the Standard Runtime take precedence, so scripts could
///   never import a host module under that name.
/// * The declared exports differ from the registered ones. The error lists
///   missing and extra declarations.
pub fn export_module(module: HostModule) -> Result<(), HostError> {
    host_modules::add_module(module)
}

/// Withdraws all modules registered with [`export_module`].
///
/// The change takes effect immediately. Even if a script already imported a
/// function, its next call fails.
///
/// Call this when shutting down a host whose modules capture GPUI entities.
/// See “Unregistering modules” on [`export_module`].
pub fn clear_exported_modules() {
    host_modules::clear_modules();
}
