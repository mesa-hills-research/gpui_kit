# New apps with gpui_new

`gpui_new` generates a GPUI app that looks and behaves like a native app on macOS, Windows, and
Linux from the first build. The app has a custom title bar with platform window controls,
platform menus, a frame on every Linux desktop, and an app icon. Release builds log to a file.

## Usage

```sh
cargo install --git https://github.com/mesa-hills-research/gpui_kit gpui_new
gpui_new <PATH> [--name <NAME>] [--app-id <ID>] [--no-git]
```

| Argument | Meaning |
|---|---|
| `PATH` | An empty directory or one that doesn't exist yet. The last path component gives the crate its name. The generator lowercases ASCII letters, keeps digits and underscores, and replaces other characters with hyphens. It collapses consecutive hyphens and trims leading and trailing hyphens and underscores. `My App` becomes `my-app`. |
| `--name` | The name in menus, window titles, and the About dialog. Defaults to the crate name in title case, for example `My App`. |
| `--app-id` | A reverse-DNS ID like `com.example.MyApp`. Linux uses it for the app ID and desktop file name, Windows for the AppUserModelID, and macOS for the bundle ID. |
| `--no-git` | Skip `git init`. By default it runs if Git is installed and `PATH` is outside a repository. |

The default app ID starts with `com.example.`. The generator capitalizes the first letter of
each word in the display name and joins the words without spaces, hyphens, or underscores.
If the result doesn't start with an ASCII letter or contains anything other than ASCII letters
and digits, the generator uses the crate name instead.

## The app

```
Cargo.toml          gpui-kit from crates.io, logging, the Windows icon tool
build.rs            embeds the icon and app name in Windows executables
src/main.rs         the app's name and id, logging, startup
src/chrome.rs       window options and can_close, the one close check
src/menus.rs        actions, key bindings and the menus
src/title_bar.rs    the title bar with its menus and buttons
src/workspace.rs    the window's root view
assets/             the icon as SVG and Windows .ico
packaging/linux/    <app id>.desktop and a 256 px icon
README.md
.gitignore
```

| | macOS | Windows | Linux |
|---|---|---|---|
| Title bar | Transparent with traffic lights and the window title | The app draws menus and caption buttons. Windows treats the buttons as native and offers snap layouts on maximize. | The app draws menus and the buttons supported by the compositor. |
| Menus | The system menu bar starts with the app menu (About, Settings, Services, Hide, and Quit), followed by File, Edit, and Window. | File, Edit, and Help in the title bar | As on Windows |
| Frame | System | System shadow, rounded corners, and resize borders | The app draws the shadow, border, and resize edges on GNOME, KDE, Sway, and X11. |
| Closing | The close button, ⌘W, and ⌘Q call `can_close`. Closing the last window keeps the app running. Click the Dock icon to open a new window. | The close button, Alt+F4, and Ctrl+Q call `can_close`. | The close button, the compositor, and Ctrl+Q call `can_close`. |
| Other features | | Release builds have no console window. Explorer and Task Manager show the app icon and name. | `app_id` matches the desktop entry. |

On all three platforms the app follows the system's light or dark appearance. Debug builds log
to the terminal. Release builds log to `<APP_ID>/<crate>.log` in the platform's log folder.

Wrap clickable title bar content in `title_bar_item` to prevent a click from starting a window
drag. Use `can_close` to ask about unsaved work.

## The kit version

The generated `Cargo.toml` depends on `gpui-kit` from crates.io under its package name
`mhr-gpui-kit`. The version matches the kit used to build the generator so the template and
kit work together. `cargo update` can upgrade to later releases in the same minor version,
for example from 0.8.1 to 0.8.2.

The kit pins the published `mhr-gpui` crates. The app needs neither a direct GPUI dependency
nor a patch for one.

To build an app against a local checkout of the kit, add a patch to the app's `Cargo.toml` or to
its `.cargo/config.toml`:

```toml
[patch.crates-io]
mhr-gpui-kit = { path = "../gpui_kit/crates/kit" }
```

## Changing the template

The generator embeds `crates/gpui_new/template` at compile time. Text files support the
placeholders `{{crate_name}}`, `{{display_name}}`, `{{app_id}}`, `{{year}}`, and `{{kit_version}}`.
Register each new file in `FILES` in `src/lib.rs`. To test the template, run:

```sh
cargo test -p gpui_new
```
