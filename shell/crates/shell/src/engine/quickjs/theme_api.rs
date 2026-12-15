//! JavaScript access to gpui-base's current semantic theme.
use crate::{theme_tokens, value::Bridged};
use gpui_base::{Theme, ThemeAppearance};
use rquickjs::{Ctx, Exception, Object, Result as JsResult, Value, function::Func};
use serde::Deserialize;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

thread_local! {
    static SNAPSHOT_CACHE: RefCell<ThemeSnapshotCache> = RefCell::new(ThemeSnapshotCache::default());
}

#[derive(Default)]
struct ThemeSnapshotCache {
    entry: Option<(gpui_base::SemanticThemeTokens, ThemeAppearance, Rc<String>)>,
}

impl ThemeSnapshotCache {
    fn snapshot(
        &mut self,
        tokens: &gpui_base::SemanticThemeTokens,
        appearance: ThemeAppearance,
    ) -> Rc<String> {
        if let Some((cached_tokens, cached_appearance, json)) = &self.entry
            && cached_tokens == tokens
            && *cached_appearance == appearance
        {
            return json.clone();
        }

        let json = Rc::new(build_snapshot_json(tokens, appearance));
        self.entry = Some((tokens.clone(), appearance, json.clone()));
        json
    }
}

#[derive(Deserialize)]
struct ScriptTheme {
    appearance: ThemeAppearance,
    tokens: ScriptTokens,
}
#[derive(Deserialize)]
struct ScriptTokens {
    colors: HashMap<String, String>,
    spacing: HashMap<String, f32>,
    radius: HashMap<String, f32>,
    /// Optional typography overrides. A theme must supply colors, spacing, and
    /// radii in full. Omitting typography preserves the existing type scale.
    #[serde(default)]
    typography: TypographyOverride,
}

/// Changes to individual typography tokens. Every field is optional. For
/// example, a script can set `md`, the window's base text size, without
/// specifying line height, weight, or font families.
#[derive(Default, Deserialize)]
#[serde(default)]
struct TypographyOverride {
    /// The font family used for the text scale.
    sans: Option<String>,
    xs: TextStyleOverride,
    sm: TextStyleOverride,
    md: TextStyleOverride,
    lg: TextStyleOverride,
    xl: TextStyleOverride,
    /// The font family for code. Its `mono_md` size defaults to 13px
    /// independently of the regular `md` size of 16px.
    mono: Option<String>,
    mono_md: TextStyleOverride,
}

/// One entry of a [`TypographyOverride`], on the same terms.
#[derive(Default, Deserialize)]
#[serde(default)]
struct TextStyleOverride {
    size: Option<f32>,
    line_height: Option<f32>,
    weight: Option<f32>,
}

pub fn install(ctx: &Ctx<'_>, module: &Object<'_>) -> JsResult<()> {
    ctx.globals().set(
        "__theme_revision",
        Func::from(|| -> u32 { theme_tokens::revision() }),
    )?;
    ctx.globals().set(
        "__theme_snapshot",
        Func::from(|_: Ctx<'_>| -> JsResult<String> { Ok(snapshot_json().as_ref().clone()) }),
    )?;
    module.set("set_theme", Func::from(set_theme))?;
    Ok(())
}

fn set_theme<'js>(ctx: Ctx<'js>, value: Value<'js>) -> JsResult<()> {
    if matches!(
        crate::scope::current_phase(),
        Some(crate::scope::ScopePhase::Render) | Some(crate::scope::ScopePhase::Layout)
    ) {
        return Err(Exception::throw_type(
            &ctx,
            "set_theme(theme) cannot run during render or layout; switch themes from an event handler or task",
        ));
    }
    let source = ctx
        .json_stringify(value)?
        .ok_or_else(|| Exception::throw_type(&ctx, "set_theme(theme) expects an object"))?;
    let source = source.to_string()?;
    let supplied: ScriptTheme = serde_json::from_str(&source).map_err(|error| {
        Exception::throw_type(&ctx, &format!("invalid theme snapshot: {error}"))
    })?;
    crate::scope::with_current_app(|cx| {
        let mut tokens = Theme::global(cx).tokens;
        apply_colors(&mut tokens.colors, &supplied.tokens.colors)
            .map_err(|e| Exception::throw_type(&ctx, &e))?;
        apply_scale(
            theme_tokens::spacing_token_names(),
            &supplied.tokens.spacing,
            |name, value| set_spacing(&mut tokens.spacing, name, value),
        )
        .map_err(|e| Exception::throw_type(&ctx, &e))?;
        apply_scale(
            theme_tokens::radius_token_names(),
            &supplied.tokens.radius,
            |name, value| set_radius(&mut tokens.radius, name, value),
        )
        .map_err(|e| Exception::throw_type(&ctx, &e))?;
        apply_typography(&mut tokens.typography, &supplied.tokens.typography)
            .map_err(|e| Exception::throw_type(&ctx, &e))?;
        let base = Theme::global_mut(cx);
        base.appearance = supplied.appearance;
        base.tokens = tokens;
        theme_tokens::sync(cx);
        cx.refresh_windows();
        Ok::<(), rquickjs::Error>(())
    })
    .ok_or_else(|| {
        Exception::throw_type(
            &ctx,
            "set_theme(theme) needs a live host call; call it from an event handler",
        )
    })??;
    ctx.globals().set("__theme_dirty", true)?;
    Ok(())
}

fn apply_colors(
    colors: &mut gpui_base::ColorTokens,
    supplied: &HashMap<String, String>,
) -> Result<(), String> {
    for name in theme_tokens::color_token_names() {
        let source = supplied
            .get(*name)
            .ok_or_else(|| format!("theme tokens.colors is missing `{name}`"))?;
        let value = Bridged::Str(source.clone())
            .as_color()
            .map_err(|e| format!("theme color `{name}`: {e}"))?;
        match *name {
            "background" => colors.background = value,
            "foreground" => colors.foreground = value,
            "surface" => colors.surface = value,
            "surface_foreground" => colors.surface_foreground = value,
            "primary" => colors.primary = value,
            "primary_foreground" => colors.primary_foreground = value,
            "secondary" => colors.secondary = value,
            "secondary_foreground" => colors.secondary_foreground = value,
            "muted" => colors.muted = value,
            "muted_foreground" => colors.muted_foreground = value,
            "accent" => colors.accent = value,
            "accent_foreground" => colors.accent_foreground = value,
            "destructive" => colors.destructive = value,
            "destructive_foreground" => colors.destructive_foreground = value,
            "border" => colors.border = value,
            "input" => colors.input = value,
            "ring" => colors.ring = value,
            "selection" => colors.selection = value,
            _ => unreachable!(),
        }
    }
    Ok(())
}

fn apply_scale(
    names: &[&str],
    values: &HashMap<String, f32>,
    mut set: impl FnMut(&str, f32),
) -> Result<(), String> {
    for name in names {
        let value = *values
            .get(*name)
            .ok_or_else(|| format!("theme token scale is missing `{name}`"))?;
        if !value.is_finite() || value < 0. {
            return Err(format!(
                "theme token `{name}` must be finite and non-negative"
            ));
        }
        set(name, value);
    }
    Ok(())
}
/// Applies only the typography fields the script supplied. Pass font family
/// names through unchanged and let the platform handle missing fonts.
fn apply_typography(
    typography: &mut gpui_base::TypographyTokens,
    supplied: &TypographyOverride,
) -> Result<(), String> {
    if let Some(sans) = &supplied.sans {
        typography.sans = sans.clone().into();
    }
    if let Some(mono) = &supplied.mono {
        typography.mono = mono.clone().into();
    }
    for (name, style, token) in [
        ("xs", &supplied.xs, &mut typography.xs),
        ("sm", &supplied.sm, &mut typography.sm),
        ("md", &supplied.md, &mut typography.md),
        ("lg", &supplied.lg, &mut typography.lg),
        ("xl", &supplied.xl, &mut typography.xl),
        ("mono_md", &supplied.mono_md, &mut typography.mono_md),
    ] {
        apply_text_style(name, style, token)?;
    }
    Ok(())
}

fn apply_text_style(
    name: &str,
    supplied: &TextStyleOverride,
    token: &mut gpui_base::TextStyleToken,
) -> Result<(), String> {
    // A gap can be zero, but text size and line height must be positive for
    // the text to be readable.
    if let Some(size) = supplied.size {
        if !size.is_finite() || size <= 0. {
            return Err(format!("theme typography `{name}.size` must be above zero"));
        }
        token.size = gpui::px(size);
    }
    if let Some(line_height) = supplied.line_height {
        if !line_height.is_finite() || line_height <= 0. {
            return Err(format!(
                "theme typography `{name}.line_height` must be above zero"
            ));
        }
        token.line_height = gpui::px(line_height);
    }
    if let Some(weight) = supplied.weight {
        // Accept the CSS weight range.
        if !weight.is_finite() || !(1. ..=1000.).contains(&weight) {
            return Err(format!(
                "theme typography `{name}.weight` must be between 1 and 1000"
            ));
        }
        token.weight = gpui::FontWeight(weight);
    }
    Ok(())
}

fn set_spacing(t: &mut gpui_base::SpacingTokens, n: &str, v: f32) {
    let v = gpui::px(v);
    match n {
        "xxs" => t.xxs = v,
        "xs" => t.xs = v,
        "sm" => t.sm = v,
        "md" => t.md = v,
        "lg" => t.lg = v,
        "xl" => t.xl = v,
        "xxl" => t.xxl = v,
        _ => unreachable!(),
    }
}
fn set_radius(t: &mut gpui_base::RadiusTokens, n: &str, v: f32) {
    let v = gpui::px(v);
    match n {
        "none" => t.none = v,
        "sm" => t.sm = v,
        "md" => t.md = v,
        "lg" => t.lg = v,
        "xl" => t.xl = v,
        "full" => t.full = v,
        _ => unreachable!(),
    }
}

fn snapshot_json() -> Rc<String> {
    let theme = theme_tokens::snapshot();
    SNAPSHOT_CACHE.with(|cache| cache.borrow_mut().snapshot(&theme.tokens, theme.appearance))
}

fn build_snapshot_json(
    tokens: &gpui_base::SemanticThemeTokens,
    appearance: ThemeAppearance,
) -> String {
    let join = |v: Vec<String>| v.join(",");
    let pairs = theme_tokens::color_token_names()
        .iter()
        .filter_map(|n| {
            theme_tokens::resolve_color(&tokens.colors, n)
                .map(|c| format!("\"{n}\":\"{}\"", hex(c)))
        })
        .collect::<Vec<_>>();
    let colors = join(pairs.clone());
    let direct = join(pairs);
    let spacing = join(
        theme_tokens::spacing_token_names()
            .iter()
            .filter_map(|n| {
                theme_tokens::resolve_spacing(&tokens.spacing, n)
                    .map(|v| format!("\"{n}\":{}", f32::from(v)))
            })
            .collect(),
    );
    let radius = join(
        theme_tokens::radius_token_names()
            .iter()
            .filter_map(|n| {
                theme_tokens::resolve_radius(&tokens.radius, n)
                    .map(|v| format!("\"{n}\":{}", f32::from(v)))
            })
            .collect(),
    );
    let typography = {
        let t = &tokens.typography;
        let style = |name: &str, s: &gpui_base::TextStyleToken| {
            format!(
                "\"{name}\":{{\"size\":{},\"line_height\":{},\"weight\":{}}}",
                f32::from(s.size),
                f32::from(s.line_height),
                s.weight.0
            )
        };
        let mut parts = vec![
            format!("\"sans\":{}", json_string(&t.sans)),
            format!("\"mono\":{}", json_string(&t.mono)),
        ];
        parts.extend([
            style("xs", &t.xs),
            style("sm", &t.sm),
            style("md", &t.md),
            style("lg", &t.lg),
            style("xl", &t.xl),
            style("mono_md", &t.mono_md),
        ]);
        join(parts)
    };
    let name = match appearance {
        ThemeAppearance::Light => "light",
        ThemeAppearance::Dark => "dark",
    };
    format!(
        "{{{direct},\"colors\":{{{colors}}},\"spacing\":{{{spacing}}},\"radius\":{{{radius}}},\"typography\":{{{typography}}},\"appearance\":\"{name}\",\"is_dark\":{}}}",
        appearance == ThemeAppearance::Dark
    )
}
/// Quotes a font family name and escapes backslashes and double quotes.
fn json_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn hex(color: gpui::Hsla) -> String {
    let c = gpui::Rgba::from(color);
    let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_theme_snapshot_reuses_its_serialized_storage() {
        let tokens = gpui_base::SemanticThemeTokens::default();
        let mut cache = ThemeSnapshotCache::default();

        let first = cache.snapshot(&tokens, ThemeAppearance::Light);
        let second = cache.snapshot(&tokens, ThemeAppearance::Light);

        assert!(std::rc::Rc::ptr_eq(&first, &second));
    }

    #[test]
    fn changed_theme_snapshot_invalidates_serialized_storage() {
        let tokens = gpui_base::SemanticThemeTokens::default();
        let mut cache = ThemeSnapshotCache::default();

        let first = cache.snapshot(&tokens, ThemeAppearance::Light);
        let second = cache.snapshot(&tokens, ThemeAppearance::Dark);

        assert!(!std::rc::Rc::ptr_eq(&first, &second));
        assert_ne!(first, second);
    }
}
