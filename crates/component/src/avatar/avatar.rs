use gpui::{
    App, ElementId, Hsla, ImageSource, InteractiveElement, Interactivity, IntoElement, ObjectFit,
    ParentElement as _, RenderOnce, SharedString, StyleRefinement, Styled, StyledImage as _,
    Window, div, prelude::FluentBuilder,
};
use gpui_base::{Avatar as BaseAvatar, AvatarFallback, AvatarImage};

use crate::{
    ActiveTheme, Icon, IconName, Sizable, Size, StyledExt, ThemeStyled as _,
    avatar::{AvatarSized as _, avatar_size},
    oklch,
};

/// A person's picture, or their initials.
///
/// The initials show until the picture has loaded, and stay if it can't be loaded. Set the size with
/// [`Sizable`]. See [`avatar_size`] for the size in pixels.
#[derive(IntoElement)]
pub struct Avatar {
    base: BaseAvatar,
    style: StyleRefinement,
    src: Option<ImageSource>,
    name: Option<SharedString>,
    short_name: SharedString,
    accessibility_label: Option<SharedString>,
    placeholder: Icon,
    size: Size,
}

impl Avatar {
    pub fn new() -> Self {
        Self {
            base: BaseAvatar::new(),
            style: StyleRefinement::default(),
            src: None,
            name: None,
            short_name: SharedString::default(),
            accessibility_label: None,
            placeholder: Icon::new(IconName::User),
            size: Size::Medium,
        }
    }

    /// The mark of an [`super::AvatarGroup`] for the avatars that it doesn't show.
    pub(super) fn more(label: impl Into<SharedString>) -> Self {
        Self {
            short_name: "⋯".into(),
            accessibility_label: Some(label.into()),
            ..Self::new()
        }
    }

    /// Set a stable ID, with which assistive technology finds the avatar by its name.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.base.interactivity().element_id = Some(id.into());
        self
    }

    /// Give the avatar an ID unless it has one.
    pub(super) fn or_id(mut self, id: impl Into<ElementId>) -> Self {
        self.base
            .interactivity()
            .element_id
            .get_or_insert_with(|| id.into());
        self
    }

    /// Set the image source for the avatar. A picture that isn't square fills the avatar too.
    pub fn src(mut self, source: impl Into<ImageSource>) -> Self {
        self.src = Some(source.into());
        self
    }

    /// Set the person's name. It gives the avatar its initials, their color, and the name that
    /// assistive technology reads if the avatar has an ID.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        let name: SharedString = name.into();
        self.short_name = extract_text_initials(&name).into();
        self.name = (!self.short_name.is_empty()).then_some(name);
        self
    }

    /// Set what assistive technology reads instead of the name.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Set the placeholder icon. Defaults to [`IconName::User`].
    pub fn placeholder(mut self, icon: impl Into<Icon>) -> Self {
        self.placeholder = icon.into();
        self
    }
}

impl Sizable for Avatar {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Styled for Avatar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl InteractiveElement for Avatar {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl RenderOnce for Avatar {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let corner_radii = self.style.corner_radii.clone();
        let mut inner_style = StyleRefinement::default();
        inner_style.corner_radii = corner_radii;

        let image = self
            .src
            .map(AvatarImage::new)
            .filter(|image| image.is_loaded(window, cx));
        // The tinted outline belongs to the initials. An image, or the anonymous
        // placeholder, keeps the neutral border.
        let identity = (self.name.is_some() && image.is_none())
            .then(|| IdentityColor::new(&self.short_name, cx));
        let border_color = identity.map_or(cx.theme().border, |identity| identity.border);
        let has_id = self.base.interactivity().element_id.is_some();
        let label = self.accessibility_label.or(self.name).filter(|_| has_id);

        let fallback = AvatarFallback::new()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full_style(cx)
            .overflow_hidden()
            .when_some(identity, |this, identity| {
                this.bg(identity.background).text_color(identity.foreground)
            })
            .map(|this| {
                if self.short_name.is_empty() {
                    this.text_size(avatar_size(self.size) * 0.6)
                        .child(self.placeholder)
                } else {
                    this.child(div().avatar_text_size(self.size).child(self.short_name))
                }
            })
            .refine_style(&inner_style);

        self.base
            .relative()
            .size(avatar_size(self.size))
            .flex_shrink_0()
            .rounded_full_style(cx)
            .overflow_hidden()
            .bg(cx.theme().tokens.secondary)
            .text_color(cx.theme().background)
            .border_1()
            .border_color(border_color)
            .fallback(fallback)
            .when_some(image, |this, image| {
                this.image(
                    image
                        // In the flow, a picture that's taller than wide would stick out below.
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded_full_style(cx)
                        .refine_style(&inner_style),
                )
            })
            .when_some(label, |this, label| this.accessibility_label(label))
            .refine_style(&self.style)
    }
}

/// The initials determine the fallback colors so the same person always gets
/// the same colors.
///
/// The palette uses 12 evenly spaced OkLCH hues at a fixed lightness and
/// chroma. Rotating the hue in HSL changes the perceived brightness. OkLCH
/// gives the avatars a consistent visual weight and keeps the text legible on
/// every hue.
#[derive(Debug, Clone, Copy, PartialEq)]
struct IdentityColor {
    background: Hsla,
    foreground: Hsla,
    border: Hsla,
}

impl IdentityColor {
    const HUES: u32 = 12;
    const HUE_STEP: f32 = 360. / Self::HUES as f32;

    fn new(short_name: &SharedString, cx: &App) -> Self {
        Self::from_hue(Self::hue(short_name), cx.theme().is_dark())
    }

    /// The hue of a person. It's the same on every platform and in every version, and Mesa Hills
    /// Research's React kit works it out in the same way.
    fn hue(short_name: &str) -> f32 {
        let step = short_name
            .chars()
            .fold(0, |hash, c| (hash * 31 + c as u32) % Self::HUES);
        step as f32 * Self::HUE_STEP
    }

    fn from_hue(hue: f32, is_dark: bool) -> Self {
        // Background and foreground hold WCAG AA against each other, and the
        // border carries the most chroma sRGB has at its lightness for every
        // hue. Both are pinned by the tests below.
        let (background, foreground, border) = if is_dark {
            (
                oklch(0.30, 0.05, hue),
                oklch(0.82, 0.11, hue),
                oklch(0.36, 0.06, hue),
            )
        } else {
            (
                oklch(0.97, 0.032, hue),
                oklch(0.50, 0.145, hue),
                oklch(0.89, 0.05, hue),
            )
        };

        Self {
            background,
            foreground,
            border,
        }
    }
}

/// The first letters of the first two words, or the first two letters of a single word.
fn extract_text_initials(text: &str) -> String {
    let initials = text
        .split(' ')
        .filter_map(|word| word.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let mut letters = initials.chars();
    match (letters.next(), letters.next()) {
        // A script without capitals needs one letter only.
        (Some(letter), None) if letter.is_uppercase() || letter.is_numeric() => {
            let word = text.trim();
            word.chars().take(2).collect::<String>().to_uppercase()
        }
        _ => initials,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Rgba;

    /// WCAG 2.1 relative luminance.
    fn luminance(color: Hsla) -> f32 {
        let channel = |c: f32| {
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };

        let rgb: Rgba = color.into();
        0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b)
    }

    fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        let (lighter, darker) = if a > b { (a, b) } else { (b, a) };
        (lighter + 0.05) / (darker + 0.05)
    }

    fn ring(is_dark: bool) -> impl Iterator<Item = (f32, IdentityColor)> {
        (0..IdentityColor::HUES).map(move |step| {
            let hue = step as f32 * IdentityColor::HUE_STEP;
            (hue, IdentityColor::from_hue(hue, is_dark))
        })
    }

    #[test]
    fn identity_colors_stay_legible_on_every_hue() {
        for is_dark in [false, true] {
            for (hue, color) in ring(is_dark) {
                let ratio = contrast_ratio(color.foreground, color.background);

                assert!(
                    ratio >= 4.5,
                    "hue {hue} (dark: {is_dark}) has contrast {ratio:.2}, below WCAG AA"
                );
            }
        }
    }

    /// Checks that the identity border stays in the sRGB gamut at every hue.
    /// When a color exceeds the gamut at its lightness, clipping brings it to
    /// the edge and HSL reports full saturation. The border uses the highest
    /// chroma that avoids this across hues. Increasing it would flatten a third
    /// of the ring.
    #[test]
    fn identity_borders_stay_inside_the_srgb_gamut() {
        for is_dark in [false, true] {
            for (hue, color) in ring(is_dark) {
                assert!(
                    color.border.s < 1.,
                    "border at hue {hue} (dark: {is_dark}) is clamped to the sRGB gamut edge"
                );
            }
        }
    }

    #[test]
    fn test_avatar_text_initials() {
        assert_eq!(extract_text_initials(&"Jason Lee"), "JL".to_string());
        assert_eq!(extract_text_initials(&"Foo Bar Dar"), "FB".to_string());
        assert_eq!(extract_text_initials(&"huacnlee"), "HU".to_string());
        assert_eq!(extract_text_initials("Élodie"), "ÉL");
        assert_eq!(extract_text_initials("élodie durand"), "ÉD");
        assert_eq!(extract_text_initials(" ada"), "AD");
        assert_eq!(extract_text_initials("7"), "7");
        assert_eq!(extract_text_initials("李小龙"), "李");
        assert_eq!(extract_text_initials("李 小龙"), "李小");
        assert_eq!(extract_text_initials("  "), "");
    }

    /// The numbers are the React kit's, so a person has one color in both.
    #[test]
    fn a_person_has_one_color_everywhere() {
        for (initials, hue) in [
            ("AL", 90.),
            ("JL", 180.),
            ("GH", 150.),
            ("ÉL", 210.),
            ("李", 300.),
        ] {
            assert_eq!(IdentityColor::hue(initials), hue, "{initials}");
        }
    }

    #[gpui::test]
    fn test_avatar_builder(_cx: &mut gpui::TestAppContext) {
        let avatar = Avatar::new()
            .name("Jason Lee")
            .placeholder(Icon::new(IconName::User))
            .large();

        assert_eq!(avatar.name, Some(SharedString::from("Jason Lee")));
        assert_eq!(avatar.short_name, SharedString::from("JL"));
        assert_eq!(avatar.size, Size::Large);
    }
}
