//! Runs an application from a script directory with `gpui-shell`.
//!
//! ```text
//! gpui-shell <directory> [--watch] [--dev] [--help] [--version]
//! ```
//!
//! To run an application, the CLI parses the arguments, installs a log sink,
//! creates one runtime, and opens one window. With `--watch` or `--dev`, a
//! GPUI timer also drives the source watcher.

use std::{
    cell::RefCell,
    fmt::{self, Write as _},
    path::{Path, PathBuf},
    rc::Rc,
};

use crate::{AppAssets, Capabilities, ShellRoot, ShellRuntime};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, IntoElement, Render,
    TitlebarOptions, Window, WindowBounds, WindowOptions, px, size,
};
use tracing::{
    Event, Level, Metadata, Subscriber,
    field::{Field, Visit},
    level_filters::LevelFilter,
    span,
};

/// The CLI looks for this file when resolving the application directory for
/// the window title and source watcher.
const ENTRY: &str = "main.js";

/// Exit status for invalid arguments. Startup failures use 1.
const EXIT_USAGE: i32 = 2;

#[allow(dead_code)] // Also compiled as the shared `crate::host` module.
fn main() {
    main_with_components(crate::FrozenComponentRegistry::default());
}

/// Runs the shipped command-line host with one frozen component catalog.
///
/// Embedding binaries use this entry point so command parsing, capabilities,
/// assets, theming, checking, and diagnostics stay identical to `gpui-shell`.
pub fn main_with_components(components: crate::FrozenComponentRegistry) {
    main_with_brand_and_components(HostBrand::gpui_shell(), components);
}

/// Runs the shared host under an embedding command's public name and version.
pub fn main_with_brand_and_components(
    brand: HostBrand,
    components: crate::FrozenComponentRegistry,
) {
    let arguments = match parse(std::env::args().skip(1), brand) {
        Ok(Invocation::Run(arguments)) => arguments,
        Ok(Invocation::Types(directory)) => {
            // Write declarations at the root even for a new, empty
            // application. Also include subdirectories whose scripts reference
            // built-in modules.
            match crate::write_type_declarations_with_components(&directory, &components) {
                Ok(_) => {}
                Err(error) => {
                    eprintln!("{}: {error}", brand.name());
                    std::process::exit(1);
                }
            }
            return;
        }
        Ok(Invocation::Check(arguments)) => {
            // A check reports diagnostics, not progress, so only warnings and
            // errors reach the terminal.
            install_log_sink(Level::WARN);
            check(arguments, components);
        }
        Ok(Invocation::Print(text)) => {
            println!("{text}");
            return;
        }
        Err(message) => {
            eprintln!("{}: {message}", brand.name());
            eprintln!("Try `{} --help` for the accepted arguments.", brand.name());
            std::process::exit(EXIT_USAGE);
        }
    };

    // Subscribe before starting the runtime so early errors reach stderr.
    install_log_sink(if arguments.is_development() {
        Level::DEBUG
    } else {
        Level::INFO
    });

    run(arguments, components, brand);
}

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

/// The parsed command. `--help` and `--version` produce text without starting
/// a runtime or requiring [`Arguments`].
#[derive(Debug, PartialEq, Eq)]
enum Invocation {
    Run(Arguments),
    /// Load and render once, report, and exit with a status.
    Check(CheckArguments),
    /// Write TypeScript declarations next to an application.
    Types(PathBuf),
    /// Text for stdout, followed by a successful exit.
    Print(String),
}

/// The command name and version displayed by the reusable CLI host.
///
/// Like component descriptors, this type keeps its fields private so a new
/// field can be added through a builder method without breaking embedding
/// binaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostBrand {
    name: &'static str,
    version: &'static str,
}

impl HostBrand {
    pub const fn new(name: &'static str, version: &'static str) -> Self {
        Self { name, version }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn version(&self) -> &'static str {
        self.version
    }

    const fn gpui_shell() -> Self {
        Self::new("gpui-shell", env!("CARGO_PKG_VERSION"))
    }
}

/// A stable command classification for testing how wrapper binaries parse
/// arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvocationKind {
    Run,
    Check,
    Types,
    Print,
}

/// Parses a command line without starting GPUI or terminating the process.
pub fn parse_invocation(
    arguments: impl IntoIterator<Item = impl Into<String>>,
) -> Result<InvocationKind, String> {
    parse(
        arguments.into_iter().map(Into::into),
        HostBrand::gpui_shell(),
    )
    .map(|invocation| match invocation {
        Invocation::Run(_) => InvocationKind::Run,
        Invocation::Check(_) => InvocationKind::Check,
        Invocation::Types(_) => InvocationKind::Types,
        Invocation::Print(_) => InvocationKind::Print,
    })
}

/// The parsed launch arguments. Keeping them separate from the window lets the
/// parser run without a desktop.
#[derive(Debug, PartialEq, Eq)]
struct Arguments {
    directory: PathBuf,
    watch: bool,
    development: bool,
}

impl Arguments {
    /// Returns whether to watch for changes. Development mode implies
    /// `--watch`.
    fn is_watching(&self) -> bool {
        self.watch || self.development
    }

    /// Returns whether to relax the sandbox for development.
    fn is_development(&self) -> bool {
        self.development
    }
}

/// Parses the arguments after the program name. On error, returns the message
/// for stderr.
fn parse(
    arguments: impl IntoIterator<Item = String>,
    brand: HostBrand,
) -> Result<Invocation, String> {
    let arguments: Vec<String> = arguments.into_iter().collect();

    // Show help and version information even if another flag is invalid.
    if arguments.iter().any(|it| it == "--help" || it == "-h") {
        return Ok(Invocation::Print(help(brand)));
    }
    if arguments.iter().any(|it| it == "--version" || it == "-V") {
        return Ok(Invocation::Print(version(brand)));
    }

    let mut directory: Option<PathBuf> = None;
    let mut watch = false;
    let mut development = false;
    let mut check = false;
    let mut types = false;
    let mut print_spec = false;

    for argument in arguments {
        match argument.as_str() {
            // Unlike a launch flag, `check` runs without showing a window and
            // exits with a status.
            "check" if directory.is_none() && !check && !types => check = true,
            "types" if directory.is_none() && !check && !types => types = true,
            "--watch" => watch = true,
            "--dev" => development = true,
            "--print-spec" => print_spec = true,
            // Report a mistyped flag here rather than treating it as a
            // directory and reporting a missing entry file.
            other if other.starts_with('-') => {
                return Err(format!("unknown flag `{other}`"));
            }
            other if directory.is_none() => directory = Some(PathBuf::from(other)),
            other => {
                return Err(format!(
                    "unexpected argument `{other}`; {} runs one application directory",
                    brand.name()
                ));
            }
        }
    }

    let Some(directory) = directory else {
        return Err("expected an application directory".to_owned());
    };

    if check {
        return Ok(Invocation::Check(CheckArguments {
            directory,
            print_spec,
        }));
    }

    if types {
        return Ok(Invocation::Types(directory));
    }

    Ok(Invocation::Run(Arguments {
        directory,
        watch,
        development,
    }))
}

#[derive(Debug, PartialEq, Eq)]
struct CheckArguments {
    directory: PathBuf,
    print_spec: bool,
}

fn help(brand: HostBrand) -> String {
    format!(
        "\
{version}

Usage: {name} <directory> [options]
       {name} check <directory> [--print-spec]
       {name} types <directory>

Arguments:
  <directory>  The application root, or the {ENTRY} inside it.

Commands:
  types        Write sitka-gpui.d.ts next to the application, so an editor — or a
               model writing the code — sees the whole API and catches a
               mistyped style method before it runs.
  check        Load the application, build its description, and materialize its
               eager native elements in a hidden window. Exit 0 on success or
               1 on load, render, or registered-component materialization errors.
               Does not check layout, paint, deferred slots, nested view renders,
               or later interaction and asynchronous states.

Options:
  --watch      Reload the application when its sources change.
  --dev        Development mode: implies --watch, and relaxes the sandbox.
  --print-spec With check, also print the element description that was built.
  --help       Print this message and exit.
  --version    Print the version and exit.",
        name = brand.name(),
        version = version(brand)
    )
}

fn version(brand: HostBrand) -> String {
    format!("{} {}", brand.name(), brand.version())
}

// ---------------------------------------------------------------------------
// The host
// ---------------------------------------------------------------------------

fn run(arguments: Arguments, components: crate::FrozenComponentRegistry, brand: HostBrand) {
    // Install the asset source before starting the event loop. Fall back to
    // the argument if resolution fails so loading can report the error.
    let asset_root = crate::resolve_app_root(&arguments.directory, ENTRY)
        .unwrap_or_else(|_| arguments.directory.clone());

    gpui_platform::application()
        .with_assets(AppAssets::new(asset_root))
        .run(move |cx| {
            crate::init_with_components(cx, &components);
            install_palette(cx);

            if arguments.is_development() {
                // Creating the context reads the policy.
                crate::set_development_mode(true);
                tracing::debug!("development mode: eval and the built-in prototypes are open");
            }

            // The runtime takes ownership of the catalog.
            let window_opener = components.window_opener();

            let runtime = match ShellRuntime::new_with_components(cx, components) {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("failed to start the script runtime: {error}");
                    std::process::exit(1);
                }
            };

            // The CLI exits with the code from `process.exit(code)`. An
            // embedded host can close a panel or window instead, or deny the
            // request.
            crate::on_exit_request(|request, _, _| {
                let code = request.code();
                tracing::info!("the application asked to exit with {code}");
                std::process::exit(code);
            });

            // The window title and watcher need the application directory even
            // when the user passed `main.js`. Let the loader report any error.
            let root = crate::resolve_app_root(&arguments.directory, ENTRY)
                .unwrap_or_else(|_| arguments.directory.clone());

            // A view's `init` can create GPUI entities, so the facade loads the
            // application inside the window builder.
            let manifest = read_local_manifest(&root);
            if let Ok(manifest) = &manifest {
                grant_local_access(&root, manifest.as_ref());
            }

            // Loading refreshes `sitka-gpui.d.ts` on every launch, even outside
            // development mode. It skips identical files and logs write
            // failures without stopping the application.
            let manifest_error = manifest.err();
            let built: Rc<RefCell<Option<Entity<ShellRoot>>>> = Rc::new(RefCell::new(None));
            let sink = built.clone();
            let builder_runtime = runtime.clone();
            let application_root = root.clone();

            let build = move |window: &mut Window, cx: &mut App| -> Entity<ShellRoot> {
                let loaded = match &manifest_error {
                    Some(message) => Err(anyhow::anyhow!(message.clone())),
                    None => builder_runtime.try_load(&application_root, window, cx),
                };
                match loaded {
                    Ok(root) => {
                        *sink.borrow_mut() = Some(root.clone());
                        root
                    }
                    Err(error) => {
                        eprintln!("{error:#}");
                        let content = cx.new(|_| LoadFailure(format!("{error:#}")));
                        cx.new(|cx| ShellRoot::new(content.into(), window, cx))
                    }
                }
            };

            // A catalog can supply a custom root through
            // `ComponentWindowOpener`. Use an untyped handle because the host
            // needs only `&mut Window`.
            let options = window_options(&root, brand, cx);
            let window = match window_opener {
                Some(open) => {
                    let mut build = |window: &mut Window, cx: &mut App| build(window, cx).into();
                    open(cx, options, &mut build).expect("failed to open window")
                }
                None => AnyWindowHandle::from(
                    cx.open_window(options, build)
                        .expect("failed to open window"),
                ),
            };

            let loaded = built.borrow_mut().take().ok_or(());

            if arguments.is_watching() {
                match loaded {
                    Ok(root) => watch_sources(runtime, root, window, cx),
                    // A failed first load never produced a mounted application.
                    // Saying so is better than a `--watch` that looks armed and
                    // never fires.
                    Err(()) => eprintln!(
                        "--watch is inactive: the application did not load, so there is \
                        no view to reload into. Fix the declared entry and start gpui-shell again."
                    ),
                }
            }
        });
}

/// Checks the application description and eager native materialization in a
/// hidden window. This does not draw or validate a complete frame.
fn check(arguments: CheckArguments, components: crate::FrozenComponentRegistry) -> ! {
    let directory = arguments.directory.clone();

    // Install the asset source before the event loop, as in `run`.
    let asset_root = crate::resolve_app_root(&arguments.directory, ENTRY)
        .unwrap_or_else(|_| arguments.directory.clone());

    gpui_platform::application()
        .with_assets(AppAssets::new(asset_root))
        .run(move |cx| {
            let mut outcome = CheckOutcome::default();
            crate::init_with_components(cx, &components);
            install_palette(cx);

            // The runtime takes ownership of the catalog.
            let window_opener = components.window_opener();

            let runtime = match ShellRuntime::new_with_components(cx, components) {
                Ok(runtime) => runtime,
                Err(error) => {
                    outcome.fail(format!("{error:#}"));
                    outcome.exit(&directory);
                }
            };

            let root = match crate::resolve_app_root(&arguments.directory, ENTRY) {
                Ok(root) => root,
                Err(error) => {
                    outcome.fail(format!("{error:#}"));
                    outcome.exit(&directory);
                }
            };

            let manifest = match read_local_manifest(&root) {
                Ok(manifest) => manifest,
                Err(error) => {
                    outcome.fail(error);
                    outcome.exit(&directory);
                }
            };
            grant_local_access(&root, manifest.as_ref());

            // Finish opening before checking so catalog-owned roots and window
            // facilities are installed when native materializers use them.
            let build = |_: &mut Window, cx: &mut App| cx.new(|_| gpui::Empty);
            let options = hidden_window_options(cx);
            let opened = match window_opener {
                Some(open) => {
                    let mut build = |window: &mut Window, cx: &mut App| build(window, cx).into();
                    open(cx, options, &mut build)
                }
                None => cx.open_window(options, build).map(Into::into),
            };

            let result = opened.and_then(|window| {
                window.update(cx, |_, window, cx| runtime.check(&root, window, cx))?
            });
            match result {
                Ok(spec) => outcome.succeed(spec, arguments.print_spec),
                Err(error) => outcome.fail(format!("{error:#}")),
            }

            // Exit inside the loop. Even a hidden window can keep `run` from
            // returning.
            outcome.exit(&directory);
        });

    unreachable!("the check exits from inside the application loop")
}

/// Checks need a window to render but should run without taking focus or
/// showing anything on screen.
fn hidden_window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        show: false,
        focus: false,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(320.), px(240.)),
            cx,
        ))),
        ..Default::default()
    }
}

/// A check that never ran counts as a failure.
#[derive(Default)]
struct CheckOutcome {
    error: Option<String>,
    spec: Option<String>,
    ran: bool,
}

impl CheckOutcome {
    // Quitting GPUI can terminate the native process with status zero before
    // the application loop returns, including failures before a window opens.
    fn exit(&self, directory: &Path) -> ! {
        self.report(directory);
        std::process::exit(self.status());
    }

    fn fail(&mut self, error: String) {
        self.ran = true;
        self.error = Some(error);
    }

    fn succeed(&mut self, spec: String, keep: bool) {
        self.ran = true;
        if keep {
            self.spec = Some(spec);
        }
    }

    fn status(&self) -> i32 {
        if self.ran && self.error.is_none() {
            0
        } else {
            1
        }
    }

    fn report(&self, directory: &Path) {
        match &self.error {
            Some(error) => {
                eprintln!("{error}");
                eprintln!("\ncheck failed: {}", directory.display());
            }
            None if !self.ran => {
                eprintln!("check did not run: the window never opened");
            }
            None => {
                if let Some(spec) = &self.spec {
                    println!("{spec}");
                }
                println!("check passed: {}", directory.display());
            }
        }
    }
}

/// Installs the storage location and the capability grant for a local run.
fn grant_local_access(root: &Path, manifest: Option<&crate::plugin::PluginManifest>) {
    // Use the source path as the local identity. Installed applications supply
    // a stable bundle ID instead.
    let id = crate::bundle_id_for_path(root);
    let store = match crate::set_bundle_id(&id) {
        Ok(store) => store,
        Err(error) => {
            tracing::warn!("storage is unavailable: {error}");
            return;
        }
    };

    if let Err(error) = std::fs::create_dir_all(&store) {
        tracing::warn!(
            "storage is unavailable: cannot create {}: {error}",
            store.display()
        );
        return;
    }

    crate::set_capabilities(local_capabilities(root, &store, manifest));
    tracing::debug!("storage: {}", store.display());
}

/// The CLI installs its own palette so the library leaves the choice to each
/// embedding application.
const PALETTE: &str = include_str!("default-tokens.json");

#[derive(serde::Deserialize)]
struct CommandThemes {
    light: CommandTheme,
}

#[derive(serde::Deserialize)]
struct CommandTheme {
    colors: gpui_base::ColorTokens,
    #[serde(default)]
    radius: gpui_base::RadiusTokens,
    #[serde(default)]
    spacing: gpui_base::SpacingTokens,
    #[serde(default)]
    typography: gpui_base::TypographyTokens,
    #[serde(default)]
    shadow: gpui_base::ShadowTokens,
}

fn install_palette(cx: &mut App) {
    match serde_json::from_str::<CommandThemes>(PALETTE) {
        Ok(themes) => {
            gpui_base::Theme::global_mut(cx).tokens = gpui_base::SemanticThemeTokens {
                colors: themes.light.colors,
                radius: themes.light.radius,
                spacing: themes.light.spacing,
                typography: themes.light.typography,
                shadow: themes.light.shadow,
            };
        }
        // Keep the neutral palette if the bundled palette fails to parse.
        Err(error) => tracing::error!("shipped palette did not parse: {error}"),
    }
}

/// Reads and validates inert application metadata before any entry code runs.
fn read_local_manifest(root: &Path) -> Result<Option<crate::plugin::PluginManifest>, String> {
    let path = root.join(crate::plugin::MANIFEST_FILE);
    if !path.exists() {
        return Ok(None);
    }

    crate::plugin::PluginManifest::read(root)
        .map(Some)
        .map_err(|error| format!("invalid {}: {error}", path.display()))
}

/// The CLI grants read access to the source and storage directories, write
/// access to the storage directory, and permission to exit. These settings
/// replace any file roots and exit permission from the manifest.
///
/// The manifest supplies the remaining permissions. Without one, the CLI
/// allows private storage but denies network access, process execution, and
/// clipboard access.
fn local_capabilities(
    root: &Path,
    store: &Path,
    manifest: Option<&crate::plugin::PluginManifest>,
) -> Capabilities {
    let capabilities = if let Some(manifest) = manifest {
        manifest.capabilities(root, store)
    } else {
        Capabilities::new().storage(true)
    };

    capabilities
        .read_roots([root.to_path_buf(), store.to_path_buf()])
        .write_roots([store.to_path_buf()])
        .exit(true)
}

fn window_options(root: &Path, brand: HostBrand, cx: &App) -> WindowOptions {
    let title = root
        .file_name()
        .map(|name| format!("{} — {}", name.to_string_lossy(), brand.name()))
        .unwrap_or_else(|| brand.name().to_owned());

    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(880.), px(720.)),
            cx,
        ))),
        // A title identifies the application in a window switcher or tiling
        // layout.
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Starts the watcher for `--watch` or `--dev`. `ShellRuntime` handles
/// polling, error toasts, and shutdown for both CLI and embedded hosts.
fn watch_sources(
    runtime: Rc<ShellRuntime>,
    root: Entity<ShellRoot>,
    window: AnyWindowHandle,
    cx: &mut App,
) {
    // Use an untyped handle. A typed `WindowHandle::update` borrows the root
    // for the entire closure, so `watch` would panic when it tried to read the
    // same entity.
    let started = window.update(cx, |_, window, cx| runtime.watch(&root, window, cx));

    match started {
        // Keep watching for the lifetime of the application window.
        Ok(Ok(watch)) => watch.forget(),
        Ok(Err(error)) => tracing::error!("cannot watch for changes: {error}"),
        Err(error) => tracing::error!("cannot watch for changes: {error}"),
    }
}

/// Show load errors in the window as well as on stderr so the user doesn't
/// need a terminal to see them.
struct LoadFailure(String);

impl Render for LoadFailure {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::failure_surface(
            "This application could not be loaded",
            &self.0,
            "gpui-shell <directory> expects main.js in that directory, \
             default-exporting a class that extends View.",
            window,
            cx,
        )
    }
}

// ---------------------------------------------------------------------------
// Logging
// ---------------------------------------------------------------------------

/// Writes one line per `tracing` event to stderr. Without a subscriber, script
/// errors, unhandled promise rejections, and calls in the wrong phase would go
/// unreported.
fn install_log_sink(max_level: Level) {
    // Keep any subscriber the host already installed.
    let _ = tracing::subscriber::set_global_default(StderrSubscriber { max_level });
}

struct StderrSubscriber {
    max_level: Level,
}

impl Subscriber for StderrSubscriber {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= self.max_level
    }

    /// Lets `tracing` skip disabled call sites in the render path.
    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::from_level(self.max_level))
    }

    /// Spans are not recorded, so every span shares one id. A subscriber that
    /// prints events and nothing else has no use for span identity.
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }

    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}

    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = EventFields::default();
        event.record(&mut fields);
        eprintln!(
            "{:<5} {}: {}",
            event.metadata().level(),
            event.metadata().target(),
            fields.0
        );
    }

    fn enter(&self, _: &span::Id) {}

    fn exit(&self, _: &span::Id) {}
}

/// The fields of one event formatted on a single line.
#[derive(Default)]
struct EventFields(String);

impl Visit for EventFields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        // Print the message alone and keep the names of structured fields.
        let _ = if field.name() == "message" {
            write!(self.0, "{value:?}")
        } else {
            write!(self.0, "{}={value:?}", field.name())
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(arguments: &[&str]) -> Result<Invocation, String> {
        parse(
            arguments.iter().map(|argument| (*argument).to_string()),
            HostBrand::gpui_shell(),
        )
    }

    fn run_args(arguments: &[&str]) -> Arguments {
        match parse_args(arguments).expect("the arguments should parse") {
            Invocation::Run(arguments) => arguments,
            Invocation::Check(arguments) => panic!("expected a run, got a check of {arguments:?}"),
            Invocation::Types(directory) => {
                panic!("expected a run, got types for {}", directory.display())
            }
            Invocation::Print(text) => panic!("expected a run, got: {text}"),
        }
    }

    fn check_args(arguments: &[&str]) -> CheckArguments {
        match parse_args(arguments).expect("the arguments should parse") {
            Invocation::Check(arguments) => arguments,
            Invocation::Run(arguments) => panic!("expected a check, got a run of {arguments:?}"),
            Invocation::Types(directory) => {
                panic!("expected a check, got types for {}", directory.display())
            }
            Invocation::Print(text) => panic!("expected a check, got: {text}"),
        }
    }

    #[test]
    fn check_takes_a_directory_and_an_optional_spec_dump() {
        let arguments = check_args(&["check", "examples/js_todolist"]);
        assert_eq!(arguments.directory, PathBuf::from("examples/js_todolist"));
        assert!(!arguments.print_spec);

        let arguments = check_args(&["check", "examples/js_todolist", "--print-spec"]);
        assert!(arguments.print_spec);
    }

    #[test]
    fn check_is_a_command_not_a_directory() {
        // `check` takes precedence over a directory with the same name, so the
        // error must tell the user to supply a path.
        assert_eq!(
            parse_args(&["check"]).unwrap_err(),
            "expected an application directory"
        );
    }

    #[test]
    fn a_bare_directory_runs_without_watching() {
        let arguments = run_args(&["examples/js_todolist"]);

        assert_eq!(arguments.directory, PathBuf::from("examples/js_todolist"));
        assert!(!arguments.is_watching());
        assert!(!arguments.is_development());
    }

    #[test]
    fn watch_is_accepted_on_either_side_of_the_directory() {
        assert!(run_args(&["app", "--watch"]).is_watching());
        assert!(run_args(&["--watch", "app"]).is_watching());
    }

    #[test]
    fn dev_implies_watch() {
        let arguments = run_args(&["app", "--dev"]);

        assert!(arguments.is_development());
        assert!(
            arguments.is_watching(),
            "development mode without reloading is half a workflow"
        );
    }

    #[test]
    fn an_unknown_flag_is_reported_rather_than_taken_as_a_path() {
        let error = parse_args(&["app", "--wtach"]).expect_err("a typo is not a directory");
        assert!(error.contains("--wtach"), "the message names the flag");
    }

    #[test]
    fn a_second_directory_is_reported() {
        let error = parse_args(&["app", "other"]).expect_err("only one application runs");
        assert!(error.contains("other"));
    }

    #[test]
    fn a_missing_directory_is_reported() {
        let error = parse_args(&[]).expect_err("there is nothing to run");
        assert!(error.contains("application directory"));
    }

    #[test]
    fn help_and_version_answer_before_anything_else() {
        for arguments in [&["--help"][..], &["--nope", "--help"][..]] {
            assert!(matches!(parse_args(arguments), Ok(Invocation::Print(_))));
        }

        let Ok(Invocation::Print(text)) = parse_args(&["--version"]) else {
            panic!("--version prints");
        };
        assert!(text.contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn help_lists_every_flag() {
        let help = help(HostBrand::gpui_shell());
        for flag in ["--watch", "--dev", "--help", "--version"] {
            assert!(help.contains(flag), "`{flag}` is missing from the help");
        }
    }

    #[test]
    fn a_local_application_manifest_grants_its_declared_network_capabilities() {
        let root = std::env::temp_dir().join(format!(
            "gpui-shell-local-manifest-current-{}",
            std::process::id()
        ));
        let data = root.join("data");
        std::fs::create_dir_all(&root).expect("temporary app directory");
        std::fs::write(
            root.join("gpui-shell.json"),
            r#"{
              "id": "com.example.market",
              "name": "Market",
              "version": "1.0.0",
              "entry": "main.js",
              "capabilities": {
                "network": { "hosts": ["quotes.example.com"] },
                "storage": true,
                "clipboard": { "write": true }
              }
            }"#,
        )
        .expect("manifest");

        let manifest = read_local_manifest(&root)
            .expect("valid manifest")
            .expect("present manifest");
        let capabilities = local_capabilities(&root, &data, Some(&manifest));
        assert!(capabilities.may_reach("quotes.example.com"));
        assert!(capabilities.has_storage());
        assert!(capabilities.is_clipboard_writable());
        assert!(!capabilities.is_clipboard_readable());
        assert!(!capabilities.may_reach("trade.example.com"));

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_incompatible_local_manifest_is_refused_before_loading_script() {
        let root = std::env::temp_dir().join(format!(
            "gpui-shell-local-manifest-version-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("temporary app directory");
        std::fs::write(
            root.join("gpui-shell.json"),
            r#"{
              "id": "com.example.future",
              "name": "Future",
              "version": "1.0.0",
              "shell-version": "99.0.0",
              "entry": "main.js"
            }"#,
        )
        .expect("manifest");

        let error = read_local_manifest(&root).expect_err("future shells are incompatible");
        assert!(error.contains("requires gpui-shell 99.0.0"), "{error}");

        let _ = std::fs::remove_dir_all(root);
    }
}
