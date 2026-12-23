//! Bundled Lucide icons shared by Sitka presentation and behavior layers.
//!
//! [`IconName`] and [`IconNamed`] do not depend on GPUI Component. Register
//! [`Assets`] for the default component bundle, or [`AllAssets`] for the full
//! catalog. Applications can provide their own source for additional icons.

mod icon;
pub use icon::{IconName, IconNamed};

#[cfg(feature = "fonts")]
pub mod fonts;

/// Embedded SVG icons for GPUI Component's [IconName].
///
/// ## Usage
///
/// ```rust,no_run
/// use sitka_gpui_assets::Assets;
///
/// let app = gpui_platform::application().with_assets(Assets);
/// ```
///
/// ## Platform Differences
///
/// - On native desktops, RustEmbed embeds icons in the binary.
/// - On the web, `reqwest` downloads each icon from the configured endpoint on
///   first use and caches it in memory. Keeping icons out of the WebAssembly
///   bundle makes it much smaller.
#[cfg(not(target_family = "wasm"))]
mod native_assets;

#[cfg(target_family = "wasm")]
mod wasm_assets;

#[cfg(not(target_family = "wasm"))]
pub use native_assets::{AllAssets, Assets};

#[cfg(target_family = "wasm")]
pub use wasm_assets::Assets;

/// On WebAssembly the full catalog uses the same on-demand downloads.
#[cfg(target_family = "wasm")]
pub use wasm_assets::Assets as AllAssets;

// Public only so exported macros can resolve dependencies in downstream crates,
// including applications that depend solely on the sitka-gpui umbrella crate.
#[doc(hidden)]
pub mod __private {
    pub use crate::icon::embedded::*;
    pub use gpui::{AssetSource, Result, SharedString};
}

/// Embeds only the selected icons in a native or WebAssembly application.
///
/// ```ignore
/// use sitka_gpui::assets::{icon_assets, IconName};
/// icon_assets!(AppAssets, [Search, Check]);
/// // sitka_gpui::application().with_assets(AppAssets)
/// ```
///
/// The source borrows SVG bytes from static storage without copying them or
/// building a runtime cache. It returns `Ok(None)` for unlisted paths. Combine
/// it with `Assets` to keep the default icons for components.
#[macro_export]
macro_rules! icon_assets {
    ($vis:vis $name:ident, [$($icon:ident),* $(,)?]) => {
        #[derive(Clone, Copy, Debug, Default)]
        $vis struct $name;

        impl $crate::__private::AssetSource for $name {
            fn load(&self, path: &str) -> $crate::__private::Result<Option<::std::borrow::Cow<'static, [u8]>>> {
                $(if path == $crate::__private::$icon.0 {
                    return Ok(Some(::std::borrow::Cow::Borrowed($crate::__private::$icon.1)));
                })*
                let _ = path;
                Ok(None)
            }

            fn list(&self, path: &str) -> $crate::__private::Result<::std::vec::Vec<$crate::__private::SharedString>> {
                let paths: &[&str] = &[$($crate::__private::$icon.0),*];
                Ok(paths.iter().copied().filter(|name| name.starts_with(path)).map(Into::into).collect())
            }
        }
    };
}
