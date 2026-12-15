//! Keeps the theme's default monospace family on a font the machine has.
//!
//! GPUI panics the first time it lays out a line in a missing font family.
//! `Font::fallbacks` supplies missing glyphs only after the family loads. The
//! theme specifies the platform default by name, so a missing font would cause
//! a crash on the first code block. Before layout, this probe replaces a
//! missing default with an installed alternative.
//!
//! The probe checks only the platform default. It preserves explicit choices
//! from the application or theme file. Applications often embed these fonts
//! with `add_fonts`. Windows also lists families under localized names, so
//! looking up a CJK font by its English name can miss an installed font.

use gpui::{App, SharedString};
use gpui_base::TypographyTokens;
use std::sync::OnceLock;

/// Monospace families tried, in order, when the platform default is missing.
const MONO_FONT_ALTERNATES: &[&str] = if cfg!(target_os = "macos") {
    &["Monaco", "Courier New"]
} else if cfg!(target_os = "windows") {
    &["Cascadia Mono", "Courier New"]
} else {
    &["Noto Sans Mono", "Liberation Mono", "Ubuntu Mono"]
};

/// The virtual family GPUI resolves on every platform. Used when neither the
/// default nor an alternative is installed.
const SYSTEM_UI_FONT: &str = ".SystemUIFont";

/// The monospace family the theme picks when none is configured.
pub(super) fn default_mono_font_family() -> SharedString {
    TypographyTokens::default().mono
}

/// The installed stand-in for the platform default, once
/// [`resolve_default_mono_font`] has looked for it.
static RESOLVED: OnceLock<SharedString> = OnceLock::new();

/// If the theme specifies no monospace family, use the installed substitute for
/// the platform default. Until it's known, use the platform default.
pub(super) fn default_installed_mono_font_family() -> SharedString {
    RESOLVED
        .get()
        .cloned()
        .unwrap_or_else(default_mono_font_family)
}

/// Replaces the platform-default monospace family on the global theme with one
/// that is installed. A family chosen explicitly is left alone.
pub(super) fn resolve_default_mono_font(cx: &mut App) {
    if cx.global::<super::Theme>().mono_font_family != default_mono_font_family() {
        return;
    }
    let family = installed_default_mono_font_family(cx);
    cx.global_mut::<super::Theme>().mono_font_family = family;
}

/// The installed stand-in for the platform default, resolved once per process.
fn installed_default_mono_font_family(cx: &App) -> SharedString {
    RESOLVED
        .get_or_init(|| {
            let default = default_mono_font_family();
            let family = first_installed(&default, MONO_FONT_ALTERNATES, installed_font_names(cx));
            if family != default {
                tracing::warn!(
                    "Monospace font {default:?} is not installed, using {family:?} instead."
                );
            }
            family
        })
        .clone()
}

/// The families installed on the machine, listed once per process.
///
/// Enumerating fonts takes about 100 ms on macOS. Cache the result because the
/// system fonts stay the same for the life of the process.
pub(super) fn installed_font_names(cx: &App) -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| cx.text_system().all_font_names())
}

/// `default` when it is installed, else the first installed alternate, else
/// `.SystemUIFont`.
fn first_installed(default: &str, alternates: &[&str], installed: &[String]) -> SharedString {
    std::iter::once(default)
        .chain(alternates.iter().copied())
        .find(|candidate| installed.iter().any(|name| name == candidate))
        .unwrap_or(SYSTEM_UI_FONT)
        .to_string()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn keeps_the_default_when_it_is_installed() {
        let installed = names(&["Monaco", "Menlo", ".SystemUIFont"]);
        assert_eq!(
            first_installed("Menlo", &["Monaco"], &installed),
            SharedString::from("Menlo")
        );
    }

    #[test]
    fn falls_through_the_alternates_in_order() {
        let installed = names(&["Courier New", "Monaco", ".SystemUIFont"]);
        assert_eq!(
            first_installed("Menlo", &["Monaco", "Courier New"], &installed),
            SharedString::from("Monaco")
        );
    }

    #[test]
    fn falls_back_to_the_system_font_when_nothing_is_installed() {
        let installed = names(&["Helvetica", ".SystemUIFont"]);
        assert_eq!(
            first_installed("Menlo", &["Monaco"], &installed),
            SharedString::from(".SystemUIFont")
        );
    }
}
