use std::sync::Arc;

use crate::{
    ActiveTheme, Sizable, Size, StyledExt as _,
    ink::{ink_box, svg_data_ink, svg_ink},
};
use gpui::{
    AbsoluteLength, AnyElement, App, AppContext, Context, DefiniteLength, Edges, Entity, Hsla,
    IntoElement, Length, Pixels, Radians, Render, RenderOnce, SharedString, StyleRefinement,
    Styled, Svg, Transformation, Window, prelude::FluentBuilder as _, rems, svg,
};
pub use gpui_kit_assets::IconNamed;

// Preserve the original enum (including exhaustive matches and inherent view)
// while the complete, shared catalog is owned by gpui-kit-assets.
macro_rules! component_icon_names {
    ($($name:ident => $path:literal,)*) => {
        /// Default component icon names, retained for source compatibility.
        /// For the complete Lucide catalog, use `gpui_kit_assets::IconName`.
        #[derive(Clone, IntoElement)]
        pub enum IconName {
            $($name,)*
        }

        impl From<IconName> for gpui_kit_assets::IconName {
            fn from(name: IconName) -> Self {
                match name {
                    $(IconName::$name => Self::$name,)*
                }
            }
        }

        impl IconNamed for IconName {
            fn path(self) -> SharedString {
                match self { $(Self::$name => $path,)* }.into()
            }
        }
    };
}

gpui_kit_assets::__component_icon_names!(component_icon_names);

impl IconName {
    /// Return the icon as an Entity<Icon>.
    pub fn view(self, cx: &mut App) -> Entity<Icon> {
        Icon::build(self).view(cx)
    }
}

impl From<IconName> for AnyElement {
    fn from(name: IconName) -> Self {
        Icon::build(name).into_any_element()
    }
}

impl RenderOnce for IconName {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        Icon::build(self)
    }
}

impl<T: IconNamed> From<T> for Icon {
    fn from(value: T) -> Self {
        Icon::build(value)
    }
}

/// Component view construction for the shared `gpui_kit_assets::IconName`.
/// The legacy component `IconName` retains its inherent `view` method.
pub trait IconNameExt {
    fn view(self, cx: &mut App) -> Entity<Icon>;
}

impl IconNameExt for gpui_kit_assets::IconName {
    fn view(self, cx: &mut App) -> Entity<Icon> {
        Icon::build(self).view(cx)
    }
}

#[derive(Clone, PartialEq)]
pub(crate) enum IconSource {
    Path(SharedString),
    Data(Arc<[u8]>),
}

#[derive(Clone, IntoElement)]
pub struct Icon {
    style: StyleRefinement,
    source: IconSource,
    text_color: Option<Hsla>,
    size: Option<Size>,
    transformation: Option<Transformation>,
    trim_to_ink: bool,
}

impl Default for Icon {
    fn default() -> Self {
        Self {
            style: StyleRefinement::default(),
            source: IconSource::Path("".into()),
            text_color: None,
            size: None,
            transformation: None,
            trim_to_ink: false,
        }
    }
}

impl Icon {
    pub fn new(icon: impl Into<Icon>) -> Self {
        icon.into()
    }

    fn build(name: impl IconNamed) -> Self {
        Self::default().path(name.path())
    }

    /// Set the icon path of the Assets bundle
    ///
    /// For example: `icons/foo.svg`
    /// Replaces any previously set path or SVG data.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.source = IconSource::Path(path.into());
        self
    }

    /// Set raw SVG bytes without registering an asset path.
    ///
    /// Copies the bytes into shared storage; the input need not be static.
    /// Cloning the icon shares those bytes. Replaces any previously set path or data.
    /// Parsing and rendering follow GPUI's SVG behavior.
    ///
    /// ```
    /// use gpui_component::Icon;
    ///
    /// let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
    ///     <path d="M4 12h16" stroke="currentColor"/>
    /// </svg>"#;
    /// let icon = Icon::default().data(bytes);
    /// ```
    pub fn data(mut self, data: &[u8]) -> Self {
        self.source = IconSource::Data(Arc::from(data));
        self
    }

    #[cfg(any(target_os = "macos", target_os = "windows", test))]
    pub(crate) fn source_ref(&self) -> &IconSource {
        &self.source
    }

    /// Whether `other` takes up exactly the same space as this icon. The
    /// source, color and transformation change only what it paints.
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.style == other.style
            && self.size == other.size
            && self.trim_to_ink == other.trim_to_ink
            && (!self.trim_to_ink || self.source == other.source)
    }

    /// Lays the icon out by its drawing rather than its view box, so that alignment, gaps and
    /// padding around it measure from what it paints. It still paints over its whole size. An
    /// icon with a transformation, such as a disclosure chevron that turns, lays out by the
    /// square centred on its drawing, which holds the drawing at any quarter turn, so nothing
    /// beside it moves when it turns.
    pub fn trim_to_ink(mut self) -> Self {
        self.trim_to_ink = true;
        self
    }

    /// The size the icon takes in `window`, when it is set in pixels or rems or comes from the
    /// text size.
    pub fn laid_out_size(&self, window: &Window) -> Option<gpui::Size<Pixels>> {
        let text_size = window.text_style().font_size.to_pixels(window.rem_size());
        self.box_size(text_size, window.rem_size())
    }

    /// How far the icon's drawing sits inside its box, at its size in `window`, or for an icon
    /// with a transformation, the square centred on its drawing. `None` when its SVG doesn't load
    /// or draws nothing, or its size isn't in pixels or rems.
    pub fn ink(&self, window: &Window, cx: &mut App) -> Option<Edges<Pixels>> {
        let text_size = window.text_style().font_size.to_pixels(window.rem_size());
        let size = self.box_size(text_size, window.rem_size())?;
        let ink = match &self.source {
            IconSource::Path(path) => svg_ink(path, size, window, cx),
            IconSource::Data(data) => svg_data_ink(data, size, window, cx),
        }?;
        Some(if self.transformation.is_some() {
            square_ink(ink, size)
        } else {
            ink
        })
    }

    /// The size `into_svg` gives the icon, when it is absolute.
    fn box_size(&self, text_size: Pixels, rem_size: Pixels) -> Option<gpui::Size<Pixels>> {
        let side = |length: Option<Length>| match length {
            None => Some(text_size),
            Some(Length::Definite(DefiniteLength::Absolute(length))) => {
                Some(length.to_pixels(rem_size))
            }
            Some(_) => None,
        };
        let square = |length: AbsoluteLength| {
            let side = length.to_pixels(rem_size);
            Some(gpui::size(side, side))
        };
        match self.size {
            Some(Size::Size(side)) => square(side.into()),
            Some(Size::XSmall) => square(rems(0.75).into()),
            Some(Size::Small) => square(rems(0.875).into()),
            Some(Size::Medium) => square(rems(1.).into()),
            Some(Size::Large) => square(rems(1.5).into()),
            None => Some(gpui::size(
                side(self.style.size.width)?,
                side(self.style.size.height)?,
            )),
        }
    }

    /// Create a new view for the icon
    pub fn view(self, cx: &mut App) -> Entity<Icon> {
        cx.new(|_| self)
    }

    /// Set the SVG transformation, replacing any previous transformation or rotation.
    pub fn transform(mut self, transformation: gpui::Transformation) -> Self {
        self.transformation = Some(transformation);
        self
    }

    pub fn empty() -> Self {
        Self::default()
    }

    /// Rotate the icon by the given angle
    ///
    /// Replaces any previous transformation or rotation.
    pub fn rotate(mut self, radians: impl Into<Radians>) -> Self {
        self.transformation = Some(Transformation::rotate(radians));
        self
    }

    fn into_svg(self, text_size: Pixels, fallback_color: Hsla) -> Svg {
        let text_color = self.text_color.unwrap_or(fallback_color);
        let has_base_size = self.style.size.width.is_some() || self.style.size.height.is_some();

        svg()
            .map(|mut this| {
                *this.style() = self.style;
                this
            })
            .flex_shrink_0()
            .text_color(text_color)
            .when(!has_base_size, |this| this.size(text_size))
            .when_some(self.size, |this, size| match size {
                Size::Size(px) => this.size(px),
                Size::XSmall => this.size_3(),
                Size::Small => this.size_3p5(),
                Size::Medium => this.size_4(),
                Size::Large => this.size_6(),
            })
            .map(|this| match self.source {
                IconSource::Path(path) => this.path(path),
                IconSource::Data(data) => this.data(&data),
            })
            .when_some(self.transformation, |this, transformation| {
                this.with_transformation(transformation)
            })
    }
}

/// The insets of the square centred on the ink `insets` leave in a box of `size`.
fn square_ink(insets: Edges<Pixels>, size: gpui::Size<Pixels>) -> Edges<Pixels> {
    let width = size.width - insets.left - insets.right;
    let height = size.height - insets.top - insets.bottom;
    let grow = |span: Pixels| (width.max(height) - span) / 2.;
    Edges {
        top: insets.top - grow(height),
        right: insets.right - grow(width),
        bottom: insets.bottom - grow(height),
        left: insets.left - grow(width),
    }
}

impl Styled for Icon {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }

    fn text_color(mut self, color: impl Into<Hsla>) -> Self {
        self.text_color = Some(color.into());
        self
    }
}

impl Sizable for Icon {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = window.text_style().color;
        self.into_laid_out(color, window, cx)
    }
}

impl Icon {
    /// The SVG, laid out by its ink when asked.
    fn into_laid_out(mut self, fallback_color: Hsla, window: &Window, cx: &mut App) -> AnyElement {
        let text_size = window.text_style().font_size.to_pixels(window.rem_size());
        let trim = self
            .trim_to_ink
            .then(|| {
                self.box_size(text_size, window.rem_size())
                    .zip(self.ink(window, cx))
            })
            .flatten();
        let Some((size, insets)) = trim else {
            return self.into_svg(text_size, fallback_color).into_any_element();
        };
        // The ink box takes the icon's own style but its size, and the drawing keeps the size.
        let mut style = std::mem::take(&mut self.style);
        style.size = Default::default();
        let mut drawing = self;
        drawing.size = None;
        drawing.style.size.width = Some(size.width.into());
        drawing.style.size.height = Some(size.height.into());
        ink_box(
            drawing.into_svg(text_size, fallback_color),
            size,
            insets,
            window,
        )
        .refine_style(&style)
        .into_any_element()
    }
}

impl From<Icon> for AnyElement {
    fn from(val: Icon) -> Self {
        val.into_any_element()
    }
}

impl Render for Icon {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = cx.theme().foreground;
        self.clone().into_laid_out(color, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};

    const SVG: &[u8] = include_bytes!("../../assets/assets/icons/arrow-up.svg");

    #[test]
    fn test_icon_builder_preserves_owned_data_and_transform_on_clone() {
        let transformation = Transformation::scale(size(0.5, 0.5))
            .with_rotation(gpui::radians(std::f32::consts::FRAC_PI_2));
        let icon = {
            let bytes = SVG.to_vec();
            Icon::default()
                .data(&bytes)
                .large()
                .text_color(gpui::red())
                .transform(transformation)
        };
        let cloned = icon.clone();
        let (IconSource::Data(original), IconSource::Data(copy)) = (&icon.source, &cloned.source)
        else {
            panic!("cloning must preserve the data source");
        };
        assert_eq!(copy.as_ref(), SVG);
        assert!(Arc::ptr_eq(original, copy));
        assert_eq!(cloned.transformation, Some(transformation));
        assert_eq!(cloned.size, icon.size);
        assert_eq!(cloned.text_color, icon.text_color);

        let mut svg = cloned.into_svg(px(12.), gpui::blue());
        assert_eq!(svg.style().text.color, Some(gpui::red()));
        assert_eq!(svg.style().size.width, Some(gpui::rems(1.5).into()));

        let rotated = icon.rotate(gpui::radians(std::f32::consts::PI)).clone();
        assert_eq!(
            rotated.transformation,
            Some(Transformation::rotate(gpui::radians(std::f32::consts::PI)))
        );
    }

    #[test]
    fn a_turning_icon_lays_out_by_the_square_around_its_drawing() {
        // A drawing 4 wide and 8 tall in the middle of a 16 px box.
        let insets = Edges {
            top: px(4.),
            right: px(6.),
            bottom: px(4.),
            left: px(6.),
        };
        let square = square_ink(insets, size(px(16.), px(16.)));
        assert_eq!(square, Edges::all(px(4.)));
    }

    #[test]
    fn test_icon_source_builders_replace_previous_source() {
        let icon = Icon::new(IconName::Search).data(SVG);
        assert!(matches!(icon.source_ref(), IconSource::Data(bytes) if bytes.as_ref() == SVG));

        let icon = icon.path("icons/replacement.svg");
        assert!(
            matches!(icon.source_ref(), IconSource::Path(path) if path == "icons/replacement.svg")
        );

        let icon = icon.data(SVG).data(b"replacement");
        assert!(
            matches!(icon.source_ref(), IconSource::Data(bytes) if bytes.as_ref() == b"replacement")
        );

        let icon = icon.path("");
        assert!(matches!(icon.source_ref(), IconSource::Path(path) if path.is_empty()));
    }
}
