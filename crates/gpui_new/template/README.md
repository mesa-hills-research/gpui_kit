# {{display_name}}

{{display_name}} runs on macOS, Windows, and Linux. It uses
[GPUI](https://www.gpui.rs) and [GPUI Kit](https://github.com/mesa-hills-research/gpui_kit).

## Running it

```sh
cargo run
```

Debug builds log to the terminal. Release builds (`cargo run --release`) write a log file in
`{{app_id}}` under the platform's log folder. Set the log level with `RUST_LOG`.

| Platform | Log folder | Build requirements |
|---|---|---|
| macOS | `~/Library/Logs` | Xcode |
| Windows | `%LOCALAPPDATA%` | Visual Studio C++ build tools |
| Linux | `$XDG_STATE_HOME` or `~/.local/state` by default | C compiler and development packages for fontconfig, Wayland, xkbcommon, and X11 |

On Ubuntu the packages are `libfontconfig-dev libwayland-dev libxkbcommon-x11-dev libx11-xcb-dev`.

## Project files

| Path | What it holds |
|---|---|
| `src/main.rs` | App name and ID, logging, and startup |
| `src/chrome.rs` | Window options and `can_close`. All close requests go through this check. |
| `src/menus.rs` | Actions, key bindings, and menus |
| `src/title_bar.rs` | The title bar with its menus and buttons |
| `src/workspace.rs` | The root view for the window's content |
| `build.rs` | Embeds `assets/icon.ico` in Windows builds |
| `assets/` | The app icon in SVG and Windows `.ico` formats |
| `packaging/linux/` | The desktop entry and icon for Linux |

## The window on each platform

Title bar buttons and menus use `title_bar_item` so a click won't start a window drag.

### macOS

Content extends under a transparent title bar. The traffic lights sit in the app's bar.
The menus appear in the system menu bar. The app menu includes About, Settings, Services, Hide,
and Quit. Closing the last window leaves the app running. Click the Dock icon to open a new
window.

### Windows

The app draws the title bar, menus, and minimize, maximize, and close buttons. Windows handles
dragging, snapping, snap layouts on the maximize button, the window menu, and Alt+F4. Release
builds start without a console.

### Linux

The app draws its own frame, title bar, menus, and window buttons on every desktop. Floating
windows have a shadow and resize edges.

## Linux desktop entry

The desktop entry gives the app its name and icon in launchers and window lists. Install it, the
icon, and the binary for your user:

```sh
cargo build --release
install -Dm755 target/release/{{crate_name}} ~/.local/bin/{{crate_name}}
install -Dm644 packaging/linux/{{app_id}}.desktop ~/.local/share/applications/{{app_id}}.desktop
install -Dm644 packaging/linux/{{app_id}}.png ~/.local/share/icons/hicolor/256x256/apps/{{app_id}}.png
```

## Icons

`assets/icon.svg` is a placeholder. Replace it, then regenerate `assets/icon.ico` (16 to 256 px)
and `packaging/linux/{{app_id}}.png` (256 px) from it.
