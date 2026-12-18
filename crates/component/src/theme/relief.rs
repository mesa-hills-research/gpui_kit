use gpui::{BoxShadow, Hsla, StatefulInteractiveElement, Styled, px};

use super::{Theme, ThemeTokens};

/// Control shadows for a theme that sets `colors.relief.shadow`.
#[derive(Clone, Copy, Debug)]
pub struct Relief {
    color: Hsla,
    dark: bool,
}

impl Theme {
    /// Returns the current theme's control shadows if it opts into relief.
    pub fn relief(&self) -> Option<Relief> {
        let dark = self.is_dark();
        let config = if dark {
            &self.dark_theme
        } else {
            &self.light_theme
        };
        Some(Relief {
            color: config.colors.relief_shadow?,
            dark,
        })
    }
}

impl Relief {
    /// Styles a selector's trigger as a neutral button until its menu closes.
    pub(crate) fn trigger<T: Styled + StatefulInteractiveElement>(
        self,
        face: T,
        open: bool,
        tokens: &ThemeTokens,
    ) -> T {
        if open {
            self.pressed(face.bg(tokens.button_active))
        } else {
            self.raised(face.bg(tokens.button))
                .hover(|style| style.bg(tokens.button_hover))
                .active(|style| self.pressed(style.bg(tokens.button_active)))
        }
    }

    /// Lifts an action one pixel above the surface.
    pub fn raised<T: Styled>(self, face: T) -> T {
        let color = self.color.opacity(if self.dark { 0.40 } else { 0.08 });
        face.shadow(vec![
            BoxShadow::new(px(0.), px(1.), color).blur_radius(px(1.)),
        ])
    }

    /// Replaces the lift with an inset shadow while an action is pressed or held.
    pub fn pressed<T: Styled>(self, face: T) -> T {
        self.inset(face, if self.dark { 0.40 } else { 0.14 })
    }

    /// Shades the top edge inside a field or track.
    pub fn well<T: Styled>(self, field: T) -> T {
        self.inset(field, if self.dark { 0.30 } else { 0.08 })
    }

    fn inset<T: Styled>(self, element: T, alpha: f32) -> T {
        element.shadow(vec![
            BoxShadow::new(px(0.), px(1.), self.color.opacity(alpha))
                .blur_radius(px(2.))
                .inset(),
        ])
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::ThemeConfig;
    use gpui::div;

    #[test]
    fn relief_follows_the_active_theme() {
        let config = |value| Rc::new(serde_json::from_value::<ThemeConfig>(value).unwrap());
        let relief = config(serde_json::json!({"colors": {"relief.shadow": "#000000"}}));
        let ordinary = config(serde_json::json!({"shadow": true}));
        let dark = config(serde_json::json!({"mode": "dark"}));
        let mut theme = Theme::default();
        assert!(theme.relief().is_none());
        theme.apply_config(&relief);
        let depth = theme.relief().unwrap();
        let inset = |mut face: gpui::Div| face.style().box_shadow.as_ref().unwrap()[0].inset;
        assert!(!inset(depth.raised(div())));
        assert!(inset(depth.pressed(depth.raised(div()))));
        assert!(inset(depth.well(div())));
        theme.apply_config(&dark);
        assert!(theme.relief().is_none());
        theme.apply_config(&ordinary);
        assert!(theme.relief().is_none());
    }
}
