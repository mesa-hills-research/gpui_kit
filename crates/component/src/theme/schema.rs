use std::{rc::Rc, sync::Arc};

use gpui::{Background, BoxShadow, FontWeight, Hsla, SharedString, px};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::{Map, Value};

use crate::highlighter::{HighlightTheme, HighlightThemeStyle};

use super::color::{
    readable_text, try_parse_background, try_parse_background_clamped, try_parse_color,
    try_parse_theme_color,
};
use super::{
    Colorize, ControlStyle, DEFAULT_FONT_SIZE, DEFAULT_MONO_FONT_SIZE, DEFAULT_RADIUS,
    DEFAULT_RADIUS_LG, DEFAULT_SHADOW, SemanticThemeTokens, Theme, ThemeColor, ThemeMode,
    ThemeToken, ThemeTokens,
};

/// Other names theme files use for color keys, as `(alias, key)`: the names in
/// Zed themes and in earlier default themes. A key set under its own name wins
/// over its alias.
const COLOR_ALIASES: [(&str, &str); 9] = [
    ("link.foreground", "link"),
    ("link.hover.foreground", "link.hover"),
    ("link.active.foreground", "link.active"),
    ("drag_border", "drag.border"),
    (
        "description_list_label.background",
        "description_list.label.background",
    ),
    (
        "description_list_label.foreground",
        "description_list.label.foreground",
    ),
    ("progress_bar.background", "progress.bar.background"),
    ("slider.bar.background", "slider.background"),
    ("window_border", "window.border"),
];

/// Other names for keys in a theme's `highlight.syntax`, as `(alias, key)`.
/// `comment.doc` is the name the highlighter and Zed themes use.
const SYNTAX_ALIASES: [(&str, &str); 1] = [("comment.doc", "comment_doc")];

/// The contrast of text colors the kit derives: WCAG's 4.5:1 for body text.
const TEXT_CONTRAST: f32 = 4.5;

/// Moves each value `map` sets under an alias to the key the alias stands for,
/// unless `map` sets that key too.
fn apply_aliases(map: &mut Map<String, Value>, aliases: &[(&str, &str)]) {
    for (alias, key) in aliases {
        if let Some(value) = map.remove(*alias) {
            map.entry(*key).or_insert(value);
        }
    }
}

fn deserialize_colors<'de, D>(deserializer: D) -> Result<ThemeConfigColors, D::Error>
where
    D: Deserializer<'de>,
{
    let mut colors = Map::deserialize(deserializer)?;
    apply_aliases(&mut colors, &COLOR_ALIASES);
    serde_json::from_value(Value::Object(colors)).map_err(D::Error::custom)
}

fn deserialize_control_style<'de, D>(deserializer: D) -> Result<ControlStyle, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match Value::deserialize(deserializer)? {
        value @ Value::String(_) => serde_json::from_value(value).unwrap_or_default(),
        _ => ControlStyle::Standard,
    })
}

fn deserialize_control_shadow<'de, D>(deserializer: D) -> Result<Option<Hsla>, D::Error>
where
    D: Deserializer<'de>,
{
    let color = Value::deserialize(deserializer)?;
    Ok(color.as_str().and_then(|value| try_parse_color(value).ok()))
}

fn deserialize_highlight<'de, D>(deserializer: D) -> Result<Option<HighlightThemeStyle>, D::Error>
where
    D: Deserializer<'de>,
{
    let Some(mut highlight) = Option::<Value>::deserialize(deserializer)? else {
        return Ok(None);
    };
    if let Some(syntax) = highlight.get_mut("syntax").and_then(Value::as_object_mut) {
        apply_aliases(syntax, &SYNTAX_ALIASES);
    }
    serde_json::from_value(highlight).map_err(D::Error::custom)
}

fn try_parse_theme_token(value: &str) -> anyhow::Result<ThemeToken> {
    Ok(ThemeToken::new(
        try_parse_theme_color(value)?,
        try_parse_background(value)?,
    ))
}

/// Represents a theme configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ThemeSet {
    /// The name of the theme set.
    pub name: SharedString,
    /// The author of the theme.
    pub author: Option<SharedString>,
    /// The URL of the theme.
    pub url: Option<SharedString>,
    /// The theme list of the theme set.
    #[serde(rename = "themes")]
    pub themes: Vec<ThemeConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ThemeConfig {
    /// Whether this theme is the default theme.
    pub is_default: bool,
    /// The name of the theme.
    pub name: SharedString,
    /// The mode of the theme, default is light.
    pub mode: ThemeMode,

    /// The base font size, default is 16.
    #[serde(rename = "font.size")]
    pub font_size: Option<f32>,
    /// The base font family, default is system font: `.SystemUIFont`.
    #[serde(rename = "font.family")]
    pub font_family: Option<SharedString>,
    /// The monospace font family, default is platform specific:
    /// - macOS: `Menlo`
    /// - Windows: `Consolas`
    /// - Linux: `DejaVu Sans Mono`
    ///
    /// The default falls back to an installed monospace font, then to
    /// `.SystemUIFont`, when the machine lacks it. A family named here is used
    /// as-is, so name one that is installed or embedded with `add_fonts`.
    #[serde(rename = "mono_font.family")]
    pub mono_font_family: Option<SharedString>,
    /// The monospace font size, default is 13.
    #[serde(rename = "mono_font.size")]
    pub mono_font_size: Option<f32>,

    /// The border radius for general elements, default is 6.
    #[serde(rename = "radius")]
    pub radius: Option<usize>,
    /// The border radius for large elements like Dialogs and Notifications, default is 8.
    #[serde(rename = "radius.lg")]
    pub radius_lg: Option<usize>,
    /// Set shadows in the theme, for example the Input and Button, default is true.
    #[serde(rename = "shadow")]
    pub shadow: Option<bool>,

    /// The colors of the theme.
    #[serde(deserialize_with = "deserialize_colors")]
    pub colors: ThemeConfigColors,
    /// The highlight theme, this part is combilbility with `style` section in Zed theme.
    ///
    /// https://github.com/zed-industries/zed/blob/f50041779dcfd7a76c8aec293361c60c53f02d51/assets/themes/ayu/ayu.json#L9
    #[serde(deserialize_with = "deserialize_highlight")]
    pub highlight: Option<HighlightThemeStyle>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SemanticThemeConfig {
    pub colors: SemanticColorConfig,
    pub radius: SemanticRadiusConfig,
    pub spacing: SemanticSpacingConfig,
    pub typography: SemanticTypographyConfig,
    pub shadow: SemanticShadowConfig,
}

/// Standalone semantic theme configuration file.
///
/// This wrapper is intentionally separate from [`ThemeConfig`] so adding
/// semantic tokens does not change the legacy public struct shape.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SemanticThemeConfigFile {
    pub tokens: SemanticThemeConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SemanticColorConfig {
    pub background: Option<SharedString>,
    pub foreground: Option<SharedString>,
    pub surface: Option<SharedString>,
    pub surface_foreground: Option<SharedString>,
    pub primary: Option<SharedString>,
    pub primary_foreground: Option<SharedString>,
    pub secondary: Option<SharedString>,
    pub secondary_foreground: Option<SharedString>,
    pub muted: Option<SharedString>,
    pub muted_foreground: Option<SharedString>,
    pub accent: Option<SharedString>,
    pub accent_foreground: Option<SharedString>,
    pub destructive: Option<SharedString>,
    pub destructive_foreground: Option<SharedString>,
    pub border: Option<SharedString>,
    pub input: Option<SharedString>,
    pub ring: Option<SharedString>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SemanticRadiusConfig {
    pub none: Option<f32>,
    pub sm: Option<f32>,
    pub md: Option<f32>,
    pub lg: Option<f32>,
    pub xl: Option<f32>,
    pub full: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SemanticSpacingConfig {
    pub xxs: Option<f32>,
    pub xs: Option<f32>,
    pub sm: Option<f32>,
    pub md: Option<f32>,
    pub lg: Option<f32>,
    pub xl: Option<f32>,
    pub xxl: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SemanticTextStyleConfig {
    pub size: Option<f32>,
    pub line_height: Option<f32>,
    pub weight: Option<FontWeight>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SemanticTypographyConfig {
    pub sans: Option<SharedString>,
    pub mono: Option<SharedString>,
    pub xs: SemanticTextStyleConfig,
    pub sm: SemanticTextStyleConfig,
    pub md: SemanticTextStyleConfig,
    pub lg: SemanticTextStyleConfig,
    pub xl: SemanticTextStyleConfig,
    pub mono_md: SemanticTextStyleConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SemanticShadowConfig {
    pub sm: Option<Vec<BoxShadow>>,
    pub md: Option<Vec<BoxShadow>>,
    pub lg: Option<Vec<BoxShadow>>,
}

impl SemanticThemeConfig {
    pub(crate) fn apply_to(&self, tokens: &mut SemanticThemeTokens) {
        macro_rules! apply_color {
            ($field:ident) => {
                if let Some(value) = &self.colors.$field
                    && let Ok(value) = try_parse_color(value)
                {
                    tokens.colors.$field = value;
                }
            };
        }
        apply_color!(background);
        apply_color!(foreground);
        apply_color!(surface);
        apply_color!(surface_foreground);
        apply_color!(primary);
        apply_color!(primary_foreground);
        apply_color!(secondary);
        apply_color!(secondary_foreground);
        apply_color!(muted);
        apply_color!(muted_foreground);
        apply_color!(accent);
        apply_color!(accent_foreground);
        apply_color!(destructive);
        apply_color!(destructive_foreground);
        apply_color!(border);
        apply_color!(input);
        apply_color!(ring);

        macro_rules! apply_pixels {
            ($config:expr, $tokens:expr, $($field:ident),+ $(,)?) => {
                $(if let Some(value) = $config.$field { $tokens.$field = px(value); })+
            };
        }
        apply_pixels!(self.radius, tokens.radius, none, sm, md, lg, xl, full);
        apply_pixels!(self.spacing, tokens.spacing, xxs, xs, sm, md, lg, xl, xxl);

        if let Some(value) = &self.typography.sans {
            tokens.typography.sans = value.clone();
        }
        if let Some(value) = &self.typography.mono {
            tokens.typography.mono = value.clone();
        }
        apply_text_style(&self.typography.xs, &mut tokens.typography.xs);
        apply_text_style(&self.typography.sm, &mut tokens.typography.sm);
        apply_text_style(&self.typography.md, &mut tokens.typography.md);
        apply_text_style(&self.typography.lg, &mut tokens.typography.lg);
        apply_text_style(&self.typography.xl, &mut tokens.typography.xl);
        apply_text_style(&self.typography.mono_md, &mut tokens.typography.mono_md);

        if let Some(value) = &self.shadow.sm {
            tokens.shadow.sm = value.clone();
        }
        if let Some(value) = &self.shadow.md {
            tokens.shadow.md = value.clone();
        }
        if let Some(value) = &self.shadow.lg {
            tokens.shadow.lg = value.clone();
        }
    }
}

fn apply_text_style(config: &SemanticTextStyleConfig, token: &mut gpui_base::TextStyleToken) {
    if let Some(value) = config.size {
        token.size = px(value);
    }
    if let Some(value) = config.line_height {
        token.line_height = px(value);
    }
    if let Some(value) = config.weight {
        token.weight = value;
    }
}

#[derive(Debug, Default, Clone, JsonSchema, Serialize, Deserialize)]
pub struct ThemeConfigColors {
    /// Used for accents such as hover background on MenuItem, ListItem, etc.
    #[serde(rename = "accent.background")]
    pub accent: Option<SharedString>,
    /// Used for accent text color.
    #[serde(rename = "accent.foreground")]
    pub accent_foreground: Option<SharedString>,
    /// Accordion background color.
    #[serde(rename = "accordion.background")]
    pub accordion: Option<SharedString>,
    /// Default background color.
    #[serde(rename = "background")]
    pub background: Option<SharedString>,
    /// Default border color
    #[serde(rename = "border")]
    pub border: Option<SharedString>,
    /// Default Button background color.
    #[serde(rename = "button.background")]
    pub button: Option<SharedString>,
    /// Default Button active background color.
    #[serde(rename = "button.active.background")]
    pub button_active: Option<SharedString>,
    /// Default Button text color.
    #[serde(rename = "button.foreground")]
    pub button_foreground: Option<SharedString>,
    /// Default Button hover background color.
    #[serde(rename = "button.hover.background")]
    pub button_hover: Option<SharedString>,
    /// Button danger background color, `danger.background` at 20% opacity by default.
    #[serde(rename = "button.danger.background")]
    pub button_danger: Option<SharedString>,
    /// Button danger active background color, `danger.background` at 40% opacity by default.
    #[serde(rename = "button.danger.active.background")]
    pub button_danger_active: Option<SharedString>,
    /// Button danger text color. Defaults to `danger.background`, darkened or
    /// lightened until it reaches 4.5:1 contrast on the button in every state.
    #[serde(rename = "button.danger.foreground")]
    pub button_danger_foreground: Option<SharedString>,
    /// Button danger hover background color, `danger.background` at 30% opacity by default.
    #[serde(rename = "button.danger.hover.background")]
    pub button_danger_hover: Option<SharedString>,
    /// Button info background color, `info.background` at 20% opacity by default.
    #[serde(rename = "button.info.background")]
    pub button_info: Option<SharedString>,
    /// Button info active background color, `info.background` at 40% opacity by default.
    #[serde(rename = "button.info.active.background")]
    pub button_info_active: Option<SharedString>,
    /// Button info text color. Defaults to `info.background`, darkened or
    /// lightened until it reaches 4.5:1 contrast on the button in every state.
    #[serde(rename = "button.info.foreground")]
    pub button_info_foreground: Option<SharedString>,
    /// Button info hover background color, `info.background` at 30% opacity by default.
    #[serde(rename = "button.info.hover.background")]
    pub button_info_hover: Option<SharedString>,
    /// Button primary background color, fallback to `primary.background`.
    #[serde(rename = "button.primary.background")]
    pub button_primary: Option<SharedString>,
    /// Button primary active background color, fallback to `primary.active.background`.
    #[serde(rename = "button.primary.active.background")]
    pub button_primary_active: Option<SharedString>,
    /// Button primary text color, fallback to `primary.foreground`.
    #[serde(rename = "button.primary.foreground")]
    pub button_primary_foreground: Option<SharedString>,
    /// Button primary hover background color, fallback to `primary.hover.background`.
    #[serde(rename = "button.primary.hover.background")]
    pub button_primary_hover: Option<SharedString>,
    /// Button secondary background color, fallback to `secondary.background`.
    #[serde(rename = "button.secondary.background")]
    pub button_secondary: Option<SharedString>,
    /// Button secondary active background color, fallback to `secondary.active.background`.
    #[serde(rename = "button.secondary.active.background")]
    pub button_secondary_active: Option<SharedString>,
    /// Button secondary text color, fallback to `secondary.foreground`.
    #[serde(rename = "button.secondary.foreground")]
    pub button_secondary_foreground: Option<SharedString>,
    /// Button secondary hover background color, fallback to `secondary.hover.background`.
    #[serde(rename = "button.secondary.hover.background")]
    pub button_secondary_hover: Option<SharedString>,
    /// Button success background color, `success.background` at 20% opacity by default.
    #[serde(rename = "button.success.background")]
    pub button_success: Option<SharedString>,
    /// Button success active background color, `success.background` at 40% opacity by default.
    #[serde(rename = "button.success.active.background")]
    pub button_success_active: Option<SharedString>,
    /// Button success text color. Defaults to `success.background`, darkened or
    /// lightened until it reaches 4.5:1 contrast on the button in every state.
    #[serde(rename = "button.success.foreground")]
    pub button_success_foreground: Option<SharedString>,
    /// Button success hover background color, `success.background` at 30% opacity by default.
    #[serde(rename = "button.success.hover.background")]
    pub button_success_hover: Option<SharedString>,
    /// Button warning background color, `warning.background` at 20% opacity by default.
    #[serde(rename = "button.warning.background")]
    pub button_warning: Option<SharedString>,
    /// Button warning active background color, `warning.background` at 40% opacity by default.
    #[serde(rename = "button.warning.active.background")]
    pub button_warning_active: Option<SharedString>,
    /// Button warning text color. Defaults to `warning.background`, darkened or
    /// lightened until it reaches 4.5:1 contrast on the button in every state.
    #[serde(rename = "button.warning.foreground")]
    pub button_warning_foreground: Option<SharedString>,
    /// Button warning hover background color, `warning.background` at 30% opacity by default.
    #[serde(rename = "button.warning.hover.background")]
    pub button_warning_hover: Option<SharedString>,
    /// Background color for GroupBox.
    #[serde(rename = "group_box.background")]
    pub group_box: Option<SharedString>,
    /// Text color for GroupBox.
    #[serde(rename = "group_box.foreground")]
    pub group_box_foreground: Option<SharedString>,
    /// Title text color for GroupBox.
    #[serde(rename = "group_box.title.foreground")]
    pub group_box_title_foreground: Option<SharedString>,
    /// Input caret color (Blinking cursor).
    #[serde(rename = "caret")]
    pub caret: Option<SharedString>,
    /// Chart 1 color.
    #[serde(rename = "chart.1")]
    pub chart_1: Option<SharedString>,
    /// Chart 2 color.
    #[serde(rename = "chart.2")]
    pub chart_2: Option<SharedString>,
    /// Chart 3 color.
    #[serde(rename = "chart.3")]
    pub chart_3: Option<SharedString>,
    /// Chart 4 color.
    #[serde(rename = "chart.4")]
    pub chart_4: Option<SharedString>,
    /// Chart 5 color.
    #[serde(rename = "chart.5")]
    pub chart_5: Option<SharedString>,
    /// Bullish color for candlestick charts (upward price movement).
    #[serde(rename = "chart.bullish")]
    pub chart_bullish: Option<SharedString>,
    /// Bearish color for candlestick charts (downward price movement).
    #[serde(rename = "chart.bearish")]
    pub chart_bearish: Option<SharedString>,
    /// Chart grid line color.
    #[serde(rename = "chart.grid")]
    pub chart_grid: Option<SharedString>,
    /// Control style for actions and fields.
    #[serde(rename = "control.style", default)]
    #[serde(
        deserialize_with = "deserialize_control_style",
        skip_serializing_if = "ControlStyle::is_standard"
    )]
    #[schemars(with = "Option<ControlStyle>")]
    pub control_style: ControlStyle,
    /// Shadow color for Relief and Connected controls. Defaults to black.
    #[serde(rename = "control.shadow", default)]
    #[serde(
        deserialize_with = "deserialize_control_shadow",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<SharedString>")]
    pub control_shadow: Option<Hsla>,
    /// Danger background color.
    #[serde(rename = "danger.background")]
    pub danger: Option<SharedString>,
    /// Danger active background color.
    #[serde(rename = "danger.active.background")]
    pub danger_active: Option<SharedString>,
    /// Danger text color.
    #[serde(rename = "danger.foreground")]
    pub danger_foreground: Option<SharedString>,
    /// Danger hover background color.
    #[serde(rename = "danger.hover.background")]
    pub danger_hover: Option<SharedString>,
    /// Description List label background color.
    #[serde(rename = "description_list.label.background")]
    pub description_list_label: Option<SharedString>,
    /// Description List label foreground color.
    #[serde(rename = "description_list.label.foreground")]
    pub description_list_label_foreground: Option<SharedString>,
    /// Drag border color.
    #[serde(rename = "drag.border")]
    pub drag_border: Option<SharedString>,
    /// Drop target background color.
    #[serde(rename = "drop_target.background")]
    pub drop_target: Option<SharedString>,
    /// Default text color.
    #[serde(rename = "foreground")]
    pub foreground: Option<SharedString>,
    /// Info background color.
    #[serde(rename = "info.background")]
    pub info: Option<SharedString>,
    /// Info active background color.
    #[serde(rename = "info.active.background")]
    pub info_active: Option<SharedString>,
    /// Info text color.
    #[serde(rename = "info.foreground")]
    pub info_foreground: Option<SharedString>,
    /// Info hover background color.
    #[serde(rename = "info.hover.background")]
    pub info_hover: Option<SharedString>,
    /// Border color for inputs such as Input, Select, etc.
    #[serde(rename = "input.border")]
    pub input: Option<SharedString>,
    /// Link text color.
    #[serde(rename = "link")]
    pub link: Option<SharedString>,
    /// Active link text color.
    #[serde(rename = "link.active")]
    pub link_active: Option<SharedString>,
    /// Hover link text color.
    #[serde(rename = "link.hover")]
    pub link_hover: Option<SharedString>,
    /// Background color for List and ListItem.
    #[serde(rename = "list.background")]
    pub list: Option<SharedString>,
    /// Background color for active ListItem.
    #[serde(rename = "list.active.background")]
    pub list_active: Option<SharedString>,
    /// Border color for active ListItem.
    #[serde(rename = "list.active.border")]
    pub list_active_border: Option<SharedString>,
    /// Stripe background color for even ListItem.
    #[serde(rename = "list.even.background")]
    pub list_even: Option<SharedString>,
    /// Background color for List header.
    #[serde(rename = "list.head.background")]
    pub list_head: Option<SharedString>,
    /// Hover background color for ListItem.
    #[serde(rename = "list.hover.background")]
    pub list_hover: Option<SharedString>,
    /// Muted backgrounds such as Skeleton and Switch.
    #[serde(rename = "muted.background")]
    pub muted: Option<SharedString>,
    /// Muted text color, as used in disabled text.
    #[serde(rename = "muted.foreground")]
    pub muted_foreground: Option<SharedString>,
    /// Background color for Popover.
    #[serde(rename = "popover.background")]
    pub popover: Option<SharedString>,
    /// Text color for Popover.
    #[serde(rename = "popover.foreground")]
    pub popover_foreground: Option<SharedString>,
    /// Primary background color.
    #[serde(rename = "primary.background")]
    pub primary: Option<SharedString>,
    /// Active primary background color.
    #[serde(rename = "primary.active.background")]
    pub primary_active: Option<SharedString>,
    /// Primary text color.
    #[serde(rename = "primary.foreground")]
    pub primary_foreground: Option<SharedString>,
    /// Hover primary background color.
    #[serde(rename = "primary.hover.background")]
    pub primary_hover: Option<SharedString>,
    /// Progress bar background color.
    #[serde(rename = "progress.bar.background")]
    pub progress_bar: Option<SharedString>,
    /// Used for focus ring.
    #[serde(rename = "ring")]
    pub ring: Option<SharedString>,
    /// Scrollbar background color.
    #[serde(rename = "scrollbar.background")]
    pub scrollbar: Option<SharedString>,
    /// Scrollbar thumb background color.
    #[serde(rename = "scrollbar.thumb.background")]
    pub scrollbar_thumb: Option<SharedString>,
    /// Scrollbar thumb hover background color.
    #[serde(rename = "scrollbar.thumb.hover.background")]
    pub scrollbar_thumb_hover: Option<SharedString>,
    /// Secondary background color.
    #[serde(rename = "secondary.background")]
    pub secondary: Option<SharedString>,
    /// Active secondary background color.
    #[serde(rename = "secondary.active.background")]
    pub secondary_active: Option<SharedString>,
    /// Secondary text color, used for secondary Button text color or secondary text.
    #[serde(rename = "secondary.foreground")]
    pub secondary_foreground: Option<SharedString>,
    /// Hover secondary background color.
    #[serde(rename = "secondary.hover.background")]
    pub secondary_hover: Option<SharedString>,
    /// Search-match background color, defaulting to yellow at 25% opacity.
    #[serde(rename = "search.match.background")]
    pub search_match: Option<SharedString>,
    /// Current search-match background color, defaulting to yellow at 55% opacity.
    #[serde(rename = "search.match.active.background")]
    pub search_match_active: Option<SharedString>,
    /// Input selection background color.
    #[serde(rename = "selection.background")]
    pub selection: Option<SharedString>,
    /// Sidebar background color.
    #[serde(rename = "sidebar.background")]
    pub sidebar: Option<SharedString>,
    /// Sidebar accent background color.
    #[serde(rename = "sidebar.accent.background")]
    pub sidebar_accent: Option<SharedString>,
    /// Sidebar accent text color.
    #[serde(rename = "sidebar.accent.foreground")]
    pub sidebar_accent_foreground: Option<SharedString>,
    /// Sidebar border color.
    #[serde(rename = "sidebar.border")]
    pub sidebar_border: Option<SharedString>,
    /// Sidebar text color.
    #[serde(rename = "sidebar.foreground")]
    pub sidebar_foreground: Option<SharedString>,
    /// Sidebar primary background color.
    #[serde(rename = "sidebar.primary.background")]
    pub sidebar_primary: Option<SharedString>,
    /// Sidebar primary text color.
    #[serde(rename = "sidebar.primary.foreground")]
    pub sidebar_primary_foreground: Option<SharedString>,
    /// Skeleton background color.
    #[serde(rename = "skeleton.background")]
    pub skeleton: Option<SharedString>,
    /// Slider bar background color.
    #[serde(rename = "slider.background")]
    pub slider_bar: Option<SharedString>,
    /// Slider thumb background color.
    #[serde(rename = "slider.thumb.background")]
    pub slider_thumb: Option<SharedString>,
    /// Success background color.
    #[serde(rename = "success.background")]
    pub success: Option<SharedString>,
    /// Success text color.
    #[serde(rename = "success.foreground")]
    pub success_foreground: Option<SharedString>,
    /// Success hover background color.
    #[serde(rename = "success.hover.background")]
    pub success_hover: Option<SharedString>,
    /// Success active background color.
    #[serde(rename = "success.active.background")]
    pub success_active: Option<SharedString>,
    /// Switch background color.
    #[serde(rename = "switch.background")]
    pub switch: Option<SharedString>,
    /// Switch thumb background color.
    #[serde(rename = "switch.thumb.background")]
    pub switch_thumb: Option<SharedString>,
    /// Tab background color.
    #[serde(rename = "tab.background")]
    pub tab: Option<SharedString>,
    /// Tab active background color.
    #[serde(rename = "tab.active.background")]
    pub tab_active: Option<SharedString>,
    /// Tab active text color.
    #[serde(rename = "tab.active.foreground")]
    pub tab_active_foreground: Option<SharedString>,
    /// TabBar background color.
    #[serde(rename = "tab_bar.background")]
    pub tab_bar: Option<SharedString>,
    /// The track of segmented tabs. Defaults to `background`.
    #[serde(rename = "tab_bar.segmented.background")]
    pub tab_bar_segmented: Option<SharedString>,
    /// Tab text color.
    #[serde(rename = "tab.foreground")]
    pub tab_foreground: Option<SharedString>,
    /// Table background color.
    #[serde(rename = "table.background")]
    pub table: Option<SharedString>,
    /// Table active item background color.
    #[serde(rename = "table.active.background")]
    pub table_active: Option<SharedString>,
    /// Table active item border color.
    #[serde(rename = "table.active.border")]
    pub table_active_border: Option<SharedString>,
    /// Stripe background color for even TableRow.
    #[serde(rename = "table.even.background")]
    pub table_even: Option<SharedString>,
    /// Table header background color.
    #[serde(rename = "table.head.background")]
    pub table_head: Option<SharedString>,
    /// Table header text color.
    #[serde(rename = "table.head.foreground")]
    pub table_head_foreground: Option<SharedString>,
    /// Table footer background color.
    #[serde(rename = "table.foot.background")]
    pub table_foot: Option<SharedString>,
    /// Table footer text color.
    #[serde(rename = "table.foot.foreground")]
    pub table_foot_foreground: Option<SharedString>,
    /// Table item hover background color.
    #[serde(rename = "table.hover.background")]
    pub table_hover: Option<SharedString>,
    /// Table row border color.
    #[serde(rename = "table.row.border")]
    pub table_row_border: Option<SharedString>,
    /// TitleBar background color, use for Window title bar.
    #[serde(rename = "title_bar.background")]
    pub title_bar: Option<SharedString>,
    /// TitleBar border color.
    #[serde(rename = "title_bar.border")]
    pub title_bar_border: Option<SharedString>,
    /// StatusBar background color, use for the bottom status bar.
    #[serde(rename = "status_bar.background")]
    pub status_bar: Option<SharedString>,
    /// StatusBar border color.
    #[serde(rename = "status_bar.border")]
    pub status_bar_border: Option<SharedString>,
    /// Warning background color.
    #[serde(rename = "warning.background")]
    pub warning: Option<SharedString>,
    /// Warning active background color.
    #[serde(rename = "warning.active.background")]
    pub warning_active: Option<SharedString>,
    /// Warning hover background color.
    #[serde(rename = "warning.hover.background")]
    pub warning_hover: Option<SharedString>,
    /// Warning foreground color.
    #[serde(rename = "warning.foreground")]
    pub warning_foreground: Option<SharedString>,
    /// Overlay background color.
    #[serde(rename = "overlay")]
    pub overlay: Option<SharedString>,
    /// Window border color.
    ///
    /// # Platform specific:
    ///
    /// This is only works on Linux, other platforms we can't change the window border color.
    #[serde(rename = "window.border")]
    pub window_border: Option<SharedString>,

    /// Base blue color.
    #[serde(rename = "base.blue")]
    blue: Option<String>,
    /// Base light blue color.
    #[serde(rename = "base.blue.light")]
    blue_light: Option<String>,
    /// Base cyan color.
    #[serde(rename = "base.cyan")]
    cyan: Option<String>,
    /// Base light cyan color.
    #[serde(rename = "base.cyan.light")]
    cyan_light: Option<String>,
    /// Base green color.
    #[serde(rename = "base.green")]
    green: Option<String>,
    /// Base light green color.
    #[serde(rename = "base.green.light")]
    green_light: Option<String>,
    /// Base magenta color.
    #[serde(rename = "base.magenta")]
    magenta: Option<String>,
    /// Base light magenta color.
    #[serde(rename = "base.magenta.light")]
    magenta_light: Option<String>,
    /// Base red color.
    #[serde(rename = "base.red")]
    red: Option<String>,
    /// Base light red color.
    #[serde(rename = "base.red.light")]
    red_light: Option<String>,
    /// Base yellow color.
    #[serde(rename = "base.yellow")]
    yellow: Option<String>,
    /// Base light yellow color.
    #[serde(rename = "base.yellow.light")]
    yellow_light: Option<String>,
}

impl ThemeColor {
    /// Create a new `ThemeColor` from a `ThemeConfig`.
    pub(crate) fn apply_config(
        &mut self,
        config: &ThemeConfig,
        default_theme: &ThemeColor,
    ) -> ThemeTokens {
        let colors = config.colors.clone();
        let default_tokens = ThemeTokens::from(default_theme);
        let mut tokens = default_tokens;

        macro_rules! apply_color {
            ($config_field:ident) => {
                if let Some(value) = &colors.$config_field {
                    self.$config_field =
                        try_parse_color(value).unwrap_or(default_theme.$config_field);
                } else {
                    self.$config_field = default_theme.$config_field;
                }
                tokens.$config_field = self.$config_field.into();
            };
            // With fallback
            ($config_field:ident, fallback = $fallback:expr) => {
                let fallback: gpui::Hsla = ($fallback).into();
                if let Some(value) = &colors.$config_field {
                    self.$config_field = try_parse_color(value).unwrap_or(fallback);
                } else {
                    self.$config_field = fallback;
                }
                tokens.$config_field = self.$config_field.into();
            };
        }

        macro_rules! apply_background_color {
            ($config_field:ident) => {
                let token = if let Some(value) = &colors.$config_field {
                    if let Ok(token) = try_parse_theme_token(&value) {
                        token
                    } else {
                        default_tokens.$config_field
                    }
                } else {
                    default_tokens.$config_field
                };
                self.$config_field = token.color;
                tokens.$config_field = token;
            };
            ($config_field:ident, fallback = $fallback:expr) => {
                let fallback: ThemeToken = ($fallback).into();
                let token = if let Some(value) = &colors.$config_field {
                    if let Ok(token) = try_parse_theme_token(&value) {
                        token
                    } else {
                        fallback
                    }
                } else {
                    fallback
                };
                self.$config_field = token.color;
                tokens.$config_field = token;
            };
        }

        apply_background_color!(background);

        // Base colors for fallback
        apply_color!(red);
        apply_color!(
            red_light,
            fallback = self.background.blend(self.red.opacity(0.8))
        );
        apply_color!(green);
        apply_color!(
            green_light,
            fallback = self.background.blend(self.green.opacity(0.8))
        );
        apply_color!(blue);
        apply_color!(
            blue_light,
            fallback = self.background.blend(self.blue.opacity(0.8))
        );
        apply_color!(magenta);
        apply_color!(
            magenta_light,
            fallback = self.background.blend(self.magenta.opacity(0.8))
        );
        apply_color!(yellow);
        apply_color!(
            yellow_light,
            fallback = self.background.blend(self.yellow.opacity(0.8))
        );
        apply_color!(cyan);
        apply_color!(
            cyan_light,
            fallback = self.background.blend(self.cyan.opacity(0.8))
        );

        apply_color!(border);
        apply_color!(foreground);
        apply_color!(input, fallback = self.border);
        apply_background_color!(muted);
        apply_color!(
            muted_foreground,
            fallback = self.muted.blend(self.foreground.opacity(0.7))
        );

        // Button colors
        let active_darken = if config.mode.is_dark() { 0.2 } else { 0.1 };
        let hover_opacity = 0.9;
        let transparent = gpui::transparent_black();

        // A tinted status button: the status color at 20%, 30% and 40% over the
        // background, with text in the same color, darkened or lightened until it
        // reads on all three.
        macro_rules! apply_tinted_button {
            ($color:ident, $button:ident, $hover:ident, $active:ident, $foreground:ident) => {
                apply_background_color!(
                    $button,
                    fallback = self.$color.mix_oklab(transparent, 0.2)
                );
                apply_background_color!($hover, fallback = self.$color.mix_oklab(transparent, 0.3));
                apply_background_color!(
                    $active,
                    fallback = self.$color.mix_oklab(transparent, 0.4)
                );
                let fills = [self.$button, self.$hover, self.$active]
                    .map(|fill| self.background.blend(fill));
                apply_color!(
                    $foreground,
                    fallback = readable_text(self.$color, &fills, TEXT_CONTRAST)
                );
            };
        }

        let button_background = if config.mode.is_dark() {
            self.input.mix_oklab(transparent, 0.3)
        } else {
            self.background
        };
        apply_background_color!(button, fallback = button_background);
        apply_color!(button_foreground, fallback = self.foreground);
        apply_background_color!(
            button_hover,
            fallback = self.input.mix_oklab(transparent, 0.5)
        );
        apply_background_color!(
            button_active,
            fallback = self.input.mix_oklab(transparent, 0.7)
        );
        apply_background_color!(primary);
        apply_color!(primary_foreground, fallback = self.foreground);
        apply_background_color!(
            primary_hover,
            fallback = self.background.blend(self.primary.opacity(hover_opacity))
        );
        apply_background_color!(
            primary_active,
            fallback = self.primary.darken(active_darken)
        );
        apply_background_color!(button_primary, fallback = tokens.primary);
        apply_color!(
            button_primary_foreground,
            fallback = self.primary_foreground
        );
        apply_background_color!(button_primary_hover, fallback = tokens.primary_hover);
        apply_background_color!(button_primary_active, fallback = tokens.primary_active);
        apply_background_color!(secondary);
        apply_color!(secondary_foreground, fallback = self.foreground);
        apply_background_color!(
            secondary_hover,
            fallback = self.background.blend(self.secondary.opacity(hover_opacity))
        );
        apply_background_color!(
            secondary_active,
            fallback = self.secondary.darken(active_darken)
        );
        apply_background_color!(button_secondary, fallback = tokens.secondary);
        apply_color!(
            button_secondary_foreground,
            fallback = self.secondary_foreground
        );
        apply_background_color!(button_secondary_hover, fallback = tokens.secondary_hover);
        apply_background_color!(button_secondary_active, fallback = tokens.secondary_active);
        apply_background_color!(success, fallback = self.green);
        apply_color!(success_foreground, fallback = self.primary_foreground);
        apply_background_color!(
            success_hover,
            fallback = self.background.blend(self.success.opacity(hover_opacity))
        );
        apply_background_color!(
            success_active,
            fallback = self.success.darken(active_darken)
        );
        apply_tinted_button!(
            success,
            button_success,
            button_success_hover,
            button_success_active,
            button_success_foreground
        );
        apply_background_color!(info, fallback = self.cyan);
        apply_color!(info_foreground, fallback = self.primary_foreground);
        apply_background_color!(
            info_hover,
            fallback = self.background.blend(self.info.opacity(hover_opacity))
        );
        apply_background_color!(info_active, fallback = self.info.darken(active_darken));
        apply_tinted_button!(
            info,
            button_info,
            button_info_hover,
            button_info_active,
            button_info_foreground
        );
        apply_background_color!(warning, fallback = self.yellow);
        apply_color!(warning_foreground, fallback = self.primary_foreground);
        apply_background_color!(
            warning_hover,
            fallback = self.background.blend(self.warning.opacity(0.9))
        );
        apply_background_color!(
            warning_active,
            fallback = self.background.blend(self.warning.darken(active_darken))
        );
        apply_tinted_button!(
            warning,
            button_warning,
            button_warning_hover,
            button_warning_active,
            button_warning_foreground
        );

        // Other colors
        apply_background_color!(accent, fallback = tokens.secondary);
        apply_color!(accent_foreground, fallback = self.foreground);
        apply_background_color!(accordion, fallback = tokens.background);
        apply_background_color!(
            group_box,
            fallback = self
                .background
                .blend(
                    self.secondary
                        .opacity(if config.mode.is_dark() { 0.3 } else { 0.4 })
                )
        );
        apply_color!(group_box_foreground, fallback = self.foreground);
        apply_color!(caret, fallback = self.primary);
        apply_color!(chart_1, fallback = self.blue.lighten(0.4));
        apply_color!(chart_2, fallback = self.blue.lighten(0.2));
        apply_color!(chart_3, fallback = self.blue);
        apply_color!(chart_4, fallback = self.blue.darken(0.2));
        apply_color!(chart_5, fallback = self.blue.darken(0.4));
        apply_color!(chart_bullish, fallback = self.green);
        apply_color!(chart_bearish, fallback = self.red);
        apply_color!(chart_grid, fallback = self.border.opacity(0.6));
        apply_background_color!(danger, fallback = self.red);
        apply_background_color!(danger_active, fallback = self.danger.darken(active_darken));
        apply_color!(danger_foreground, fallback = self.primary_foreground);
        apply_background_color!(
            danger_hover,
            fallback = self.background.blend(self.danger.opacity(0.9))
        );
        apply_tinted_button!(
            danger,
            button_danger,
            button_danger_hover,
            button_danger_active,
            button_danger_foreground
        );
        apply_background_color!(
            description_list_label,
            fallback = self.background.blend(self.border.opacity(0.2))
        );
        apply_color!(
            description_list_label_foreground,
            fallback = self.muted_foreground
        );
        apply_color!(drag_border, fallback = self.primary.opacity(0.65));
        apply_background_color!(drop_target, fallback = self.primary.opacity(0.2));
        apply_color!(link, fallback = self.primary);
        apply_color!(link_active, fallback = self.link);
        apply_color!(link_hover, fallback = self.link);
        apply_background_color!(list, fallback = tokens.background);
        apply_background_color!(
            list_active,
            fallback = self.background.blend(self.primary.opacity(0.1))
        );
        apply_color!(
            list_active_border,
            fallback = self.background.blend(self.primary.opacity(0.6))
        );
        apply_background_color!(list_even, fallback = tokens.list);
        apply_background_color!(list_head, fallback = tokens.list);
        apply_background_color!(list_hover, fallback = self.accent.opacity(0.6));
        apply_background_color!(popover, fallback = tokens.background);
        apply_color!(popover_foreground, fallback = self.foreground);
        apply_background_color!(progress_bar, fallback = tokens.primary);
        apply_color!(ring, fallback = self.blue);
        apply_background_color!(scrollbar, fallback = tokens.background);
        apply_background_color!(scrollbar_thumb, fallback = tokens.accent);
        apply_background_color!(scrollbar_thumb_hover, fallback = tokens.scrollbar_thumb);
        apply_background_color!(search_match, fallback = self.yellow.alpha(0.25));
        apply_background_color!(search_match_active, fallback = self.yellow.alpha(0.55));
        apply_background_color!(selection, fallback = tokens.primary);
        apply_background_color!(
            sidebar,
            fallback = self.background.blend(self.border.opacity(0.15))
        );
        apply_background_color!(sidebar_accent, fallback = tokens.accent);
        apply_color!(sidebar_accent_foreground, fallback = self.accent_foreground);
        apply_color!(sidebar_border, fallback = self.border);
        apply_color!(sidebar_foreground, fallback = self.foreground);
        apply_background_color!(sidebar_primary, fallback = tokens.primary);
        apply_color!(
            sidebar_primary_foreground,
            fallback = self.primary_foreground
        );
        apply_background_color!(skeleton, fallback = tokens.secondary);
        apply_background_color!(slider_bar, fallback = tokens.primary);
        apply_background_color!(slider_thumb, fallback = self.primary_foreground);
        apply_background_color!(switch, fallback = tokens.secondary_active);
        apply_background_color!(switch_thumb, fallback = tokens.background);
        apply_background_color!(tab, fallback = tokens.background);
        apply_background_color!(tab_active, fallback = tokens.background);
        apply_color!(tab_active_foreground, fallback = self.foreground);
        apply_background_color!(tab_bar, fallback = tokens.background);
        apply_background_color!(tab_bar_segmented, fallback = tokens.background);
        apply_color!(tab_foreground, fallback = self.foreground);
        apply_background_color!(table, fallback = tokens.list);
        apply_background_color!(table_active, fallback = tokens.list_active);
        apply_color!(table_active_border, fallback = self.list_active_border);
        apply_background_color!(table_even, fallback = tokens.list_even);
        apply_background_color!(table_head, fallback = tokens.list_head);
        apply_color!(table_head_foreground, fallback = self.muted_foreground);
        apply_background_color!(table_foot, fallback = tokens.list_head);
        apply_color!(table_foot_foreground, fallback = self.muted_foreground);
        apply_background_color!(table_hover, fallback = tokens.list_hover);
        apply_color!(table_row_border, fallback = self.border);
        apply_background_color!(title_bar, fallback = tokens.background);
        apply_color!(title_bar_border, fallback = self.border);
        apply_background_color!(status_bar, fallback = tokens.title_bar);
        apply_color!(status_bar_border, fallback = self.title_bar_border);
        apply_background_color!(overlay);
        apply_color!(window_border, fallback = self.border);

        // TODO: Apply default fallback colors to highlight.

        // Ensure opacity for list_active, table_active, selection.
        let clamp_alpha = |raw: Option<&str>, color: Hsla, background: Background, max: f32| {
            let base = color.a;
            let target = base.min(max);
            let color = color.alpha(target);
            let background = raw
                .and_then(|value| try_parse_background_clamped(value, max).ok())
                .unwrap_or_else(|| {
                    let factor = if base > 0. { target / base } else { 1. };
                    background.opacity(factor)
                });
            (color, ThemeToken::new(color, background))
        };

        (self.list_active, tokens.list_active) = clamp_alpha(
            colors.list_active.as_deref(),
            self.list_active,
            tokens.list_active.background,
            0.2,
        );
        (self.table_active, tokens.table_active) = clamp_alpha(
            colors.table_active.as_deref(),
            self.table_active,
            tokens.table_active.background,
            0.2,
        );
        (self.selection, tokens.selection) = clamp_alpha(
            colors.selection.as_deref(),
            self.selection,
            tokens.selection.background,
            0.3,
        );

        tokens
    }
}

impl Theme {
    /// Apply the given theme configuration to the current theme.
    ///
    /// Every setting the file leaves out takes its default for the file's
    /// mode, so nothing of the theme applied before carries over: its colors,
    /// syntax highlighting, fonts and sizes, radii and shadow. Settings a
    /// theme file has no key for, such as [`Theme::scrollbar_mode`] and
    /// [`Theme::focus_ring`], stay as they are. The application's
    /// [`FontOverrides`](super::FontOverrides) win over the file's fonts.
    pub fn apply_config(&mut self, config: &Rc<ThemeConfig>) {
        if config.mode.is_dark() {
            self.dark_theme = config.clone();
        } else {
            self.light_theme = config.clone();
        }
        self.highlight_theme = match &config.highlight {
            Some(style) => Arc::new(HighlightTheme {
                name: config.name.to_string(),
                appearance: config.mode,
                style: style.clone(),
            }),
            None if config.mode.is_dark() => HighlightTheme::default_dark(),
            None => HighlightTheme::default_light(),
        };

        let default_colors = if config.mode.is_dark() {
            ThemeColor::dark()
        } else {
            ThemeColor::light()
        };

        self.apply_fonts(config);
        self.radius = config
            .radius
            .map_or(DEFAULT_RADIUS, |radius| px(radius as f32));
        self.radius_lg = config
            .radius_lg
            .map_or(DEFAULT_RADIUS_LG, |radius| px(radius as f32));
        self.shadow = config.shadow.unwrap_or(DEFAULT_SHADOW);

        self.tokens = self.colors.apply_config(&config, &default_colors);
        self.mode = config.mode;
    }

    /// Set the fonts from `config`, with the application's
    /// [`FontOverrides`](super::FontOverrides) over it and the defaults where
    /// neither says.
    pub(crate) fn apply_fonts(&mut self, config: &ThemeConfig) {
        let overrides = &self.font_overrides;
        let font_size = overrides
            .font_size()
            .unwrap_or_else(|| config.font_size.map_or(DEFAULT_FONT_SIZE, px));
        let font_family = overrides
            .font_family()
            .or(config.font_family.as_ref())
            .cloned()
            .unwrap_or_else(super::system_font::default_font_family);
        let mono_font_family = overrides
            .mono_font_family()
            .or(config.mono_font_family.as_ref())
            .cloned()
            .unwrap_or_else(super::mono_font::default_installed_mono_font_family);
        let mono_font_size = overrides
            .mono_font_size()
            .unwrap_or_else(|| config.mono_font_size.map_or(DEFAULT_MONO_FONT_SIZE, px));
        // Theme files name no font features, so without an override the font
        // keeps its own.
        let mono_font_features = overrides.mono_font_features().cloned().unwrap_or_default();
        self.font_size = font_size;
        self.font_family = font_family;
        self.mono_font_family = mono_font_family;
        self.mono_font_size = mono_font_size;
        self.mono_font_features = mono_font_features;
    }
}

#[cfg(test)]
mod tests {
    use gpui::{linear_color_stop, linear_gradient, px};

    use crate::{Colorize as _, Theme, ThemeConfig, ThemeMode, ThemeSet, try_parse_color};

    #[test]
    fn every_color_key_accepts_null() {
        let schema = schemars::schema_for!(super::ThemeConfigColors);
        let colors = schema.as_value()["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(|key| (key.clone(), serde_json::Value::Null))
            .collect::<serde_json::Map<_, _>>();
        let config: ThemeConfig =
            serde_json::from_value(serde_json::json!({"colors": colors})).unwrap();
        assert_eq!(config.colors.control_style, super::ControlStyle::Standard);
    }

    #[test]
    fn invalid_control_settings_keep_the_other_themes_in_the_file() {
        for invalid in serde_json::json!([null, true, 1, [], {"relief": null}, "#00000g"])
            .as_array()
            .unwrap()
        {
            let set: ThemeSet = serde_json::from_value(serde_json::json!({
                "themes": [
                    {"colors": {"control.style": invalid, "control.shadow": invalid}},
                    {"colors": {"control.style": "relief", "control.shadow": "black/40"}}
                ]
            }))
            .unwrap();
            assert_eq!(
                set.themes[0].colors.control_style,
                super::ControlStyle::Standard
            );
            assert_eq!(set.themes[0].colors.control_shadow, None);
            assert_eq!(
                set.themes[1].colors.control_style,
                super::ControlStyle::Relief
            );
            assert_eq!(
                set.themes[1].colors.control_shadow,
                Some(try_parse_color("black/40").unwrap())
            );
        }
    }

    #[test]
    fn search_match_tokens_default_and_accept_theme_overrides() {
        for mode in ["light", "dark"] {
            let config: std::rc::Rc<ThemeConfig> = serde_json::from_value(serde_json::json!({
                "name": "Search",
                "mode": mode,
                "colors": { "base.yellow": "#eab308" }
            }))
            .unwrap();
            let mut theme = Theme::default();
            theme.apply_config(&config);
            assert_eq!(theme.search_match, theme.yellow.alpha(0.25));
            assert_eq!(theme.search_match_active, theme.yellow.alpha(0.55));
            assert_eq!(theme.tokens.search_match.color, theme.search_match);
            assert_eq!(
                theme.tokens.search_match_active.color,
                theme.search_match_active
            );

            let custom: std::rc::Rc<ThemeConfig> = serde_json::from_value(serde_json::json!({
                "name": "Search overrides",
                "mode": mode,
                "colors": {
                    "search.match.background": "#33669940",
                    "search.match.active.background": "linear-gradient(#ff000080, #00ff0080)"
                }
            }))
            .unwrap();
            theme.apply_config(&custom);
            assert_eq!(theme.search_match, try_parse_color("#33669940").unwrap());
            assert_ne!(
                theme.tokens.search_match_active.background,
                gpui::Background::from(theme.search_match_active)
            );
            let serialized = serde_json::to_value(&custom).unwrap();
            assert_eq!(serialized["colors"]["search.match.background"], "#33669940");
            theme.apply_config(&config);
            assert_eq!(theme.search_match_active, theme.yellow.alpha(0.55));
        }
    }

    #[test]
    fn segmented_background_defaults_to_the_background_and_accepts_an_override() {
        for mode in ["light", "dark"] {
            let config: std::rc::Rc<ThemeConfig> = serde_json::from_value(serde_json::json!({
                "name": "Window",
                "mode": mode,
                "colors": { "background": "#808080", "secondary.background": "#606060" }
            }))
            .unwrap();
            let mut theme = Theme::default();
            theme.apply_config(&config);
            assert_eq!(theme.tab_bar_segmented, try_parse_color("#808080").unwrap());
            assert_eq!(
                theme.tokens.tab_bar_segmented.color,
                theme.tab_bar_segmented
            );

            let custom: std::rc::Rc<ThemeConfig> = serde_json::from_value(serde_json::json!({
                "name": "Custom inset",
                "mode": mode,
                "colors": { "tab_bar.segmented.background": "#123456" }
            }))
            .unwrap();
            theme.apply_config(&custom);
            assert_eq!(theme.tab_bar_segmented, try_parse_color("#123456").unwrap());
        }
    }

    #[test]
    fn test_semantic_theme_config_parses_and_roundtrips() {
        let value = serde_json::json!({
            "name": "Semantic",
            "mode": "dark",
            "tokens": {
                "colors": {
                    "surface": "#111827",
                    "surface_foreground": "#f9fafb",
                    "primary": "#2563eb",
                    "destructive": "#dc2626"
                },
                "radius": { "sm": 2.0, "md": 6.0, "lg": 10.0 },
                "spacing": { "xs": 4.0, "md": 12.0, "xl": 24.0 },
                "typography": {
                    "sans": "Inter",
                    "md": { "size": 15.0, "line_height": 22.0 }
                }
            }
        });
        let config: super::SemanticThemeConfigFile = serde_json::from_value(value).unwrap();
        let serialized = serde_json::to_string(&config).unwrap();
        let reparsed: super::SemanticThemeConfigFile = serde_json::from_str(&serialized).unwrap();
        let semantic = reparsed.tokens;

        assert_eq!(semantic.colors.surface.as_deref(), Some("#111827"));
        assert_eq!(semantic.colors.destructive.as_deref(), Some("#dc2626"));
        assert_eq!(semantic.radius.lg, Some(10.0));
        assert_eq!(semantic.spacing.xl, Some(24.0));
        assert_eq!(semantic.typography.sans.as_deref(), Some("Inter"));
        assert_eq!(semantic.typography.md.line_height, Some(22.0));

        let mut theme = Theme::default();
        let resolved = theme.apply_semantic_config_str(&serialized).unwrap();
        assert_eq!(theme.primary, try_parse_color("#2563eb").unwrap());
        assert_eq!(resolved.spacing.xl, px(24.));
        assert_eq!(resolved.typography.md.line_height, px(22.));
    }

    #[test]
    fn test_semantic_tokens_override_legacy_generic_fields_only() {
        let config = serde_json::from_value::<super::SemanticThemeConfigFile>(serde_json::json!({
            "tokens": {
                "colors": { "primary": "#2563eb", "destructive": "#b91c1c" },
                "spacing": { "md": 14.0 },
                "typography": { "md": { "size": 15.0 } }
            }
        }))
        .unwrap();
        let mut theme = Theme::default();
        let component_color = theme.button_primary;
        let resolved = theme.apply_semantic_config(&config.tokens);

        assert_eq!(theme.primary, try_parse_color("#2563eb").unwrap());
        assert_eq!(theme.danger, try_parse_color("#b91c1c").unwrap());
        assert_eq!(theme.button_primary, component_color);
        assert_eq!(resolved.spacing.md, px(14.));
        assert_eq!(resolved.typography.md.size, px(15.));
    }

    #[test]
    fn test_legacy_config_without_semantic_tokens_is_unchanged() {
        let config = serde_json::from_value::<ThemeConfig>(serde_json::json!({
            "name": "Legacy",
            "mode": "light",
            "radius": 7,
            "colors": { "primary.background": "#7c3aed" }
        }))
        .unwrap();
        let mut theme = Theme::default();
        theme.apply_config(&std::rc::Rc::new(config));
        assert_eq!(theme.primary, try_parse_color("#7c3aed").unwrap());
        assert_eq!(theme.radius, px(7.));
        assert_eq!(theme.semantic_tokens().spacing, Default::default());
    }

    #[test]
    fn test_apply_config_reads_the_chart_colors() {
        let config = serde_json::from_value::<ThemeConfig>(serde_json::json!({
            "name": "Palette",
            "mode": "light",
            "colors": {
                "chart.1": "#111111",
                "chart.2": "not a color",
                "chart.3": "#333333",
                "chart.bullish": "#00ff00",
                "chart.bearish": "#ff0000",
                "chart.grid": "#eeeeee"
            }
        }))
        .unwrap();

        let mut theme = Theme::default();
        theme.apply_config(&std::rc::Rc::new(config));

        // The keys match the fields; an unparsable or missing one falls back
        // to the ramp of the base blue.
        assert_eq!(theme.chart_1, try_parse_color("#111111").unwrap());
        assert_eq!(theme.chart_2, theme.blue.lighten(0.2));
        assert_eq!(theme.chart_3, try_parse_color("#333333").unwrap());
        assert_eq!(theme.chart_4, theme.blue.darken(0.2));
        assert_eq!(theme.chart_5, theme.blue.darken(0.4));
        assert_eq!(theme.tokens.chart_3.color, theme.chart_3);
        assert_eq!(theme.chart_bullish, try_parse_color("#00ff00").unwrap());
        assert_eq!(theme.chart_bearish, try_parse_color("#ff0000").unwrap());
        assert_eq!(theme.chart_grid, try_parse_color("#eeeeee").unwrap());

        theme.apply_config(&std::rc::Rc::new(ThemeConfig::default()));
        assert_eq!(theme.chart_grid, theme.border.opacity(0.6));
    }

    /// A theme's radius, shadow, fonts and syntax colors last only until the
    /// next theme: one that leaves them out gets the defaults, whichever
    /// theme came before.
    #[test]
    fn test_apply_config_resets_the_settings_a_theme_leaves_out() {
        let square = std::rc::Rc::new(
            serde_json::from_value::<ThemeConfig>(serde_json::json!({
                "name": "Square",
                "mode": "dark",
                "radius": 0,
                "radius.lg": 0,
                "shadow": false,
                "font.size": 20,
                "font.family": "Inter",
                "mono_font.family": "JetBrains Mono",
                "mono_font.size": 11,
                "colors": { "background": "#000000" },
                "highlight": {
                    "editor.background": "#000000",
                    "syntax": { "comment": { "color": "#00ff00" } }
                }
            }))
            .unwrap(),
        );
        let plain = |mode: &str| {
            std::rc::Rc::new(
                serde_json::from_value::<ThemeConfig>(serde_json::json!({
                    "name": "Plain",
                    "mode": mode,
                    "colors": { "background": "#336699" }
                }))
                .unwrap(),
            )
        };
        let defaults = Theme::default();

        for mode in ["dark", "light"] {
            let plain = plain(mode);
            let mut theme = Theme::default();
            theme.apply_config(&square);
            assert_eq!(theme.radius, px(0.));
            assert_eq!(theme.radius_lg, px(0.));
            assert!(!theme.shadow);
            assert_eq!(theme.font_size, px(20.));
            assert_eq!(theme.font_family, "Inter");
            assert_eq!(theme.mono_font_family, "JetBrains Mono");
            assert_eq!(theme.mono_font_size, px(11.));
            assert_eq!(theme.highlight_theme.name, "Square");

            theme.apply_config(&plain);
            assert_eq!(theme.radius, defaults.radius, "{mode}");
            assert_eq!(theme.radius_lg, defaults.radius_lg, "{mode}");
            assert_eq!(theme.shadow, defaults.shadow, "{mode}");
            assert_eq!(theme.font_size, defaults.font_size, "{mode}");
            // The default families, or the installed fonts they resolve to
            // once a test with fonts has resolved them.
            let ui_fonts = [
                defaults.font_family.clone(),
                crate::theme::system_font::default_font_family(),
            ];
            assert!(ui_fonts.contains(&theme.font_family), "{mode}");
            let mono_fonts = [
                defaults.mono_font_family.clone(),
                crate::theme::mono_font::default_installed_mono_font_family(),
            ];
            assert!(mono_fonts.contains(&theme.mono_font_family), "{mode}");
            assert_eq!(theme.mono_font_size, defaults.mono_font_size, "{mode}");
            let default_highlight = if mode == "dark" {
                crate::highlighter::HighlightTheme::default_dark()
            } else {
                crate::highlighter::HighlightTheme::default_light()
            };
            assert!(std::sync::Arc::ptr_eq(
                &theme.highlight_theme,
                &default_highlight
            ));

            // The other way round, the second theme's settings apply.
            let mut theme = Theme::default();
            theme.apply_config(&plain);
            theme.apply_config(&square);
            assert_eq!(theme.radius, px(0.));
            assert_eq!(theme.radius_lg, px(0.));
            assert!(!theme.shadow);
            assert_eq!(theme.font_family, "Inter");
            assert_eq!(theme.highlight_theme.name, "Square");
        }
    }

    #[test]
    fn test_config_reads_the_other_names_of_keys() {
        let config = serde_json::from_value::<ThemeConfig>(serde_json::json!({
            "name": "Aliases",
            "mode": "light",
            "colors": {
                "link.foreground": "#111111",
                "link.hover.foreground": "#222222",
                "drag_border": "#333333",
                "progress_bar.background": "#444444",
                "slider.bar.background": "#555555",
                "description_list_label.foreground": "#666666",
                "window_border": "#777777",
                // Set under both names: the key's own name wins.
                "link.active.foreground": "#888888",
                "link.active": "#999999"
            },
            "highlight": {
                "syntax": {
                    "comment": { "color": "#aaaaaa" },
                    "comment.doc": { "color": "#bbbbbb" }
                }
            }
        }))
        .unwrap();

        let mut theme = Theme::default();
        theme.apply_config(&std::rc::Rc::new(config));
        let color = |hex| try_parse_color(hex).unwrap();
        assert_eq!(theme.link, color("#111111"));
        assert_eq!(theme.link_hover, color("#222222"));
        assert_eq!(theme.link_active, color("#999999"));
        assert_eq!(theme.drag_border, color("#333333"));
        assert_eq!(theme.progress_bar, color("#444444"));
        assert_eq!(theme.slider_bar, color("#555555"));
        assert_eq!(theme.description_list_label_foreground, color("#666666"));
        assert_eq!(theme.window_border, color("#777777"));
        assert_eq!(
            theme
                .highlight_theme
                .style
                .syntax
                .style("comment.doc")
                .unwrap()
                .color,
            Some(color("#bbbbbb"))
        );
    }

    #[test]
    fn test_config_with_a_key_under_both_names_loads() {
        let config = serde_json::from_value::<ThemeConfig>(serde_json::json!({
            "name": "Both",
            "colors": { "drag_border": "#333333", "drag.border": "#444444" },
            "highlight": {
                "syntax": {
                    "comment_doc": { "color": "#aaaaaa" },
                    "comment.doc": { "color": "#bbbbbb" }
                }
            }
        }))
        .unwrap();
        assert_eq!(config.colors.drag_border.as_deref(), Some("#444444"));
        let syntax = config.highlight.unwrap().syntax;
        assert_eq!(
            syntax.style("comment.doc").unwrap().color,
            Some(try_parse_color("#aaaaaa").unwrap())
        );
    }

    #[test]
    fn test_tinted_buttons_derive_readable_text() {
        let pale = serde_json::json!({
            "background": "#ffffff",
            "danger.background": "#ff8080",
            "warning.background": "#ffe066",
            "success.background": "#7ce08a",
            "info.background": "#7fd8f0"
        });
        let deep = serde_json::json!({
            "background": "#202020",
            "danger.background": "#8b1a1a",
            "warning.background": "#7a5c00",
            "success.background": "#1e5e2a",
            "info.background": "#14506b"
        });
        let configs = [
            ("light", serde_json::json!({})),
            ("dark", serde_json::json!({})),
            ("light", pale),
            ("dark", deep),
        ];
        for (mode, colors) in configs {
            let config = serde_json::from_value::<ThemeConfig>(
                serde_json::json!({ "name": "Tinted", "mode": mode, "colors": colors }),
            )
            .unwrap();
            let mut theme = Theme::default();
            theme.apply_config(&std::rc::Rc::new(config));
            let buttons = [
                (
                    theme.button_danger_foreground,
                    [
                        theme.button_danger,
                        theme.button_danger_hover,
                        theme.button_danger_active,
                    ],
                ),
                (
                    theme.button_success_foreground,
                    [
                        theme.button_success,
                        theme.button_success_hover,
                        theme.button_success_active,
                    ],
                ),
                (
                    theme.button_warning_foreground,
                    [
                        theme.button_warning,
                        theme.button_warning_hover,
                        theme.button_warning_active,
                    ],
                ),
                (
                    theme.button_info_foreground,
                    [
                        theme.button_info,
                        theme.button_info_hover,
                        theme.button_info_active,
                    ],
                ),
            ];
            for (text, fills) in buttons {
                for fill in fills {
                    let fill = theme.background.blend(fill);
                    let ratio = crate::theme::color::contrast_ratio(text, fill);
                    assert!(
                        ratio >= 4.5,
                        "{mode}: {ratio} for {} on {}",
                        text.to_hex(),
                        fill.to_hex()
                    );
                }
            }
        }

        // Text a theme sets stays as it is.
        let config = serde_json::from_value::<ThemeConfig>(serde_json::json!({
            "name": "Set",
            "colors": { "button.danger.foreground": "#ff0000" }
        }))
        .unwrap();
        let mut theme = Theme::default();
        theme.apply_config(&std::rc::Rc::new(config));
        assert_eq!(
            theme.button_danger_foreground,
            try_parse_color("#ff0000").unwrap()
        );
    }

    #[test]
    fn test_apply_config_preserves_gradient_background_and_solid_color_fallback() {
        let config = serde_json::from_value::<ThemeConfig>(serde_json::json!({
            "name": "Gradient",
            "mode": "light",
            "colors": {
                "primary.background": "linear-gradient(135deg, #4F46E5, #06B6D4)",
                "button.primary.hover.background": "linear-gradient(to right, red-500 25%, blue-600 75%)"
            }
        }))
        .unwrap();

        let mut theme = Theme::default();
        theme.apply_config(&std::rc::Rc::new(config));

        let primary_from = try_parse_color("#4F46E5").unwrap();
        let primary_to = try_parse_color("#06B6D4").unwrap();
        assert_eq!(theme.primary, primary_from);
        assert_eq!(theme.tokens.primary.color, primary_from);
        assert_eq!(
            theme.tokens.primary.background,
            linear_gradient(
                135.,
                linear_color_stop(primary_from, 0.),
                linear_color_stop(primary_to, 1.)
            )
        );
        assert_eq!(
            theme.tokens.button_primary.background,
            theme.tokens.primary.background
        );
        assert_eq!(
            theme.tokens.button_primary_hover.background,
            linear_gradient(
                90.,
                linear_color_stop(crate::red_500(), 0.25),
                linear_color_stop(crate::blue_600(), 0.75)
            )
        );
        assert_eq!(theme.mode, ThemeMode::Light);
    }

    #[test]
    fn test_aurora_theme_parses_gradient_backgrounds() {
        let theme_set =
            serde_json::from_str::<ThemeSet>(include_str!("../../../../themes/aurora.json"))
                .unwrap();
        assert_eq!(theme_set.themes.len(), 1);
        assert!(theme_set.themes.iter().all(|theme| !theme.mode.is_dark()));

        let light = theme_set
            .themes
            .iter()
            .find(|theme| theme.name.as_ref() == "Aurora Light")
            .unwrap();
        let mut theme = Theme::default();
        theme.apply_config(&std::rc::Rc::new(light.clone()));

        assert_ne!(
            theme.tokens.button_primary.background,
            theme.button_primary.into()
        );
        assert_eq!(theme.tokens.background.background, theme.background.into());
        assert_eq!(theme.button_primary, try_parse_color("#1E293B").unwrap());
        assert_eq!(theme.background, try_parse_color("#FFFFFF").unwrap());
        assert_ne!(
            theme.tokens.progress_bar.background,
            theme.progress_bar.into()
        );
        assert_ne!(
            theme.tokens.scrollbar_thumb.background,
            theme.scrollbar_thumb.into()
        );
        assert_ne!(theme.tokens.switch.background, theme.switch.into());
        assert_ne!(
            theme.tokens.switch_thumb.background,
            theme.switch_thumb.into()
        );
        assert_ne!(theme.tokens.title_bar.background, theme.title_bar.into());
        assert_ne!(theme.tokens.status_bar.background, theme.status_bar.into());
    }

    #[test]
    fn test_apply_config_clamps_highlight_alpha_per_gradient_stop() {
        let config = serde_json::from_value::<ThemeConfig>(serde_json::json!({
            "name": "Highlight",
            "mode": "light",
            "colors": {
                // Solid above the cap: must be capped to 0.2, not attenuated twice.
                "list.active.background": "#3b82f6",
                // Gradient with a faint `from` stop and an opaque `to` stop: the
                // `to` stop must be clamped independently, not left at full alpha.
                "table.active.background": "linear-gradient(#bfdbfe33, #3b82f6)",
                // Gradient with a transparent `from` stop: the opaque `to` stop
                // must still be clamped (the `base == 0` factor fallback used to
                // leave it untouched).
                "selection.background": "linear-gradient(#3b82f600, #3b82f6)",
            }
        }))
        .unwrap();

        let mut theme = Theme::default();
        theme.apply_config(&std::rc::Rc::new(config));

        // Solid: representative color and rendered background both capped at 0.2.
        let blue = try_parse_color("#3b82f6").unwrap();
        assert_eq!(theme.list_active, blue.alpha(0.2));
        assert_eq!(theme.tokens.list_active.background, blue.alpha(0.2).into());

        // Gradient: the opaque `to` stop is clamped to 0.2, not left fully opaque.
        let faint = try_parse_color("#bfdbfe33").unwrap();
        assert_eq!(
            theme.tokens.table_active.background,
            linear_gradient(
                180.,
                linear_color_stop(faint.alpha(faint.a.min(0.2)), 0.),
                linear_color_stop(blue.alpha(0.2), 1.),
            )
        );

        // Gradient: a transparent `from` stop stays transparent while the opaque
        // `to` stop is still clamped to 0.3 (selection cap).
        let clear = try_parse_color("#3b82f600").unwrap();
        assert_eq!(
            theme.tokens.selection.background,
            linear_gradient(
                180.,
                linear_color_stop(clear.alpha(clear.a.min(0.3)), 0.),
                linear_color_stop(blue.alpha(0.3), 1.),
            )
        );
    }
}
