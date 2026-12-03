//! Alignment and spacing by ink.
//!
//! A line of text reserves room above its capitals and below its baseline, and an icon's view
//! box leaves margins around its drawing. Aligning and padding those boxes puts the visible
//! shapes off centre and makes equal gaps look unequal. The helpers here make an element's
//! layout box its ink box, the way CSS's `text-box-trim` with `text-box-edge: cap alphabetic`
//! does for text.
//!
//! The element keeps painting and taking clicks over its whole box, while flex layout, gaps and
//! its parent's padding see only its ink. In a row of trimmed children, `items_center` aligns
//! ink centres and `items_end` aligns ink bottoms, which for text is its baseline. [`between`]
//! centres an element between the inks of two others.
//!
//! | Element | Ink box | How |
//! | ------- | ------- | --- |
//! | Text ([`ink_text`], [`text_ink_insets`]) | Cap top of the first line to baseline of the last, across its full advance | Negative margins |
//! | SVG icon ([`svg_ink`]) | The edges of its drawing as painted at its size | [`ink_box`] |
//!
//! Boxes and baselines land on whole device pixels. Every ink box is an even number of device
//! pixels tall, so its centre lands on a pixel boundary wherever layout centres it, and its ink
//! is centred in it to within half a device pixel. Text can't come closer, since its baseline
//! sits on a whole pixel and its cap height rarely spans a whole number of them. At 1×, two
//! texts of different sizes in one row can sit up to about 0.9 px apart, though each is within
//! half a pixel of the icons and boxes beside it. At 2× they all agree within half a pixel.
//! Within one component, text sizes whose cap heights come near an even number of pixels line
//! up best.
//!
//! Text with no glyph in its own font, such as a label in Chinese or a lone emoji, takes the cap
//! height of the font its first glyph falls back to, which may sit a pixel or so off its ink.
//! Horizontal side bearings aren't trimmed.
//!
//! Give an element trimmed with negative margins a flex shrink factor of 1 or more, as text has
//! by default. A flex container sized by its content collapses around a child that doesn't
//! shrink and has negative margins along the container's axis. [`ink_box`] has no such margins,
//! for elements whose size is known.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash as _, Hasher as _},
};

use gpui::{
    AbsoluteLength, App, Bounds, DefiniteLength, DevicePixels, Div, Edges, FontId, Global,
    IntoElement, Length, ParentElement as _, Pixels, Refineable as _, RenderOnce,
    SMOOTH_SVG_SCALE_FACTOR, SUBPIXEL_VARIANTS_Y, SharedString, Size, StyleRefinement, Styled,
    SvgSize, TextStyle, Window, div, point, px, size,
};

use crate::StyledExt as _;

/// The vertical metrics of a line of text, laid out the way GPUI lays out a text element.
///
/// Distances are in logical pixels. `ascent` and `descent` run from the baseline, and
/// [`Self::baseline`] places the baseline in the line box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextMetrics {
    /// The font size.
    pub font_size: Pixels,
    /// The height of each line, rounded to device pixels as GPUI rounds it.
    pub line_height: Pixels,
    /// The line's ascent, the largest of its fonts' ascents.
    pub ascent: Pixels,
    /// The line's descent, the largest of its fonts' descents.
    pub descent: Pixels,
    /// The height of a capital letter.
    pub cap_height: Pixels,
    /// The height of a lowercase x.
    pub x_height: Pixels,
}

impl TextMetrics {
    /// The metrics of `style`'s own font.
    pub fn of(style: &TextStyle, window: &Window) -> Self {
        let (font_size, line_height) = sizes(style, window);
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&style.font());
        Self {
            font_size,
            line_height,
            // Platforms differ in the sign they give the descent.
            ascent: text_system.ascent(font_id, font_size).abs(),
            descent: text_system.descent(font_id, font_size).abs(),
            cap_height: text_system.cap_height(font_id, font_size),
            x_height: text_system.x_height(font_id, font_size),
        }
    }

    /// The metrics of `line` in `style`, shaped as GPUI shapes it, so that the ascent and descent
    /// include any fallback fonts. The cap and x heights are those of `style`'s font, unless no
    /// visible glyph of the line comes from it. Then they are those of the font of its first
    /// visible glyph.
    ///
    /// `line` is one line of text, without a line break.
    pub fn of_line(line: &str, style: &TextStyle, window: &Window) -> Self {
        let (font_size, line_height) = sizes(style, window);
        let text_system = window.text_system();
        let own_font = text_system.resolve_font(&style.font());
        let layout = text_system.layout_line(line, font_size, &[style.to_run(line.len())], None);
        let cap_font = cap_font(line, own_font, &layout.runs);
        if layout.runs.is_empty() {
            return Self::of(style, window);
        }
        Self {
            font_size,
            line_height,
            ascent: layout.ascent,
            descent: layout.descent,
            cap_height: text_system.cap_height(cap_font, font_size),
            x_height: text_system.x_height(cap_font, font_size),
        }
    }

    /// The distance from the top of the line box to the baseline.
    pub fn baseline(&self) -> Pixels {
        (self.line_height - self.ascent - self.descent) / 2. + self.ascent
    }

    /// The distance from the top of the line box to the top of a capital letter.
    pub fn cap_top(&self) -> Pixels {
        self.baseline() - self.cap_height
    }

    /// The distance from the top of the line box to the top of a lowercase x.
    pub fn x_top(&self) -> Pixels {
        self.baseline() - self.x_height
    }

    /// The baseline in device pixels from the top of a line box that starts on a device pixel,
    /// where GPUI paints the glyphs.
    fn painted_baseline(&self, scale_factor: f32) -> f32 {
        let variants = SUBPIXEL_VARIANTS_Y as f32;
        round_half_down(self.baseline().as_f32() * scale_factor * variants) / variants
    }
}

/// The font size of `style` and its line height, rounded as a text element rounds it.
fn sizes(style: &TextStyle, window: &Window) -> (Pixels, Pixels) {
    let rem_size = window.rem_size();
    let font_size = style.font_size.to_pixels(rem_size);
    let line_height = window.pixel_snap(style.line_height.to_pixels(font_size.into(), rem_size));
    (font_size, line_height)
}

/// The font whose cap height stands for `line`: `own_font` when a visible glyph comes from it,
/// otherwise the font of the first visible glyph.
fn cap_font(line: &str, own_font: FontId, runs: &[gpui::ShapedRun]) -> FontId {
    let visible = |glyph: &gpui::ShapedGlyph| {
        line.get(glyph.index..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|ch| !ch.is_whitespace())
    };
    let mut fallback = None;
    for run in runs {
        if run.glyphs.iter().any(visible) {
            if run.font_id == own_font {
                return own_font;
            }
            fallback.get_or_insert(run.font_id);
        }
    }
    fallback.unwrap_or(own_font)
}

/// Rounds an offset from an element's origin to the nearest integer the way GPUI rounds the
/// position it lands on. GPUI rounds halves toward zero, which in a window, where positions are
/// positive, means up and to the left, so halves round down here whatever the offset's sign.
fn round_half_down(value: f32) -> f32 {
    (value - 0.5).ceil()
}

/// How far the ink of `text` in `style` sits inside its text element's box: from the top to the
/// cap top of its first line, and from the baseline of its last line to the bottom. The sides
/// are zero.
///
/// The insets are whole device pixels. The baseline falls exactly on the bottom of the trimmed
/// box, and the box is the cap height rounded to an even number of device pixels, for the reason
/// [`snap_ink_insets`] gives.
pub fn text_ink_insets(text: &str, style: &TextStyle, window: &Window) -> Edges<Pixels> {
    let scale_factor = window.scale_factor();
    let first_line = text.split('\n').next().unwrap_or_default();
    let last_line = text.rsplit('\n').next().unwrap_or_default();
    let first = TextMetrics::of_line(first_line, style, window);
    let last = if last_line.len() == text.len() {
        first
    } else {
        TextMetrics::of_line(last_line, style, window)
    };

    let cap_height = round_to_even(first.cap_height.as_f32() * scale_factor);
    let top = first.painted_baseline(scale_factor) - cap_height;
    let line_height = (last.line_height.as_f32() * scale_factor).round();
    let bottom = line_height - last.painted_baseline(scale_factor);
    Edges {
        top: px(top / scale_factor),
        bottom: px(bottom / scale_factor),
        left: Pixels::ZERO,
        right: Pixels::ZERO,
    }
}

/// The even number nearest `value`, halfway values rounding up.
fn round_to_even(value: f32) -> f32 {
    2. * (value / 2.).round()
}

/// Rounds the `insets` of an element of `size` to whole device pixels.
///
/// Layout puts every box on whole device pixels, so a box an even number of device pixels tall
/// always has its centre on a pixel boundary, wherever it is centred, and one an odd number tall
/// has its centre halfway across a pixel. Keeping every ink box an even number of pixels tall
/// keeps their centres on the same boundaries, beside markers, pills and other even boxes. So the
/// bottom inset rounds to the nearest pixel, keeping ink on a baseline to within half a pixel,
/// and the top one takes what the even height and centring need, keeping the ink centred to
/// within half a pixel. The side insets round to the nearest pixel, keeping gaps and edges
/// within half a pixel of the ink.
pub fn snap_ink_insets(
    insets: Edges<Pixels>,
    size: Size<Pixels>,
    scale_factor: f32,
) -> Edges<Pixels> {
    let device = |length: Pixels| length.as_f32() * scale_factor;
    let logical = |length: f32| px(length / scale_factor);
    let (bottom, top) = snap_span(
        device(insets.bottom),
        device(insets.top),
        device(size.height).round(),
    );
    Edges {
        top: logical(top),
        right: logical(device(insets.right).round()),
        bottom: logical(bottom),
        left: logical(device(insets.left).round()),
    }
}

/// Rounds the insets at the two ends of a span `length` device pixels long: `exact` to the
/// nearest pixel, and `other` to keep the span between them even and its ink as near its centre
/// as that allows, which is within half a pixel.
fn snap_span(exact: f32, other: f32, length: f32) -> (f32, f32) {
    let exact_snapped = exact.round();
    // The other inset with the same rounding error keeps the ink centred.
    let centred = other - (exact - exact_snapped);
    let parity = (length - exact_snapped).rem_euclid(2.);
    let other_snapped = 2. * ((centred - parity) / 2.).round() + parity;
    (exact_snapped, other_snapped)
}

/// Makes an element's layout box the ink box inside it.
pub trait InkStyled: Styled + Sized {
    /// Pulls each edge of the layout box in by `insets`, the distance from that edge to the
    /// element's ink, with negative margins. Give the insets in whole device pixels, as
    /// [`text_ink_insets`] and [`snap_ink_insets`] do, or layout rounds each one on its own. A
    /// margin set before in pixels or rems is kept and the inset taken from it. An auto or
    /// fractional margin stays as it is. See the [module](self) on flex shrink.
    fn ink_insets(mut self, insets: Edges<Pixels>, window: &Window) -> Self {
        trim_margins(self.style(), insets, window.rem_size());
        self
    }
}

impl<T: Styled> InkStyled for T {}

/// Lays out `element`, drawn at `size`, by the ink `insets` inside it: a box the size of the
/// ink, with the element over it at its full size, so that it paints and takes clicks over its
/// full size. The insets are rounded by [`snap_ink_insets`].
pub fn ink_box(
    element: impl IntoElement,
    size: Size<Pixels>,
    insets: Edges<Pixels>,
    window: &Window,
) -> Div {
    let insets = snap_ink_insets(insets, size, window.scale_factor());
    div()
        .flex_none()
        .w((size.width - insets.left - insets.right).max(Pixels::ZERO))
        .h((size.height - insets.top - insets.bottom).max(Pixels::ZERO))
        .child(
            div()
                .absolute()
                .left(-insets.left)
                .top(-insets.top)
                .w(size.width)
                .h(size.height)
                .child(element),
        )
}

fn trim_margins(style: &mut StyleRefinement, insets: Edges<Pixels>, rem_size: Pixels) {
    let margin = &mut style.margin;
    for (edge, inset) in [
        (&mut margin.top, insets.top),
        (&mut margin.right, insets.right),
        (&mut margin.bottom, insets.bottom),
        (&mut margin.left, insets.left),
    ] {
        let set = match *edge {
            None => Pixels::ZERO,
            Some(Length::Definite(DefiniteLength::Absolute(length))) => length.to_pixels(rem_size),
            Some(_) => continue,
        };
        if set == Pixels::ZERO && inset == Pixels::ZERO {
            continue;
        }
        *edge = Some(Length::Definite(DefiniteLength::Absolute(
            AbsoluteLength::Pixels(set - inset),
        )));
    }
}

/// Text whose layout box is its ink box, from the cap top of its first line to the baseline of
/// its last. Style it as a `div`, whose text styles it uses to measure.
#[derive(IntoElement)]
pub struct InkText {
    style: StyleRefinement,
    text: SharedString,
}

/// Text whose layout box is its ink box. See [`InkText`].
pub fn ink_text(text: impl Into<SharedString>) -> InkText {
    InkText {
        style: StyleRefinement::default(),
        text: text.into(),
    }
}

impl Styled for InkText {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for InkText {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let insets = text_ink_insets(&self.text, &text_style(&self.style, window), window);
        div()
            .refine_style(&self.style)
            .ink_insets(insets, window)
            .child(self.text)
    }
}

/// The text style an element with `style` lays its text out in.
pub fn text_style(style: &StyleRefinement, window: &Window) -> TextStyle {
    let mut text_style = window.text_style();
    text_style.refine(&style.text);
    text_style
}

/// The SVGs measured so far, by source and device size, with the ink's insets in device pixels.
/// `None` stands for an SVG that doesn't parse or draws nothing.
#[derive(Default)]
struct SvgInkCache(HashMap<(SvgKey, i32, i32), Option<Edges<f32>>>);

#[derive(Clone, PartialEq, Eq, Hash)]
enum SvgKey {
    Path(SharedString),
    Data(u64),
}

impl Global for SvgInkCache {}

/// How far the drawing of the SVG at the asset `path` sits inside an element of `size`, or
/// `None` when it doesn't load or draws nothing.
///
/// The ink is measured on the SVG as GPUI paints it, drawn at twice the element's device size,
/// scaled down, fitted to its width and centred. Each edge falls where a straight edge of the
/// same coverage would, so a round end counts as far as it darkens its pixels. Each SVG is
/// measured once per device size and kept for the life of the app. An asset that doesn't load
/// yet is tried again next time.
pub fn svg_ink(
    path: &SharedString,
    size: Size<Pixels>,
    window: &Window,
    cx: &mut App,
) -> Option<Edges<Pixels>> {
    cached_svg_ink(SvgKey::Path(path.clone()), size, window, cx, |cx| match cx
        .asset_source()
        .load(path)
    {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!("Couldn't load {path} to measure its ink: {error}");
            None
        }
    })
}

/// How far the drawing of an SVG given as `data` sits inside an element of `size`, or `None`
/// when it doesn't parse or draws nothing. See [`svg_ink`].
pub fn svg_data_ink(
    data: &[u8],
    size: Size<Pixels>,
    window: &Window,
    cx: &mut App,
) -> Option<Edges<Pixels>> {
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    cached_svg_ink(SvgKey::Data(hasher.finish()), size, window, cx, |_| {
        Some(std::borrow::Cow::Owned(data.to_vec()))
    })
}

fn cached_svg_ink(
    key: SvgKey,
    size: Size<Pixels>,
    window: &Window,
    cx: &mut App,
    load: impl FnOnce(&App) -> Option<std::borrow::Cow<'static, [u8]>>,
) -> Option<Edges<Pixels>> {
    let scale_factor = window.scale_factor();
    let device = |length: Pixels| (length.as_f32() * scale_factor).round() as i32;
    let (width, height) = (device(size.width), device(size.height));
    if width <= 0 || height <= 0 {
        return None;
    }
    let cache_key = (key, width, height);
    let insets = match cx.default_global::<SvgInkCache>().0.get(&cache_key) {
        Some(insets) => *insets,
        None => {
            let data = load(cx)?;
            let insets = measure_svg(&data, width, height, cx);
            cx.default_global::<SvgInkCache>()
                .0
                .insert(cache_key, insets);
            insets
        }
    };
    insets.map(|insets| insets.map(|inset| px(*inset / scale_factor)))
}

/// The insets, in device pixels, of the ink of `data` drawn into an element `width` by `height`
/// device pixels, the way `Window::paint_svg` draws it.
fn measure_svg(data: &[u8], width: i32, height: i32, cx: &App) -> Option<Edges<f32>> {
    let renderer = cx.svg_renderer();
    let svg = renderer.parse_svg(data).ok()?;
    let smooth = SMOOTH_SVG_SCALE_FACTOR;
    let tile = size(
        DevicePixels((width as f32 * smooth).ceil() as i32),
        DevicePixels((height as f32 * smooth).ceil() as i32),
    );
    let image = renderer.render_parsed(&svg, SvgSize::Size(tile)).ok()?;
    let tile = image.size(0);
    let (tile_width, tile_height) = (i32::from(tile.width), i32::from(tile.height));

    // `paint_svg` centres the drawing at its size over `smooth`, rounds its origin to a pixel,
    // rounds its size up, and the GPU samples the drawing into that.
    let origin =
        |element: i32, tile: i32| round_half_down((element as f32 - tile as f32 / smooth) / 2.);
    let sprite = |tile: i32| (tile as f32 / smooth).ceil() as usize;
    let (left, top) = (origin(width, tile_width), origin(height, tile_height));
    let coverage = sample_alpha(
        image.as_bytes(0)?,
        (tile_width as usize, tile_height as usize),
        (sprite(tile_width), sprite(tile_height)),
    );
    let ink = coverage_bounds(&coverage)?;
    Some(Edges {
        top: top + ink.top(),
        right: width as f32 - (left + ink.right()),
        bottom: height as f32 - (top + ink.bottom()),
        left: left + ink.left(),
    })
}

/// The alpha of a BGRA image `tile` pixels across, sampled into `sprite` pixels the way the GPU
/// samples a texture drawn smaller, between the four nearest pixels. From 0 to 1, row by row.
fn sample_alpha(
    bgra: &[u8],
    (tile_width, tile_height): (usize, usize),
    (sprite_width, sprite_height): (usize, usize),
) -> Vec<Vec<f32>> {
    let alpha = |x: isize, y: isize| {
        if (0..tile_width as isize).contains(&x) && (0..tile_height as isize).contains(&y) {
            bgra[(y as usize * tile_width + x as usize) * 4 + 3] as f32 / 255.
        } else {
            0.
        }
    };
    // The texel coordinate the centre of sprite pixel `index` samples.
    let source = |index: usize, tile: usize, sprite: usize| {
        (index as f32 + 0.5) * tile as f32 / sprite as f32 - 0.5
    };
    (0..sprite_height)
        .map(|row| {
            let y = source(row, tile_height, sprite_height);
            let (y0, fy) = (y.floor(), y - y.floor());
            (0..sprite_width)
                .map(|column| {
                    let x = source(column, tile_width, sprite_width);
                    let (x0, fx) = (x.floor(), x - x.floor());
                    let (x0, y0) = (x0 as isize, y0 as isize);
                    let top = alpha(x0, y0) * (1. - fx) + alpha(x0 + 1, y0) * fx;
                    let bottom = alpha(x0, y0 + 1) * (1. - fx) + alpha(x0 + 1, y0 + 1) * fx;
                    top * (1. - fy) + bottom * fy
                })
                .collect()
        })
        .collect()
}

/// The bounds of the ink in a coverage image, in pixels, with sub-pixel edges. `None` when
/// nothing is covered.
fn coverage_bounds(coverage: &[Vec<f32>]) -> Option<Bounds<f32>> {
    let max = coverage.iter().flatten().copied().fold(0., f32::max);
    if max <= 0. {
        return None;
    }
    let rows: Vec<f32> = coverage
        .iter()
        .map(|row| row.iter().copied().fold(0., f32::max) / max)
        .collect();
    let width = coverage.first().map_or(0, Vec::len);
    let columns: Vec<f32> = (0..width)
        .map(|x| coverage.iter().map(|row| row[x]).fold(0., f32::max) / max)
        .collect();
    let (left, right) = (leading_edge(&columns)?, trailing_edge(&columns)?);
    let (top, bottom) = (leading_edge(&rows)?, trailing_edge(&rows)?);
    Some(Bounds {
        origin: point(left, top),
        size: gpui::size(right - left, bottom - top),
    })
}

/// Where the ink of a profile starts, to a fraction of a pixel. It is the first solid row (or
/// column) less the coverage of the faint ones before it, so an edge 0.3 into a pixel, which
/// covers 0.7 of it, comes out at 0.3.
fn leading_edge(profile: &[f32]) -> Option<f32> {
    const SOLID: f32 = 0.75;
    const FAINT: f32 = 0.04;
    let first = profile.iter().position(|&coverage| coverage > FAINT)?;
    let solid = first
        + profile[first..]
            .iter()
            .position(|&coverage| coverage >= SOLID)?;
    let partial: f32 = profile[first..solid].iter().sum();
    Some(solid as f32 - partial)
}

/// Where the ink of a profile ends. See [`leading_edge`].
fn trailing_edge(profile: &[f32]) -> Option<f32> {
    let reversed: Vec<f32> = profile.iter().rev().copied().collect();
    Some(profile.len() as f32 - leading_edge(&reversed)?)
}

/// A row that centres `center` in the space between the inks of `leading` and `trailing`, such
/// as a title between a back button and a close button. Give the outer elements their ink boxes
/// (trimmed text, trimmed icons and buttons) and `center` may shrink, for example with
/// `truncate`.
///
/// The row centres its children's ink on the cross axis. Size and pad it as any `div`.
pub fn between(
    leading: impl IntoElement,
    center: impl IntoElement,
    trailing: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .child(leading)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_center()
                .child(center),
        )
        .child(trailing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_halves_down() {
        assert_eq!(round_half_down(2.5), 2.);
        assert_eq!(round_half_down(-1.5), -2.);
        assert_eq!(round_half_down(2.6), 3.);
        assert_eq!(round_half_down(-2.4), -2.);
    }

    #[test]
    fn edges_count_partial_coverage() {
        // An edge 0.3 into the third row covers 0.7 of it.
        assert_eq!(leading_edge(&[0., 0., 0.7, 1., 1.]), Some(2.3));
        assert_eq!(trailing_edge(&[1., 1., 0.25, 0.]), Some(2.25));
        // A faint fringe of a round end counts too.
        assert_eq!(leading_edge(&[0.2, 0.5, 1.]), Some(1.3));
        assert_eq!(leading_edge(&[0., 0.01]), None);
    }

    #[test]
    fn coverage_bounds_are_relative_to_the_most_covered_pixel() {
        let coverage = vec![
            vec![0., 0., 0., 0.],
            vec![0., 0.4, 0.8, 0.],
            vec![0., 0.8, 0.8, 0.4],
            vec![0., 0., 0., 0.],
        ];
        // Columns reach 0.5, 1, 1 and 0.5 of the most covered pixel, so the right edge is half
        // into the last column.
        let bounds = coverage_bounds(&coverage).unwrap();
        assert_eq!(bounds.origin, point(1., 1.));
        assert_eq!(bounds.size, gpui::size(2.5, 2.));
        assert_eq!(coverage_bounds(&[vec![0.; 3]]), None);
    }

    #[test]
    fn sampling_at_half_size_averages_blocks() {
        // A 4 × 2 image with an opaque pixel top left and a half-opaque one top right.
        let mut bgra = vec![0u8; 4 * 2 * 4];
        bgra[3] = 255;
        bgra[3 * 4 + 3] = 128;
        let coverage = sample_alpha(&bgra, (4, 2), (2, 1));
        assert_eq!(coverage.len(), 1);
        assert_eq!(coverage[0][0], 0.25);
        assert!((coverage[0][1] - 128. / 255. / 4.).abs() < 1e-6);
    }

    #[test]
    fn sampling_an_odd_drawing_spreads_its_pixels() {
        // Three pixels drawn into two sample at 0.25 and 1.75, between pixel pairs, so the first
        // takes three quarters of the opaque first pixel.
        let mut bgra = vec![0u8; 3 * 4];
        bgra[3] = 255;
        let coverage = sample_alpha(&bgra, (3, 1), (2, 1));
        assert_eq!(coverage, vec![vec![0.75, 0.]]);
    }

    #[test]
    fn snapped_ink_boxes_are_even_and_keep_the_ink_centred() {
        let size = gpui::size(px(16.), px(20.));
        for (top, bottom, left, right) in [
            (3.3, 3.3, 3.3, 3.3),
            (2.1, 5.8, 6.4, 1.2),
            (4.5, 4.5, 0., 7.),
            (0.2, 0.7, 2.5, 2.5),
        ] {
            let insets = Edges {
                top: px(top),
                right: px(right),
                bottom: px(bottom),
                left: px(left),
            };
            for scale_factor in [1., 1.5, 2.] {
                let snapped = snap_ink_insets(insets, size, scale_factor);
                let device = |length: Pixels| length.as_f32() * scale_factor;
                for value in [snapped.top, snapped.right, snapped.bottom, snapped.left] {
                    assert!((device(value) - device(value).round()).abs() < 1e-4);
                }
                let case = format!("{insets:?} at {scale_factor}");
                let height = device(size.height) - device(snapped.top) - device(snapped.bottom);
                assert_eq!(height.round().rem_euclid(2.), 0., "{case}");
                // The ink's offset from the box's centre, in device pixels.
                let down = ((device(insets.top) - device(snapped.top))
                    - (device(insets.bottom) - device(snapped.bottom)))
                    / 2.;
                let right = ((device(insets.left) - device(snapped.left))
                    - (device(insets.right) - device(snapped.right)))
                    / 2.;
                assert!(down.abs() <= 0.5 + 1e-4, "{case}: {down}");
                assert!(right.abs() <= 0.5 + 1e-4, "{case}: {right}");
                for (inset, snapped) in [
                    (insets.bottom, snapped.bottom),
                    (insets.left, snapped.left),
                    (insets.right, snapped.right),
                ] {
                    assert!((device(inset) - device(snapped)).abs() <= 0.5, "{case}");
                }
            }
        }
    }

    #[test]
    fn even_rounding_rounds_halfway_up() {
        assert_eq!(round_to_even(9.24), 10.);
        assert_eq!(round_to_even(10.56), 10.);
        assert_eq!(round_to_even(11.), 12.);
        assert_eq!(round_to_even(8.76), 8.);
    }

    #[test]
    fn insets_shift_margins_set_in_pixels_and_keep_auto() {
        let mut style = StyleRefinement::default();
        style.margin.left = Some(px(8.).into());
        style.margin.right = Some(Length::Auto);
        trim_margins(
            &mut style,
            Edges {
                top: px(3.),
                right: px(2.),
                bottom: Pixels::ZERO,
                left: px(1.),
            },
            px(16.),
        );
        assert_eq!(style.margin.top, Some(px(-3.).into()));
        assert_eq!(style.margin.left, Some(px(7.).into()));
        assert_eq!(style.margin.right, Some(Length::Auto));
        assert_eq!(style.margin.bottom, None);
    }
}
