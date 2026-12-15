use gpui::{FontFeatures, Pixels, SharedString};

/// The application's own font choices, applied over every theme.
///
/// A theme sets its own fonts or restores the system defaults. Switching themes
/// would otherwise discard any fonts chosen in the application settings.
///
/// Set the choices once with
/// [`Theme::set_font_overrides`](super::Theme::set_font_overrides).
/// [`Theme::apply_config`](super::Theme::apply_config) reapplies them during
/// theme switches, changes between light and dark mode, and reloads of the
/// themes folder. An observer doesn't need to issue a second update.
///
/// Unset fields follow the theme. Themes leave monospace features to the
/// application, so unset features keep the font's defaults.
/// [`Root`](crate::Root) uses `font_size` as the window's rem size, so it also
/// controls application zoom.
///
/// ```ignore
/// Theme::update(cx, |theme| {
///     theme.set_font_overrides(
///         FontOverrides::new()
///             .with_font_family("Work Sans")
///             .with_font_size(px(16.) * zoom)
///             .with_mono_font_family("JetBrains Mono")
///             .with_mono_font_features(FontFeatures(Arc::new(vec![
///                 ("calt".into(), 0),
///                 ("liga".into(), 0),
///             ]))),
///     )
/// });
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontOverrides {
    font_family: Option<SharedString>,
    font_size: Option<Pixels>,
    mono_font_family: Option<SharedString>,
    mono_font_size: Option<Pixels>,
    mono_font_features: Option<FontFeatures>,
}

impl FontOverrides {
    /// Creates an empty set of overrides. All fonts follow the theme.
    pub fn new() -> Self {
        Self::default()
    }

    /// The UI font family, e.g. "Work Sans". Name a family that is installed
    /// or registered with `add_fonts`.
    pub fn with_font_family(mut self, family: impl Into<SharedString>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    /// Sets the base font size. This also sets the application's zoom through
    /// the rem size.
    pub fn with_font_size(mut self, size: Pixels) -> Self {
        self.font_size = Some(size);
        self
    }

    /// The monospace font family, used for code and key caps.
    pub fn with_mono_font_family(mut self, family: impl Into<SharedString>) -> Self {
        self.mono_font_family = Some(family.into());
        self
    }

    /// The monospace font size.
    pub fn with_mono_font_size(mut self, size: Pixels) -> Self {
        self.mono_font_size = Some(size);
        self
    }

    /// The OpenType features of the monospace font, e.g. `calt` and `liga`
    /// set to 0 to show code without ligatures. They apply wherever the
    /// components set text in the monospace font, in code blocks and inline
    /// code of text views, diffs, code editors, and key caps.
    pub fn with_mono_font_features(mut self, features: FontFeatures) -> Self {
        self.mono_font_features = Some(features);
        self
    }

    /// The UI font family, when overridden.
    pub fn font_family(&self) -> Option<&SharedString> {
        self.font_family.as_ref()
    }

    /// The base font size, when overridden.
    pub fn font_size(&self) -> Option<Pixels> {
        self.font_size
    }

    /// The monospace font family, when overridden.
    pub fn mono_font_family(&self) -> Option<&SharedString> {
        self.mono_font_family.as_ref()
    }

    /// The monospace font size, when overridden.
    pub fn mono_font_size(&self) -> Option<Pixels> {
        self.mono_font_size
    }

    /// The monospace font's OpenType features, when overridden.
    pub fn mono_font_features(&self) -> Option<&FontFeatures> {
        self.mono_font_features.as_ref()
    }

    /// Whether every font follows the theme.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
