// Release builds on Windows start without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chrome;
mod menus;
mod title_bar;
mod workspace;

use std::path::PathBuf;

/// Name shown in menus, window titles, and the About dialog.
pub const APP_NAME: &str = "{{display_name}}";

/// Reverse-DNS app ID. Linux uses it as the `app_id` and desktop file name,
/// Windows as the `AppUserModelID`, and macOS as the bundle ID once packaged.
pub const APP_ID: &str = "{{app_id}}";

pub const COPYRIGHT: &str = "Copyright © {{year}} The {{display_name}} Authors";

fn main() {
    init_logging();

    let app = sitka_gpui::application().with_assets(sitka_gpui::assets::Assets);
    // macOS keeps the app running when its last window closes. Clicking the
    // Dock icon then opens a new one.
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            workspace::open(cx);
        }
    });
    app.run(|cx| {
        sitka_gpui::init(cx);
        cx.set_app_identity(APP_ID, APP_NAME);
        menus::init(cx); // before any title bar builds its menu bar
        workspace::open(cx);
        cx.activate(true);
    });
}

/// Debug builds log to the terminal. Release builds use `<log
/// folder>/<APP_ID>/<crate>.log` because Windows apps have no console. The
/// previous run's log stays beside it. `RUST_LOG` sets the level and defaults
/// to `info`.
fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let logger = tracing_subscriber::fmt().with_env_filter(filter);

    let file = if cfg!(debug_assertions) {
        None
    } else {
        open_log_file()
    };
    let Some(file) = file else {
        let _ = logger.try_init();
        return;
    };
    let _ = logger
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(file))
        .try_init();
    // Panics would otherwise go to the missing console.
    std::panic::set_hook(Box::new(|info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!("{info}\n{backtrace}");
    }));
}

fn open_log_file() -> Option<std::fs::File> {
    let dir = log_folder()?.join(APP_ID);
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(concat!(env!("CARGO_PKG_NAME"), ".log"));
    let _ = std::fs::rename(&path, path.with_extension("old.log"));
    std::fs::File::create(path).ok()
}

/// Where the platform keeps app logs.
fn log_folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    if cfg!(target_os = "windows") {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Logs"))
    } else {
        var("XDG_STATE_HOME").or_else(|| var("HOME").map(|home| home.join(".local/state")))
    }
}
