//! Applies a script's style calls to a [`StyleRefinement`]. A chain like
//! `v_flex().size_full().bg("#ff0000").p(12)` uses two kinds of methods:
//!
//! - GPUI's inspector exposes methods that take only `self`, such as
//!   `size_full` and `items_center`.
//!   `gpui_base::styled_ext_reflection_methods` and
//!   `gpui::styled_reflection::methods` supply the names. The spec arena
//!   stores a two-byte index for each call. Macro-generated font weights have
//!   separate bindings in the same index.
//! - [`apply_param`] handles methods such as `bg` and `p` by hand because
//!   `FunctionReflection::invoke` takes only a receiver.
//!
//! [`suggest`] checks both sets for misspellings (`docs/gpui-shell.md` §13.2).
//!
//! # Availability
//!
//! GPUI and Base expose reflection with the `inspector` feature or debug
//! assertions. `shell/crates/shell` enables `gpui-base/inspector`, which
//! enables `gpui/inspector` in turn. This keeps reflection available in
//! release builds. [`tests::the_reflection_table_is_populated`] checks the
//! table.
//!
//! # Storage
//!
//! `FunctionReflection<StyleRefinement>` is `Copy`, `Send`, and `Sync`. It
//! holds a static name, a function pointer, and `PhantomData`, so a single
//! `OnceLock` can serve every thread. `SpecArena::debug_tree` can look up
//! names without a GPUI `App`.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::error::{Result as ShellResult, ShellError};
use gpui::inspector_reflection::FunctionReflection;
use gpui::{
    AbsoluteLength, DefiniteLength, FontWeight, Length, StyleRefinement, Styled, px, relative, rems,
};
use gpui_base::StyledExt as _;

use crate::value::{Bridged, arg};

/// Style methods that take arguments, in declaration order.
///
/// Reflection covers only methods that take no arguments, so each entry
/// includes the documentation for the generated declarations.
/// `crate::typings::argument_of` checks the implementation to determine the
/// accepted length type. [`param_style_name`] returns a static name from this
/// table so the spec arena can store it without allocating.
///
/// The table includes `text_bg`, `min_size`, and `max_size`. It omits:
///
/// - `shadow`, which takes a `Vec<BoxShadow>`. Scripts can use the reflected
///   `shadow_*` presets.
/// - `cursor`, `text_align`, and `text_overflow`, which take GPUI enums. Use
///   methods such as `cursor_pointer` and `text_center` instead. `font_weight`
///   takes a number and has its own binding.
/// - `scrollbar_width`, which depends on overflow settings the shell doesn't
///   expose.
const PARAM_STYLES: &[(&str, &str)] = &[
    // Size accepts `Length`, including `"auto"`.
    ("w", "Sets the width."),
    ("h", "Sets the height."),
    ("size", "Sets the width and the height together."),
    ("min_w", "Sets the minimum width."),
    ("min_h", "Sets the minimum height."),
    ("min_size", "Sets the minimum width and height together."),
    ("max_w", "Sets the maximum width."),
    ("max_h", "Sets the maximum height."),
    ("max_size", "Sets the maximum width and height together."),
    // Padding takes `DefiniteLength`.
    ("p", "Sets the padding on all four sides."),
    ("px", "Sets the padding on the left and right."),
    ("py", "Sets the padding on the top and bottom."),
    ("pt", "Sets the padding on the top."),
    ("pb", "Sets the padding on the bottom."),
    ("pl", "Sets the padding on the left."),
    ("pr", "Sets the padding on the right."),
    // Margins take `Length`.
    ("m", "Sets the margin on all four sides."),
    ("mx", "Sets the margin on the left and right."),
    ("my", "Sets the margin on the top and bottom."),
    ("mt", "Sets the margin on the top."),
    ("mb", "Sets the margin on the bottom."),
    ("ml", "Sets the margin on the left."),
    ("mr", "Sets the margin on the right."),
    // Position offsets take `Length`.
    ("inset", "Sets all four offsets of a positioned element."),
    ("top", "Sets the top offset of a positioned element."),
    ("bottom", "Sets the bottom offset of a positioned element."),
    ("left", "Sets the left offset of a positioned element."),
    ("right", "Sets the right offset of a positioned element."),
    // Flex.
    ("gap", "Sets the gap between children on both axes."),
    (
        "gap_x",
        "Sets the gap between children along the main axis.",
    ),
    (
        "gap_y",
        "Sets the gap between children along the cross axis.",
    ),
    (
        "flex_grow",
        "Sets how much of the free space this child takes.",
    ),
    (
        "flex_shrink",
        "Sets how readily this child gives space back.",
    ),
    (
        "flex_basis",
        "Sets the size this child starts from before growing or shrinking.",
    ),
    // Paint.
    ("bg", "Sets the background colour."),
    (
        "text_color",
        "Sets the text colour, which children inherit.",
    ),
    (
        "text_bg",
        "Sets the background painted behind the text itself.",
    ),
    ("text_size", "Sets the font size."),
    ("font_family", "Sets the font family."),
    (
        "font_weight",
        "Sets the font weight to a number between 100 and 900.",
    ),
    (
        "line_height",
        "Sets the line height. A bare number is a multiplier (`1.45`), not pixels; a string is a length.",
    ),
    (
        "opacity",
        "Sets the opacity of the element and everything in it, from 0 to 1.",
    ),
    // Border widths and corner radii take `AbsoluteLength`.
    (
        "border",
        "Sets the border width on all four sides. Draws nothing without a colour.",
    ),
    ("border_t", "Sets the border width on the top."),
    ("border_b", "Sets the border width on the bottom."),
    ("border_l", "Sets the border width on the left."),
    ("border_r", "Sets the border width on the right."),
    ("border_x", "Sets the border width on the left and right."),
    ("border_y", "Sets the border width on the top and bottom."),
    (
        "border_color",
        "Sets the border colour. Draws nothing without a width.",
    ),
    ("rounded", "Sets the corner radius on all four corners."),
    (
        "rounded_t",
        "Sets the corner radius on the two top corners.",
    ),
    (
        "rounded_b",
        "Sets the corner radius on the two bottom corners.",
    ),
    (
        "rounded_l",
        "Sets the corner radius on the two left corners.",
    ),
    (
        "rounded_r",
        "Sets the corner radius on the two right corners.",
    ),
    (
        "rounded_tl",
        "Sets the corner radius on the top-left corner.",
    ),
    (
        "rounded_tr",
        "Sets the corner radius on the top-right corner.",
    ),
    (
        "rounded_bl",
        "Sets the corner radius on the bottom-left corner.",
    ),
    (
        "rounded_br",
        "Sets the corner radius on the bottom-right corner.",
    ),
];

/// Base generates font-weight helpers with a macro, so reflection misses them.
/// Append these bindings to the reflected methods and use the same `u16` index
/// for both.
type NullaryFn = fn(StyleRefinement) -> StyleRefinement;

const EXTRA_NULLARY: &[(&str, NullaryFn)] = &[
    ("font_thin", |style| style.font_thin()),
    ("font_extralight", |style| style.font_extralight()),
    ("font_light", |style| style.font_light()),
    ("font_normal", |style| style.font_normal()),
    ("font_medium", |style| style.font_medium()),
    ("font_semibold", |style| style.font_semibold()),
    ("font_bold", |style| style.font_bold()),
    ("font_extrabold", |style| style.font_extrabold()),
    ("font_black", |style| style.font_black()),
];

struct StyleTable {
    /// Indexed by the `u16` stored in `SpecOp::NullaryStyle`.
    nullary: Vec<FunctionReflection<StyleRefinement>>,
    by_name: HashMap<&'static str, u16>,
}

fn table() -> &'static StyleTable {
    static TABLE: OnceLock<StyleTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let nullary: Vec<_> = [
            gpui_base::styled_ext_reflection_methods::<StyleRefinement>(),
            gpui::styled_reflection::methods::<StyleRefinement>(),
        ]
        .into_iter()
        .flatten()
        .collect();

        // Both traits can supply the same method name. Keep the first entry in
        // the index.
        let mut by_name = HashMap::with_capacity(nullary.len() + EXTRA_NULLARY.len());
        for (index, method) in nullary.iter().enumerate() {
            by_name.entry(method.name).or_insert(index as u16);
        }
        for (offset, (name, _)) in EXTRA_NULLARY.iter().enumerate() {
            by_name
                .entry(*name)
                .or_insert((nullary.len() + offset) as u16);
        }

        StyleTable { nullary, by_name }
    })
}

/// Builds the reflection table before the first script call. Repeated calls to
/// [`init`] are harmless. Accessors also initialize the table on demand.
pub fn init() {
    let _ = table();
}

/// The dispatcher looks up no-argument methods first. A match takes just two
/// bytes in the spec arena.
pub fn nullary_index(name: &str) -> Option<u16> {
    table().by_name.get(name).copied()
}

/// Returns no-argument methods and their indices in name order. Each method on
/// the script prototype captures its index so `items_center()` can pass two
/// integers instead of sending a method name for another lookup.
pub fn nullary_styles() -> Vec<(&'static str, u16)> {
    let mut named: Vec<_> = table()
        .by_name
        .iter()
        .map(|(name, index)| (*name, *index))
        .collect();
    named.sort_unstable();
    named
}

/// Every style name that takes an argument, in the order [`param_style_at`]
/// addresses them.
pub fn param_styles() -> impl Iterator<Item = &'static str> {
    PARAM_STYLES.iter().map(|(name, _)| *name)
}

/// The interned name at a position previously handed to the prelude by
/// [`param_styles`].
pub fn param_style_at(index: usize) -> Option<&'static str> {
    PARAM_STYLES.get(index).map(|(name, _)| *name)
}

/// Returns the name for a [`nullary_index`] result. A stale index yields
/// `<unknown style>` so debug dumps stay printable.
pub fn nullary_name(index: u16) -> &'static str {
    let table = table();
    if let Some(method) = table.nullary.get(index as usize) {
        return method.name;
    }
    EXTRA_NULLARY
        .get(index as usize - table.nullary.len())
        .map(|(name, _)| *name)
        .unwrap_or("<unknown style>")
}

/// Returns documentation for the declarations in [`crate::typings`]. Methods
/// with arguments and the extra font weights have local descriptions. Other
/// methods use GPUI's reflection data when available.
pub fn documentation(name: &str) -> Option<&'static str> {
    if let Some((_, description)) = PARAM_STYLES
        .iter()
        .find(|(candidate, _)| *candidate == name)
    {
        return Some(description);
    }
    if let Some((_, description)) = EXTRA_NULLARY_DOCS
        .iter()
        .find(|(candidate, _)| *candidate == name)
    {
        return Some(description);
    }

    let table = table();
    let index = *table.by_name.get(name)? as usize;
    table.nullary.get(index)?.documentation
}

/// Descriptions for the font weights missing from reflection.
const EXTRA_NULLARY_DOCS: &[(&str, &str)] = &[
    ("font_thin", "Sets the font weight to thin (100)."),
    (
        "font_extralight",
        "Sets the font weight to extra light (200).",
    ),
    ("font_light", "Sets the font weight to light (300)."),
    ("font_normal", "Sets the font weight to normal (400)."),
    ("font_medium", "Sets the font weight to medium (500)."),
    ("font_semibold", "Sets the font weight to semibold (600)."),
    ("font_bold", "Sets the font weight to bold (700)."),
    (
        "font_extrabold",
        "Sets the font weight to extra bold (800).",
    ),
    ("font_black", "Sets the font weight to black (900)."),
];

/// Applies a no-argument style. Like [`nullary_name`], this tolerates stale
/// indices. An out-of-range index leaves the style unchanged.
pub fn apply_nullary(index: u16, refinement: StyleRefinement) -> StyleRefinement {
    let table = table();
    if let Some(method) = table.nullary.get(index as usize) {
        return method.invoke(refinement);
    }
    match EXTRA_NULLARY.get(index as usize - table.nullary.len()) {
        Some((_, apply)) => apply(refinement),
        None => refinement,
    }
}

/// Returns the static name for a method that takes arguments. The spec arena
/// can store the name by reference without allocating.
pub fn param_style_name(name: &str) -> Option<&'static str> {
    PARAM_STYLES
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(name, _)| *name)
}

/// Applies a style method that takes arguments. [`Bridged`] handles numeric
/// and color conversions. The length parser also accepts `"auto"`, `"50%"`,
/// `"12px"`, and `"1rem"` where the method's signature allows them.
pub fn apply_param(
    name: &str,
    args: &[Bridged],
    refinement: StyleRefinement,
) -> ShellResult<StyleRefinement> {
    /// Reads argument 0 as a `Length` (`"auto"` allowed).
    macro_rules! length {
        () => {
            length(&arg(args, 0, name)?, name)?
        };
    }
    /// Reads argument 0 as a `DefiniteLength` (`"auto"` rejected).
    macro_rules! definite {
        () => {
            definite_length(&arg(args, 0, name)?, name)?
        };
    }
    /// Reads argument 0 as an `AbsoluteLength` (percentages rejected).
    macro_rules! absolute {
        () => {
            absolute_length(&arg(args, 0, name)?, name)?
        };
    }
    /// Reads argument 0 as a hex color, including values from
    /// `cx.theme().colors`.
    macro_rules! color {
        () => {
            arg(args, 0, name)?.as_color()?
        };
    }
    /// Reads argument 0 as a bare number.
    macro_rules! number {
        () => {
            arg(args, 0, name)?.as_f32()?
        };
    }

    Ok(match name {
        "w" => refinement.w(length!()),
        "h" => refinement.h(length!()),
        "size" => refinement.size(length!()),
        "min_w" => refinement.min_w(length!()),
        "min_h" => refinement.min_h(length!()),
        "min_size" => refinement.min_size(length!()),
        "max_w" => refinement.max_w(length!()),
        "max_h" => refinement.max_h(length!()),
        "max_size" => refinement.max_size(length!()),

        "p" => refinement.p(definite!()),
        "px" => refinement.px(definite!()),
        "py" => refinement.py(definite!()),
        "pt" => refinement.pt(definite!()),
        "pb" => refinement.pb(definite!()),
        "pl" => refinement.pl(definite!()),
        "pr" => refinement.pr(definite!()),

        "m" => refinement.m(length!()),
        "mx" => refinement.mx(length!()),
        "my" => refinement.my(length!()),
        "mt" => refinement.mt(length!()),
        "mb" => refinement.mb(length!()),
        "ml" => refinement.ml(length!()),
        "mr" => refinement.mr(length!()),

        "inset" => refinement.inset(length!()),
        "top" => refinement.top(length!()),
        "bottom" => refinement.bottom(length!()),
        "left" => refinement.left(length!()),
        "right" => refinement.right(length!()),

        "gap" => refinement.gap(definite!()),
        "gap_x" => refinement.gap_x(definite!()),
        "gap_y" => refinement.gap_y(definite!()),
        "flex_grow" => refinement.flex_grow(number!()),
        "flex_shrink" => refinement.flex_shrink(number!()),
        "flex_basis" => refinement.flex_basis(length!()),

        "bg" => refinement.bg(color!()),
        "text_color" => refinement.text_color(color!()),
        "text_bg" => refinement.text_bg(color!()),
        "text_size" => refinement.text_size(absolute!()),
        "font_family" => refinement.font_family(arg(args, 0, name)?.as_str()?.to_owned()),
        "font_weight" => refinement.font_weight(font_weight(number!(), name)?),
        // `line_height(1.45)` means 1.45 times the font size, not 1.45 pixels.
        // Strings such as `"18px"` and `"120%"` use the usual length syntax.
        "line_height" => refinement.line_height(line_height(&arg(args, 0, name)?, name)?),
        "opacity" => refinement.opacity(number!()),

        "border" => refinement.border(absolute!()),
        "border_t" => refinement.border_t(absolute!()),
        "border_b" => refinement.border_b(absolute!()),
        "border_l" => refinement.border_l(absolute!()),
        "border_r" => refinement.border_r(absolute!()),
        "border_x" => refinement.border_x(absolute!()),
        "border_y" => refinement.border_y(absolute!()),
        "border_color" => refinement.border_color(color!()),

        "rounded" => refinement.rounded(absolute!()),
        "rounded_t" => refinement.rounded_t(absolute!()),
        "rounded_b" => refinement.rounded_b(absolute!()),
        "rounded_l" => refinement.rounded_l(absolute!()),
        "rounded_r" => refinement.rounded_r(absolute!()),
        "rounded_tl" => refinement.rounded_tl(absolute!()),
        "rounded_tr" => refinement.rounded_tr(absolute!()),
        "rounded_bl" => refinement.rounded_bl(absolute!()),
        "rounded_br" => refinement.rounded_br(absolute!()),

        other => {
            return Err(ShellError::runtime(unknown_message(other)));
        }
    })
}

/// Suggests the nearest known style name within two edits or a third of the
/// input's character count, whichever is greater.
pub fn suggest(name: &str) -> Option<&'static str> {
    let budget = 2.max(name.chars().count() / 3);
    let mut best: Option<(usize, &'static str)> = None;
    for candidate in known_names() {
        let distance = edit_distance(name, candidate);
        if distance > budget {
            continue;
        }
        if best.is_none_or(|(best_distance, _)| distance < best_distance) {
            best = Some((distance, candidate));
        }
    }
    best.map(|(_, candidate)| candidate)
}

/// Returns both sets of style names in sorted order so diagnostics stay
/// consistent across runs.
pub fn known_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = table()
        .nullary
        .iter()
        .map(|method| method.name)
        .chain(EXTRA_NULLARY.iter().map(|(name, _)| *name))
        .chain(PARAM_STYLES.iter().map(|(name, _)| *name))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn unknown_message(name: &str) -> String {
    match suggest(name) {
        Some(candidate) => format!("unknown style method `{name}` (did you mean: {candidate}?)"),
        None => format!("unknown style method `{name}`"),
    }
}

/// Parse a length before checking which forms the method accepts. `Length`
/// includes `DefiniteLength`, which includes `AbsoluteLength`. Keeping the
/// original form lets an error name the one the method rejected.
enum LengthLiteral {
    Absolute(AbsoluteLength),
    /// A percentage, stored as the fraction GPUI wants.
    Fraction(f32),
    Auto,
}

/// A bare number means pixels, as in [`Bridged::as_pixels`]. Strings specify
/// units, as in `"50%"` and `"1rem"`.
fn parse_length(value: &Bridged, method: &str) -> ShellResult<LengthLiteral> {
    if let Bridged::Str(text) = value {
        let text = text.trim();
        if text == "auto" {
            return Ok(LengthLiteral::Auto);
        }
        if let Some(number) = text.strip_suffix('%') {
            return parse_number(number, text, method)
                .map(|value| LengthLiteral::Fraction(value / 100.));
        }
        if let Some(number) = text.strip_suffix("rem") {
            return parse_number(number, text, method)
                .map(|value| LengthLiteral::Absolute(rems(value).into()));
        }
        if let Some(number) = text.strip_suffix("px") {
            return parse_number(number, text, method)
                .map(|value| LengthLiteral::Absolute(px(value).into()));
        }
        return Err(ShellError::runtime(format!(
            "`{method}` expects a length: a number of pixels, or a string like \
             \"50%\", \"12px\", \"1rem\" or \"auto\"; got \"{text}\""
        )));
    }

    Ok(LengthLiteral::Absolute(value.as_pixels()?.into()))
}

fn parse_number(number: &str, text: &str, method: &str) -> ShellResult<f32> {
    number.trim().parse::<f32>().map_err(|_| {
        ShellError::runtime(format!(
            "`{method}` could not read a number in the length \"{text}\""
        ))
    })
}

fn length(value: &Bridged, method: &str) -> ShellResult<Length> {
    Ok(match parse_length(value, method)? {
        LengthLiteral::Absolute(absolute) => Length::Definite(absolute.into()),
        LengthLiteral::Fraction(fraction) => Length::Definite(relative(fraction)),
        LengthLiteral::Auto => Length::Auto,
    })
}

/// A bare number is a multiplier. Other values must be definite lengths.
fn line_height(value: &Bridged, method: &str) -> ShellResult<DefiniteLength> {
    match value {
        Bridged::Number(multiplier) => Ok(relative(*multiplier as f32)),
        other => definite_length(other, method),
    }
}

fn font_weight(value: f32, method: &str) -> ShellResult<FontWeight> {
    if value.is_finite() && (100. ..=900.).contains(&value) {
        Ok(FontWeight(value))
    } else {
        Err(ShellError::runtime(format!(
            "`{method}` expects a finite number between 100 and 900; got {value}"
        )))
    }
}

fn definite_length(value: &Bridged, method: &str) -> ShellResult<DefiniteLength> {
    match parse_length(value, method)? {
        LengthLiteral::Absolute(absolute) => Ok(absolute.into()),
        LengthLiteral::Fraction(fraction) => Ok(relative(fraction)),
        LengthLiteral::Auto => Err(ShellError::runtime(format!(
            "`{method}` cannot be \"auto\"; it expects a definite length such as 12 or \"50%\""
        ))),
    }
}

fn absolute_length(value: &Bridged, method: &str) -> ShellResult<AbsoluteLength> {
    match parse_length(value, method)? {
        LengthLiteral::Absolute(absolute) => Ok(absolute),
        LengthLiteral::Fraction(_) | LengthLiteral::Auto => Err(ShellError::runtime(format!(
            "`{method}` expects an absolute length such as 8 or \"0.5rem\"; \
             percentages and \"auto\" are not allowed here"
        ))),
    }
}

/// Computes the Levenshtein distance in `char`s. Only the current and previous
/// rows of the distance matrix need storage.
fn edit_distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];

    for (i, left_char) in left.chars().enumerate() {
        current[0] = i + 1;
        for (j, right_char) in right.iter().enumerate() {
            let substitution = previous[j] + usize::from(left_char != *right_char);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }

    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Fill, Hsla};

    #[test]
    fn the_reflection_table_is_populated() {
        // Run this test with `--release` in CI. Without `gpui-base/inspector`,
        // release builds lose the reflected methods that take no arguments.
        assert!(
            table().nullary.len() > 100,
            "expected hundreds of reflected style methods, got {}",
            table().nullary.len()
        );
    }

    #[test]
    fn a_nullary_name_round_trips_through_its_index() {
        let index = nullary_index("items_center").expect("items_center is a reflected style");
        assert_eq!(nullary_name(index), "items_center");

        let styled = apply_nullary(index, StyleRefinement::default());
        assert_eq!(styled.align_items, Some(gpui::AlignItems::Center));
    }

    #[test]
    fn an_out_of_range_index_is_printable_and_inert() {
        let index = u16::MAX;
        assert_eq!(nullary_name(index), "<unknown style>");
        assert_eq!(
            apply_nullary(index, StyleRefinement::default()),
            StyleRefinement::default()
        );
    }

    #[test]
    fn bg_sets_a_background() {
        let styled = apply_param(
            "bg",
            &[Bridged::Str("#ff0000".into())],
            StyleRefinement::default(),
        )
        .unwrap();

        let expected: Fill = Hsla::from(gpui::rgba(0xff0000ff)).into();
        assert_eq!(styled.background, Some(expected));
    }

    #[test]
    fn font_weight_sets_gpui_font_weight_and_rejects_out_of_range_values() {
        let styled = apply_param(
            "font_weight",
            &[Bridged::Number(600.)],
            StyleRefinement::default(),
        )
        .unwrap();
        let expected = StyleRefinement::default().font_weight(gpui::FontWeight(600.));
        assert_eq!(styled, expected);

        for weight in [99., 901.] {
            let error = apply_param(
                "font_weight",
                &[Bridged::Number(weight)],
                StyleRefinement::default(),
            )
            .unwrap_err()
            .to_string();
            assert!(error.contains("between 100 and 900"), "{error}");
        }
    }

    #[test]
    fn a_bare_number_is_pixels_and_a_percent_string_is_relative() {
        let padded = apply_param("p", &[Bridged::Number(12.)], StyleRefinement::default()).unwrap();
        assert_eq!(padded.padding.top, Some(px(12.).into()));

        let wide = apply_param(
            "w",
            &[Bridged::Str("50%".into())],
            StyleRefinement::default(),
        )
        .unwrap();
        assert_eq!(wide.size.width, Some(Length::Definite(relative(0.5))));

        let auto = apply_param(
            "w",
            &[Bridged::Str("auto".into())],
            StyleRefinement::default(),
        )
        .unwrap();
        assert_eq!(auto.size.width, Some(Length::Auto));
    }

    #[test]
    fn a_wrongly_typed_argument_names_the_expected_type() {
        let error = apply_param("bg", &[Bridged::Number(1.)], StyleRefinement::default())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("expected a string"),
            "error should name the expected type, got: {error}"
        );

        let error = apply_param(
            "p",
            &[Bridged::Str("auto".into())],
            StyleRefinement::default(),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("definite length"),
            "error should explain why `auto` is rejected, got: {error}"
        );
    }

    #[test]
    fn a_missing_argument_names_the_method() {
        let error = apply_param("p", &[], StyleRefinement::default())
            .unwrap_err()
            .to_string();
        assert!(error.contains("`p` expects at least 1 argument"), "{error}");
    }

    #[test]
    fn a_close_typo_gets_a_suggestion() {
        assert_eq!(suggest("items_centre"), Some("items_center"));
        assert_eq!(suggest("text_colour"), Some("text_color"));
        assert_eq!(suggest("rounde"), Some("rounded"));
    }

    #[test]
    fn a_name_with_nothing_close_gets_no_suggestion() {
        assert_eq!(suggest("on_click"), None);
        assert_eq!(suggest("completely_unrelated_name"), None);
    }

    #[test]
    fn every_parametric_name_is_bound_and_disjoint_from_reflection() {
        for (name, _) in PARAM_STYLES {
            assert_eq!(param_style_name(name), Some(*name));
            assert!(
                nullary_index(name).is_none(),
                "`{name}` is both reflected and hand-bound; the dispatcher would have to \
                 pick one arbitrarily"
            );
            // A bound name must not fall through to the unknown-method arm.
            let error = apply_param(name, &[], StyleRefinement::default())
                .expect_err("a style method needs at least one argument")
                .to_string();
            assert!(!error.contains("unknown style method"), "`{name}`: {error}");
        }
    }

    #[test]
    fn known_names_covers_both_halves() {
        let names = known_names();
        assert!(names.contains(&"items_center"));
        assert!(names.contains(&"bg"));
        assert!(names.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn edit_distance_counts_single_edits() {
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("abc", "abc"), 0);
        assert_eq!(edit_distance("items_centre", "items_center"), 2);
    }
}
