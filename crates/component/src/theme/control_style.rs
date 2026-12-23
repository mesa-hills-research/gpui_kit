use gpui::{BoxShadow, Hsla, StatefulInteractiveElement, Styled, px};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Theme, ThemeConfigColors};

/// How a theme groups controls and shows a press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ControlStyle {
    /// Raised actions and inset fields.
    Relief,
    /// Flat groups with an inset edge only during a press.
    Connected,
    /// The kit's standard controls.
    #[default]
    #[serde(other)]
    Standard,
}

impl ControlStyle {
    pub(super) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }
}

/// The active theme's shadow treatments for custom controls.
#[derive(Clone, Copy, Debug)]
pub struct ControlDepth {
    color: Hsla,
    dark: bool,
    connected: bool,
}

impl Theme {
    fn active_colors(&self) -> &ThemeConfigColors {
        if self.is_dark() {
            &self.dark_theme.colors
        } else {
            &self.light_theme.colors
        }
    }

    /// Returns the control style for the active light or dark theme.
    pub fn control_style(&self) -> ControlStyle {
        self.active_colors().control_style
    }

    /// Returns the depth treatments for Relief and Connected controls.
    pub fn control_depth(&self) -> Option<ControlDepth> {
        let colors = self.active_colors();
        if colors.control_style.is_standard() {
            return None;
        }
        Some(ControlDepth {
            color: colors.control_shadow.unwrap_or_else(gpui::black),
            dark: self.is_dark(),
            connected: colors.control_style == ControlStyle::Connected,
        })
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.control_style() == ControlStyle::Connected
    }
}

impl ControlDepth {
    /// Styles a selector's trigger as a neutral button until its menu closes.
    pub(crate) fn trigger<T: Styled + StatefulInteractiveElement>(
        self,
        face: T,
        open: bool,
        theme: &Theme,
    ) -> T {
        let tokens = &theme.tokens;
        if open {
            let face = if self.connected {
                face.bg(tokens.popover)
            } else {
                self.pressed(face.bg(tokens.button_active))
            };
            // The press that opened it can end elsewhere. GPUI hears of a release only over an element
            // that listens to the mouse, and without one the control looks pressed once it has closed.
            face.hover(|style| style)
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
    fn the_control_style_follows_the_active_theme() {
        let config = |value| Rc::new(serde_json::from_value::<ThemeConfig>(value).unwrap());
        let relief = config(
            serde_json::json!({"colors": {"control.style": "relief", "control.shadow": "#234567"}}),
        );
        let ordinary =
            config(serde_json::json!({"shadow": true, "colors": {"control.shadow": "black"}}));
        let dark = config(serde_json::json!({"mode": "dark"}));
        let mut theme = Theme::default();
        assert!(theme.control_depth().is_none());
        theme.apply_config(&relief);
        assert_eq!(theme.control_style(), ControlStyle::Relief);
        let depth = theme.control_depth().unwrap();
        assert_eq!(depth.color, gpui::rgb(0x234567).into());
        let inset = |mut face: gpui::Div| face.style().box_shadow.as_ref().unwrap()[0].inset;
        assert!(!inset(depth.raised(div())));
        assert!(inset(depth.pressed(depth.raised(div()))));
        assert!(inset(depth.well(div())));
        let joined = config(serde_json::json!({"colors": {"control.style": "connected"}}));
        theme.apply_config(&joined);
        assert!(theme.is_connected());
        let depth = theme.control_depth().unwrap();
        assert!(depth.raised(div()).style().box_shadow.is_none());
        assert!(depth.well(div()).style().box_shadow.is_none());
        assert!(inset(depth.pressed(div())));
        assert_eq!(depth.color, gpui::black());
        theme.apply_config(&dark);
        assert!(theme.control_depth().is_none());
        theme.apply_config(&ordinary);
        assert_eq!(theme.control_style(), ControlStyle::Standard);
        assert!(theme.control_depth().is_none());
    }
}
