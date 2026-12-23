//! Sitka provides a single dependency for building desktop apps with GPUI.
//!
//! Mesa Hills Research publishes its fork of Zed's GPUI as `mhr-gpui` and the
//! `mhr-gpui-*` crates. Sitka depends on matching versions, so your
//! application needs only `sitka-gpui`. Import GPUI with `use sitka_gpui::*;`
//! or use the paths below to access individual layers:
//!
//! | Path            | Dependency key     | Feature          |
//! | --------------- | ------------------ | ---------------- |
//! | `sitka_gpui::*`   | `gpui`             | always           |
//! | `platform`      | `gpui_platform`    | desktop / web    |
//! | [`base`]        | `gpui-base`        | always           |
//! | [`component`]   | `gpui-component`   | `component` (on) |
//! | [`assets`]      | `sitka-gpui-assets`  | `assets` (on)    |
//! | `assets::fonts` | `sitka-gpui-assets`  | `fonts` (off)    |
//! | `writing`       | `sitka-gpui-writing` | `writing` (off)  |
//!
//! On desktop and web, `application` opens the platform. Mobile apps pass their
//! backend to `Application::with_platform`. Call [`init`] to initialize the
//! enabled layers:
//!
//! ```no_run
//! use sitka_gpui::*;
//!
//! actions!(hello, [Quit]);
//!
//! struct Hello;
//!
//! impl Render for Hello {
//!     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
//!         div().child("Hello, World!")
//!     }
//! }
//!
//! fn main() {
//!     sitka_gpui::application().run(|cx| {
//!         sitka_gpui::init(cx);
//!         sitka_gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
//!             .expect("failed to open window");
//!     });
//! }
//! ```
//!
//! See [`component`] for the same program with the styled component library.

/// Defines unit actions without a direct dependency named `gpui`.
///
/// The original GPUI macro uses `gpui::Action` for the derive. That path
/// doesn't resolve if you use GPUI only through Sitka.
#[macro_export]
macro_rules! actions {
    ($namespace:path, [ $( $(#[$attr:meta])* $name:ident),* $(,)? ]) => {
        $(
            #[derive(
                ::std::clone::Clone,
                ::std::cmp::PartialEq,
                ::std::default::Default,
                ::std::fmt::Debug,
                $crate::Action
            )]
            #[action(namespace = $namespace)]
            $(#[$attr])*
            pub struct $name;
        )*
    };
    ([ $( $(#[$attr:meta])* $name:ident),* $(,)? ]) => {
        $(
            #[derive(
                ::std::clone::Clone,
                ::std::cmp::PartialEq,
                ::std::default::Default,
                ::std::fmt::Debug,
                $crate::Action
            )]
            $(#[$attr])*
            pub struct $name;
        )*
    };
}

// Keep the GPUI API at the Kit root so applications can depend on
// `sitka-gpui` alone. Changing the underlying GPUI crates must not require
// applications to change imports.
//
// Keep the hidden `gpui` alias for compatibility. It names the Kit itself, so
// `sitka_gpui::gpui::Window` resolves to GPUI's `Window` through the glob below.
// Applications can use `extern crate sitka_gpui as gpui;` to resolve paths in
// GPUI macro output. Aliasing the underlying GPUI crate here would make that
// name ambiguous (E0659) after `use sitka_gpui::*;`.
//
// With `test-support`, preserve the re-export of GPUI's `#[sitka_gpui::test]`
// macro. Rust's built-in `#[test]` can't replace it. Import Kit types
// explicitly in test modules to avoid shadowing `#[test]`.
pub use ::gpui::*;

#[doc(hidden)]
pub use crate as gpui;

/// UI integration tests for real components in headless windows. Run the tests
/// with `#[sitka_gpui::test]`. Use this module to dispatch pointer and keyboard
/// events and check state, focus, layout, and callbacks.
#[cfg(feature = "test-support")]
pub mod test;

pub use ::gpui_base as base;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use ::gpui_platform as platform;
#[cfg(target_family = "wasm")]
pub use ::gpui_web as web;
pub use gpui_base::is_mobile;

/// The styled component library.
///
/// ```no_run
/// use sitka_gpui::component::button::*;
/// use sitka_gpui::*;
///
/// struct Hello;
///
/// impl Render for Hello {
///     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
///         div().child(Button::new("ok").primary().label("Let's Go!"))
///     }
/// }
///
/// fn main() {
///     sitka_gpui::application().run(|cx| {
///         sitka_gpui::init(cx);
///         sitka_gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
///             .expect("failed to open window");
///     });
/// }
/// ```
#[cfg(feature = "component")]
pub use ::gpui_component as component;

#[cfg(feature = "assets")]
pub use ::sitka_gpui_assets as assets;

/// Spell checking and learned word suggestions for textareas. `TextareaState`
/// uses the dictionary and spell checker to underline misspellings and displays
/// word suggestions as ghost text.
///
/// ```ignore
/// use sitka_gpui::writing::{Writing, WritingOptions};
///
/// let writing = Writing::load(WritingOptions::new().with_data_dir(data_dir), cx);
/// let textarea = cx.new(|cx| {
///     TextareaState::new(window, cx)
///         .spell_checker(writing.spell_checker())
///         .suggestion_provider(writing.word_suggestions())
/// });
/// ```
#[cfg(feature = "writing")]
pub use ::sitka_gpui_writing as writing;

/// Opens a window with a Base `Root` and returns the window handle and
/// application content. The builder should return the content rather than
/// another `Root`. The application handles quit and close actions and any
/// confirmation prompts.
///
/// Call [`init`] before opening application windows.
///
/// In an async context, call this inside `cx.update`.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<(AnyWindowHandle, Entity<V>)> {
    let mut built = None;
    let window = cx.open_window(options, |window, cx| {
        let view = build(window, cx);
        built = Some(view.clone());
        cx.new(|cx| base::Root::new(view, window, cx))
    })?;
    Ok((
        window.into(),
        built.expect("open_window ran its build closure"),
    ))
}

// Mobile applications provide their platform with `Application::with_platform`.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use ::gpui_platform::application;

/// Initializes every enabled layer. Call it once, before using anything else.
///
/// The `component` feature is on by default. With it, `init` calls
/// `gpui_component::init` to initialize both `gpui-component` and `gpui-base`.
/// Without it, `init` calls `gpui_base::init`.
pub fn init(cx: &mut App) {
    #[cfg(feature = "component")]
    gpui_component::init(cx);
    #[cfg(not(feature = "component"))]
    gpui_base::init(cx);
}

/// Observes elements in UI tests without adding a layout node. This has no
/// effect unless `test-support` is enabled.
pub use gpui_base::TestSupportExt;
