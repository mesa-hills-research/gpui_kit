//! Keeps the theme's UI family on the font GPUI actually draws it with.
//!
//! GPUI maps the virtual default `.SystemUIFont` to a platform family name. If
//! the family is missing, GPUI tries its fallback list. Most Linux desktops
//! lack the mapped font.
//!
//! Each missing family adds work to every text run in every frame. GPUI caches
//! the failed lookup but allocates and formats the error again on each cache
//! hit, including for missing fallbacks.
//!
//! This probe asks GPUI once which family `.SystemUIFont` resolves to. If GPUI
//! uses an installed fallback, the theme names it directly. Later lookups hit
//! the cache without changing how text appears. Explicit choices from an
//! application or theme file are used as given.
//!
//! GPUI panics if neither `.SystemUIFont` nor any fallback family is installed.
//! On the web, the text system starts empty and sees only fonts the application
//! adds, usually after `init`. The probe skips the lookup until there is a font
//! to resolve.

use std::sync::OnceLock;

use gpui::{App, SharedString, font};

use super::mono_font::installed_font_names;

/// The virtual family GPUI resolves on every platform.
const SYSTEM_UI_FONT: &str = ".SystemUIFont";

/// The installed family `.SystemUIFont` resolves to, once
/// [`resolve_default_font`] has found one. The fonts a process can use do not
/// change while it runs.
static RESOLVED: OnceLock<SharedString> = OnceLock::new();

/// If the theme specifies no UI family, use the installed family that
/// `.SystemUIFont` resolves to. Until it's known, use `.SystemUIFont`.
pub(super) fn default_font_family() -> SharedString {
    RESOLVED
        .get()
        .cloned()
        .unwrap_or_else(|| SYSTEM_UI_FONT.into())
}

/// Replaces `.SystemUIFont` on the global theme with the installed family GPUI
/// resolves it to, when that differs. Any other family is left alone.
pub(super) fn resolve_default_font(cx: &mut App) {
    if cx.global::<super::Theme>().font_family != SYSTEM_UI_FONT {
        return;
    }
    let installed = installed_font_names(cx);
    if installed.is_empty() {
        return;
    }
    let text_system = cx.text_system();
    let resolved = text_system
        .get_font_for_id(text_system.resolve_font(&font(SYSTEM_UI_FONT)))
        .map(|font| font.family);
    let Some(family) = substitute(SYSTEM_UI_FONT, resolved.as_deref(), installed) else {
        return;
    };
    tracing::info!("UI font {SYSTEM_UI_FONT:?} resolves to {family:?}, naming it on the theme.");
    let _ = RESOLVED.set(family.clone());
    cx.global_mut::<super::Theme>().font_family = family;
}

/// Replace `requested` with the family GPUI resolved only if it's different and
/// installed.
fn substitute(
    requested: &str,
    resolved: Option<&str>,
    installed: &[String],
) -> Option<SharedString> {
    let resolved = resolved.filter(|resolved| *resolved != requested)?;
    installed
        .iter()
        .any(|name| name == resolved)
        .then(|| resolved.to_string().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn keeps_the_system_font_when_it_resolves_to_itself() {
        let installed = names(&["Noto Sans", ".SystemUIFont"]);
        assert_eq!(
            substitute(".SystemUIFont", Some(".SystemUIFont"), &installed),
            None
        );
    }

    #[test]
    fn names_the_installed_family_the_system_font_fell_back_to() {
        let installed = names(&["Noto Sans", "DejaVu Sans"]);
        assert_eq!(
            substitute(".SystemUIFont", Some("Noto Sans"), &installed),
            Some(SharedString::from("Noto Sans"))
        );
    }

    #[test]
    fn keeps_the_system_font_when_the_resolved_family_is_not_installed() {
        let installed = Vec::new();
        assert_eq!(
            substitute(".SystemUIFont", Some("Noto Sans"), &installed),
            None
        );
        assert_eq!(substitute(".SystemUIFont", None, &installed), None);
    }
}
