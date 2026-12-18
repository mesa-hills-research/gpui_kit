use gpui::{BoxShadow, Hsla, StatefulInteractiveElement, Styled, px};

use super::Theme;

/// Control depth for a theme with `colors.relief.shadow` or `colors.connected.shadow`.
#[derive(Clone, Copy, Debug)]
pub struct Relief {
    color: Hsla,
    dark: bool,
    connected: bool,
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
        let colors = &config.colors;
        Some(Relief {
            color: colors.relief_shadow.or(colors.connected_shadow)?,
            dark,
            connected: colors.relief_shadow.is_none(),
        })
    }

    /// Returns whether adjacent controls share an outline and stay flat until pressed.
    pub fn is_connected(&self) -> bool {
        self.relief().is_some_and(|relief| relief.connected)
    }
}

impl Relief {
    /// Styles a selector's trigger as a neutral button until its menu closes.
    pub(crate) fn trigger<T: Styled + StatefulInteractiveElement>(
        self,
        face: T,
        open: bool,
        theme: &Theme,
    ) -> T {
        let tokens = &theme.tokens;
        let face = if self.connected {
            face.border_color(theme.transparent)
        } else {
            face
        };
        if open && self.connected {
            face.bg(tokens.popover)
        } else if open {
            self.pressed(face.bg(tokens.button_active))
        } else {
            self.raised(face.bg(tokens.button))
                .hover(|style| style.bg(tokens.button_hover))
                .active(|style| self.pressed(style.bg(tokens.button_active)))
        }
    }

    /// Lifts an action one pixel above the surface unless it belongs to a flat group.
    pub fn raised<T: Styled>(self, face: T) -> T {
        if self.connected {
            return face;
        }
        let color = self.color.opacity(if self.dark { 0.40 } else { 0.08 });
        face.shadow(vec![
            BoxShadow::new(px(0.), px(1.), color).blur_radius(px(1.)),
        ])
    }

    /// Replaces the lift with an inset shadow during a press.
    pub fn pressed<T: Styled>(self, face: T) -> T {
        self.inset(face, if self.dark { 0.40 } else { 0.14 })
    }

    /// Shades the top edge inside a recessed track.
    pub fn well<T: Styled>(self, track: T) -> T {
        if self.connected {
            return track;
        }
        self.inset(track, if self.dark { 0.30 } else { 0.08 })
    }

    /// Gives a field the same face as a button in a flat group or an inset edge otherwise.
    pub fn field<T: Styled>(self, field: T, theme: &Theme) -> T {
        if self.connected {
            field
                .bg(theme.tokens.button)
                .border_color(theme.transparent)
        } else {
            self.well(field)
        }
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
        let joined = config(serde_json::json!({"colors": {"connected.shadow": "black"}}));
        theme.apply_config(&joined);
        assert!(theme.is_connected());
        let depth = theme.relief().unwrap();
        assert!(depth.raised(div()).style().box_shadow.is_none());
        assert!(depth.well(div()).style().box_shadow.is_none());
        assert!(inset(depth.pressed(div())));
        let both = config(
            serde_json::json!({"colors": {"connected.shadow": "black", "relief.shadow": "black"}}),
        );
        theme.apply_config(&both);
        assert!(!theme.is_connected());
        theme.apply_config(&dark);
        assert!(theme.relief().is_none());
        theme.apply_config(&ordinary);
        assert!(theme.relief().is_none());
    }
}
