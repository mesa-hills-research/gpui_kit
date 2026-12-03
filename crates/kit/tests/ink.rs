//! Ink alignment, measured from rendered pixels.
//!
//! Each scene is drawn once with every measured element hidden and once with each of them shown
//! alone, in the same layout. The difference from the empty frame is that element's ink, and the
//! edges of its ink come from the coverage of its antialiased rows and columns, to a fraction of a
//! pixel. Every scene is checked at 1× and 2×, in the light and dark themes, in Roboto, Work Sans
//! and JetBrains Mono.
#![cfg(target_os = "linux")]

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, FontWeight, IntoElement, ParentElement as _, Render,
    Rgba, Styled, Visibility, Window,
    assets::Assets,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, Size, Theme, ThemeMode,
        button::{Button, ButtonVariants as _},
        h_flex,
        ink::{between, ink_text},
    },
    div,
    prelude::FluentBuilder as _,
    px, size,
};
use gpui_screenshot::{Screenshot, ScreenshotApp};

/// How far apart two inks that should line up may measure, in logical pixels.
const TOLERANCE: f32 = 0.5;

const SCALES: [f32; 2] = [1., 2.];
const MODES: [ThemeMode; 2] = [ThemeMode::Light, ThemeMode::Dark];
const FONTS: [&str; 3] = ["Roboto", "Work Sans", "JetBrains Mono"];

/// A headless app with GPUI Kit and its bundled fonts, in `mode`.
fn app(mode: ThemeMode) -> ScreenshotApp {
    let mut app = ScreenshotApp::with_assets(Assets).unwrap();
    app.add_fonts(gpui_kit::assets::fonts::all()).unwrap();
    app.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(mode, None, cx);
    });
    app
}

/// The ink of one element in logical pixels, with sub-pixel edges.
#[derive(Clone, Copy, Debug)]
struct Ink {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Ink {
    fn center_x(&self) -> f32 {
        (self.left + self.right) / 2.
    }

    fn center_y(&self) -> f32 {
        (self.top + self.bottom) / 2.
    }
}

/// The alpha GPUI paints a monochrome sprite (a glyph or an SVG) with for a coverage of `alpha`
/// in `color`. It is the renderer's contrast and gamma correction, with its default gamma of 1.8
/// and enhanced contrast of 1.
fn painted_alpha(alpha: f32, color: [f32; 3]) -> f32 {
    let ratios = gpui_kit::get_gamma_correction_ratios(1.8);
    let brightness = 0.30 * color[0] + 0.59 * color[1] + 0.11 * color[2];
    let k = (4. * (0.75 - brightness)).clamp(0., 1.);
    let contrasted = alpha * (k + 1.) / (alpha * k + 1.);
    let correction =
        (ratios[0] * brightness + ratios[1]) * contrasted + (ratios[2] * brightness + ratios[3]);
    contrasted + contrasted * (1. - contrasted) * correction
}

/// The coverage GPUI painted as `painted` in `color`, the inverse of [`painted_alpha`].
fn coverage_of(painted: f32, color: [f32; 3]) -> f32 {
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.;
        if painted_alpha(mid, color) < painted {
            low = mid;
        } else {
            high = mid;
        }
    }
    (low + high) / 2.
}

/// Coverage of each pixel of `image` against `empty`, from 0 to 1. With the ink's colour it is
/// the coverage GPUI painted the pixel with. Without one it is the pixel's distance from the
/// background over the largest distance in the image.
fn coverage(image: &Screenshot, empty: &Screenshot, ink: Option<Rgba>) -> Vec<Vec<f32>> {
    let (image, empty) = (&image.image, &empty.image);
    let (width, height) = image.dimensions();
    let ink = ink.map(|ink| [ink.r, ink.g, ink.b]);
    let mut out = vec![vec![0f32; width as usize]; height as usize];
    let mut max = 0f32;
    for y in 0..height {
        for x in 0..width {
            let (a, b) = (image.get_pixel(x, y).0, empty.get_pixel(x, y).0);
            let channel = |pixel: [u8; 4], c: usize| pixel[c] as f32 / 255.;
            let value = match ink {
                Some(ink) => {
                    // The channel where the ink stands out most from the background.
                    let distance = |c: usize| (ink[c] - channel(b, c)).abs();
                    let c = (0..3)
                        .max_by(|&i, &j| distance(i).total_cmp(&distance(j)))
                        .unwrap();
                    let full = ink[c] - channel(b, c);
                    let painted = ((channel(a, c) - channel(b, c)) / full).clamp(0., 1.);
                    coverage_of(painted, ink)
                }
                None => (0..3)
                    .map(|c| (channel(a, c) - channel(b, c)).abs())
                    .fold(0f32, f32::max),
            };
            out[y as usize][x as usize] = value;
            max = max.max(value);
        }
    }
    if ink.is_none() && max > 0. {
        for row in &mut out {
            for value in row {
                *value /= max;
            }
        }
    }
    out
}

/// The start of a profile's ink to a fraction of a pixel. Rows (or columns) before the first
/// solid one count by their coverage, so an edge 0.3 into a pixel shows as 0.7 of it covered.
fn leading_edge(profile: &[f32]) -> Option<f32> {
    const SOLID: f32 = 0.75;
    const FAINT: f32 = 0.04;
    let first = profile.iter().position(|&p| p > FAINT)?;
    let solid = first + profile[first..].iter().position(|&p| p >= SOLID)?;
    let partial: f32 = profile[first..solid].iter().sum();
    Some(solid as f32 - partial)
}

fn trailing_edge(profile: &[f32]) -> Option<f32> {
    let reversed: Vec<f32> = profile.iter().rev().copied().collect();
    Some(profile.len() as f32 - leading_edge(&reversed)?)
}

/// The ink in `image` that `empty` lacks, in logical pixels at `scale`.
fn ink(image: &Screenshot, empty: &Screenshot, color: Option<Rgba>, scale: f32) -> Ink {
    let cover = coverage(image, empty, color);
    let rows: Vec<f32> = cover
        .iter()
        .map(|row| row.iter().copied().fold(0., f32::max))
        .collect();
    let columns: Vec<f32> = (0..cover[0].len())
        .map(|x| cover.iter().map(|row| row[x]).fold(0., f32::max))
        .collect();
    Ink {
        left: leading_edge(&columns).expect("ink on the left") / scale,
        top: leading_edge(&rows).expect("ink at the top") / scale,
        right: trailing_edge(&columns).expect("ink on the right") / scale,
        bottom: trailing_edge(&rows).expect("ink at the bottom") / scale,
    }
}

/// A scene: elements laid out together, each hidden unless it is `shown`.
type Scene = Box<dyn Fn(Option<usize>, &mut Window, &mut App) -> AnyElement>;

/// Hides `element` unless `shown` is its index.
fn show<E: Styled>(mut element: E, index: usize, shown: Option<usize>) -> E {
    if shown != Some(index) {
        element.style().visibility = Some(Visibility::Hidden);
    }
    element
}

struct SceneView {
    scene: std::rc::Rc<Scene>,
    shown: Option<usize>,
}

impl Render for SceneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child((self.scene)(self.shown, window, cx))
    }
}

/// The ink of each of the `count` elements of `scene`.
fn measure(
    app: &mut ScreenshotApp,
    scale: f32,
    (width, height): (f32, f32),
    color: Option<Rgba>,
    count: usize,
    scene: Scene,
) -> Vec<Ink> {
    let scene = std::rc::Rc::new(scene);
    let mut render = |shown: Option<usize>| {
        let scene = scene.clone();
        app.render_view(size(px(width), px(height)), scale, move |_, cx| {
            cx.new(|_| SceneView { scene, shown })
        })
        .unwrap()
    };
    let empty = render(None);
    (0..count)
        .map(|index| ink(&render(Some(index)), &empty, color, scale))
        .collect()
}

/// Runs `check` for every scale, theme and font.
fn each_case(mut check: impl FnMut(&mut ScreenshotApp, f32, &'static str, String)) {
    for mode in MODES {
        let mut app = app(mode);
        for scale in SCALES {
            for font in FONTS {
                check(
                    &mut app,
                    scale,
                    font,
                    format!("{font} at {scale}×, {mode:?}"),
                );
            }
        }
    }
}

/// Asserts each of `values` is within [`TOLERANCE`] of `expected`.
fn assert_near(what: &str, case: &str, expected: f32, values: &[(&str, f32)]) {
    for &(name, value) in values {
        assert!(
            (value - expected).abs() <= TOLERANCE,
            "{case}: the {what} of {name} is {value:.2}, not {expected:.2}"
        );
    }
}

/// Capitals with flat tops and bottoms, so their ink runs exactly from cap top to baseline.
const CAPS: &str = "LIFT";

/// The space above a measured row. Layout rounds a box that lands halfway across a pixel toward
/// the window's top-left corner, so a line box reaching above the window would round the other
/// way.
const TOP: f32 = 24.;

/// Text of three sizes, two icons and an 8 px square in rows of even and odd heights. Centred,
/// every ink centre is within [`TOLERANCE`] of the square's, the centre layout gives every box an
/// even number of pixels tall. Aligned to the end, the text's baselines and the icons' ink
/// bottoms sit on the row's bottom edge.
///
/// At 1× two texts may differ by more than that, since GPUI puts baselines on whole pixels. The
/// test prints their offsets.
#[test]
fn row_aligns_text_and_icons_by_ink() {
    for (height, items_end) in [(60., false), (35., false), (60., true), (35., true)] {
        each_case(|app, scale, font, case| {
            let foreground = app.update(|cx| cx.theme().foreground);
            let scene: Scene = Box::new(move |shown, _, _| {
                h_flex()
                    .when(items_end, |this| this.items_end())
                    .mt(px(TOP))
                    .h(px(height))
                    .p_2()
                    .gap_4()
                    .font_family(font)
                    .child(show(div().size(px(8.)).bg(foreground), 0, shown))
                    .child(show(ink_text(CAPS).text_sm(), 1, shown))
                    .child(show(ink_text(CAPS).text_2xl(), 2, shown))
                    .child(show(
                        ink_text(CAPS).text_xs().font_weight(FontWeight::SEMIBOLD),
                        3,
                        shown,
                    ))
                    .child(show(
                        Icon::new(IconName::Close).with_size(px(16.)).trim_to_ink(),
                        4,
                        shown,
                    ))
                    .child(show(
                        Icon::new(IconName::ChevronDown)
                            .with_size(px(20.))
                            .trim_to_ink(),
                        5,
                        shown,
                    ))
                    .into_any_element()
            });
            let window = (360., TOP + height);
            let inks = measure(app, scale, window, Some(foreground.to_rgb()), 6, scene);
            let names = [
                "14 px text",
                "24 px text",
                "12 px text",
                "close icon",
                "chevron",
            ];
            let values: Vec<(&str, f32)> = names
                .iter()
                .zip(&inks[1..])
                .map(|(name, ink)| {
                    let value = if items_end {
                        ink.bottom
                    } else {
                        ink.center_y()
                    };
                    (*name, value)
                })
                .collect();
            if items_end {
                assert_near("ink bottom", &case, TOP + height - 8., &values);
            } else {
                let square = inks[0].center_y();
                assert_near("ink centre", &case, square, &values);
                let offsets: Vec<String> = values
                    .iter()
                    .map(|(name, value)| format!("{name} {:+.2}", value - square))
                    .collect();
                println!("{case}, {height} px row: {}", offsets.join(", "));
            }
        });
    }
}

/// How far, in device pixels, an element [`between`] two others may sit from midway between their
/// inks. Every edge involved lands on a whole device pixel. Centring the middle box in an odd
/// space moves it half a pixel, its ink sits within half a pixel of its box's centre, and each
/// outer ink's edge within half a pixel of its box's, which moves the midway point a quarter.
const BETWEEN_TOLERANCE: f32 = 1.5;

/// An icon between two others sits midway between their inks, though each icon's drawing leaves
/// a different margin in its box.
#[test]
fn between_centres_by_ink() {
    each_case(|app, scale, _, case| {
        let scene: Scene = Box::new(move |shown, _, _| {
            between(
                show(
                    Icon::new(IconName::ChevronLeft)
                        .with_size(px(16.))
                        .trim_to_ink(),
                    0,
                    shown,
                ),
                show(
                    Icon::new(IconName::Inbox).with_size(px(16.)).trim_to_ink(),
                    1,
                    shown,
                ),
                show(
                    Icon::new(IconName::Close).with_size(px(20.)).trim_to_ink(),
                    2,
                    shown,
                ),
            )
            .mt(px(TOP))
            .w(px(241.))
            .h(px(40.))
            .px_3()
            .gap_2()
            .into_any_element()
        });
        let foreground = app.update(|cx| cx.theme().foreground.to_rgb());
        let inks = measure(app, scale, (260., TOP + 40.), Some(foreground), 3, scene);
        let midway = (inks[0].right + inks[2].left) / 2.;
        let off = inks[1].center_x() - midway;
        println!("{case}: {off:+.2} from midway");
        let tolerance = BETWEEN_TOLERANCE / scale;
        assert!(
            off.abs() <= tolerance,
            "{case}: the inbox is {off:+.2} from midway"
        );
        assert_near(
            "ink centre",
            &case,
            inks[1].center_y(),
            &[
                ("chevron", inks[0].center_y()),
                ("close icon", inks[2].center_y()),
            ],
        );
    });
}

/// A padded button trimmed to its ink centres its label's cap height in its box and pads it
/// equally on both sides, from the label's ink.
#[test]
fn a_button_pads_from_its_label_ink() {
    each_case(|app, scale, font, case| {
        for (size, name) in [
            (Size::XSmall, "extra small"),
            (Size::Small, "small"),
            (Size::Medium, "medium"),
        ] {
            let label_color = app.update(|cx| cx.theme().primary_foreground);
            // The button alone, then its label alone over the button, since a label painted in
            // no colour leaves the button as it is.
            let scene = move |label_shown: bool| -> Scene {
                Box::new(move |shown, _, _| {
                    h_flex()
                        .p_4()
                        .font_family(font)
                        .child(show(
                            Button::new("label")
                                .primary()
                                .with_size(size)
                                .label("HIH")
                                .trim_to_ink()
                                .when(!label_shown, |this| {
                                    this.text_color(gpui_kit::transparent_black())
                                }),
                            0,
                            shown,
                        ))
                        .into_any_element()
                })
            };
            let window = (120., 64.);
            let button = measure(app, scale, window, None, 1, scene(false))[0];
            let label = measure_over(
                app,
                scale,
                window,
                Some(label_color.to_rgb()),
                scene(false),
                scene(true),
            );
            let case = format!("{case}, {name}");
            assert_near(
                "ink centre",
                &case,
                button.center_y(),
                &[("label", label.center_y())],
            );
            let (left, right) = (label.left - button.left, button.right - label.right);
            println!(
                "{case}: label {:+.2} from the centre, padding {left:.2} and {right:.2}",
                label.center_y() - button.center_y()
            );
            let tolerance = 1. / scale;
            assert!(
                (left - right).abs() <= tolerance + 0.01,
                "{case}: the label is padded {left:.2} on the left and {right:.2} on the right"
            );
        }
    });
}

/// The ink of what `with` adds to what `without` draws, both at `scale` in a window of `size`.
fn measure_over(
    app: &mut ScreenshotApp,
    scale: f32,
    (width, height): (f32, f32),
    color: Option<Rgba>,
    without: Scene,
    with: Scene,
) -> Ink {
    let mut render = |scene: Scene| {
        let scene = std::rc::Rc::new(scene);
        app.render_view(size(px(width), px(height)), scale, move |_, cx| {
            cx.new(|_| SceneView {
                scene,
                shown: Some(0),
            })
        })
        .unwrap()
    };
    let empty = render(without);
    ink(&render(with), &empty, color, scale)
}

/// A header's title sits midway between the inks of the text before it and a close button
/// trimmed to its glyph, and the glyph ends at the header's padding.
#[test]
fn a_header_centres_its_title_between_inks() {
    each_case(|app, scale, font, case| {
        let foreground = app.update(|cx| cx.theme().foreground);
        let scene: Scene = Box::new(move |shown, _, _| {
            // Capitals, whose ink runs from cap top to baseline, unlike ascenders.
            between(
                show(
                    ink_text("ID")
                        .font_family("JetBrains Mono")
                        .text_sm()
                        .whitespace_nowrap(),
                    0,
                    shown,
                ),
                show(
                    ink_text("LIFT IT")
                        .font_family(font)
                        .text_sm()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .min_w_0(),
                    1,
                    shown,
                ),
                show(
                    Button::new("close")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .text_color(foreground)
                        .trim_to_ink(),
                    2,
                    shown,
                ),
            )
            .mt(px(TOP))
            .w(px(300.))
            .h_10()
            .px_3()
            .gap_2()
            .into_any_element()
        });
        let inks = measure(
            app,
            scale,
            (320., TOP + 40.),
            Some(foreground.to_rgb()),
            3,
            scene,
        );
        let midway = (inks[0].right + inks[2].left) / 2.;
        let off = inks[1].center_x() - midway;
        println!(
            "{case}: the title is {off:+.2} from midway, the close glyph ends {:+.2} from the padding",
            inks[2].right - 288.
        );
        let tolerance = BETWEEN_TOLERANCE / scale;
        assert!(
            off.abs() <= tolerance,
            "{case}: the title is {off:+.2} from midway"
        );
        assert!(
            (inks[2].right - 288.).abs() <= TOLERANCE,
            "{case}: {:?}",
            inks[2]
        );
        assert_near(
            "ink centre",
            &case,
            TOP + 20.,
            &[
                ("id", inks[0].center_y()),
                ("title", inks[1].center_y()),
                ("close glyph", inks[2].center_y()),
            ],
        );
    });
}

/// A disclosure chevron that turns keeps everything beside it where it was.
#[test]
fn a_turning_icon_moves_nothing_beside_it() {
    each_case(|app, scale, font, case| {
        let foreground = app.update(|cx| cx.theme().foreground);
        let label = |turned: bool| -> Scene {
            Box::new(move |shown, _, _| {
                h_flex()
                    .p_4()
                    .font_family(font)
                    .child(show(
                        Button::new("toggle")
                            .ghost()
                            .small()
                            .text_color(foreground)
                            .icon(
                                Icon::new(IconName::ChevronRight)
                                    .rotate(gpui_kit::percentage(if turned { 0.25 } else { 0. })),
                            )
                            .label("Font features")
                            .trim_to_ink(),
                        0,
                        shown,
                    ))
                    .into_any_element()
            })
        };
        let collapsed = measure(
            app,
            scale,
            (200., 64.),
            Some(foreground.to_rgb()),
            1,
            label(false),
        );
        let open = measure(
            app,
            scale,
            (200., 64.),
            Some(foreground.to_rgb()),
            1,
            label(true),
        );
        // The label's end, which the chevron's turn doesn't reach.
        assert_eq!(collapsed[0].right, open[0].right, "{case}");
    });
}

/// A drawing in a tall view box, off centre to the left, so that its trimmed box is odd unless
/// rounding keeps it even.
const TALL_ART: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 48"><path d="M2 13H9V30H2Z"/></svg>"#;

/// In a column centred on its cross axis, a trimmed icon's ink centre is within
/// [`TOLERANCE`] of an 8 px square's, as in a row.
#[test]
fn an_icon_centres_horizontally_in_a_column() {
    each_case(|app, scale, _, case| {
        let foreground = app.update(|cx| cx.theme().foreground);
        let scene: Scene = Box::new(move |shown, _, _| {
            gpui_kit::component::v_flex()
                .items_center()
                .mt(px(TOP))
                .w(px(120.))
                .gap_4()
                .child(show(div().size(px(8.)).bg(foreground), 0, shown))
                .child(show(
                    Icon::default()
                        .data(TALL_ART)
                        .with_size(px(17.))
                        .text_color(foreground)
                        .trim_to_ink(),
                    1,
                    shown,
                ))
                .into_any_element()
        });
        let inks = measure(
            app,
            scale,
            (120., TOP + 60.),
            Some(foreground.to_rgb()),
            2,
            scene,
        );
        assert_near(
            "ink centre",
            &case,
            inks[0].center_x(),
            &[("icon", inks[1].center_x())],
        );
    });
}

/// Hidden overflow clips the glyphs of trimmed text that reach past its box.
#[test]
fn hidden_overflow_clips_trimmed_text() {
    each_case(|app, scale, font, case| {
        let scene: Scene = Box::new(move |shown, _, _| {
            div()
                .mt(px(TOP))
                .px_4()
                .font_family(font)
                .child(show(
                    ink_text("Hgjy").text_2xl().h(px(20.)).overflow_hidden(),
                    0,
                    shown,
                ))
                .into_any_element()
        });
        let foreground = app.update(|cx| cx.theme().foreground.to_rgb());
        let ink = measure(app, scale, (200., TOP + 60.), Some(foreground), 1, scene)[0];
        assert!(
            ink.bottom <= TOP + 20. + 0.01,
            "{case}: the ink reaches {}",
            ink.bottom
        );
    });
}

/// A drawing off centre in its view box, to the top left.
const OFF_CENTRE_ART: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 2H10V12H2Z"/></svg>"#;

/// An icon button trimmed to its glyph lays out where the glyph paints, which the button centres,
/// however far off centre the drawing sits in its view box.
#[test]
fn a_trimmed_icon_button_lays_out_where_its_glyph_paints() {
    each_case(|app, scale, _, case| {
        let foreground = app.update(|cx| cx.theme().foreground);
        let scene: Scene = Box::new(move |shown, _, _| {
            h_flex()
                .items_center()
                .mt(px(TOP))
                .p_4()
                .child(show(div().size(px(8.)).bg(foreground), 0, shown))
                .child(show(
                    Button::new("glyph")
                        .ghost()
                        .icon(Icon::default().data(OFF_CENTRE_ART))
                        .text_color(foreground)
                        .trim_to_ink(),
                    1,
                    shown,
                ))
                .into_any_element()
        });
        let inks = measure(
            app,
            scale,
            (120., TOP + 60.),
            Some(foreground.to_rgb()),
            2,
            scene,
        );
        // The row has no gap, so the glyph's ink starts where the square ends.
        assert_near("ink left", &case, inks[0].right, &[("glyph", inks[1].left)]);
        assert_near(
            "ink centre",
            &case,
            inks[0].center_y(),
            &[("glyph", inks[1].center_y())],
        );
    });
}

/// A trimmed icon button whose own style sets its size or pads it lays out by its glyph where
/// that box puts it. One whose style leaves its box to layout, here with a minimum height, keeps
/// its box, its glyph still centred in it.
#[test]
fn a_trimmed_icon_button_lays_out_in_the_box_its_style_sets() {
    for style in ["sized", "padded", "at least 48 px tall"] {
        each_case(|app, scale, _, case| {
            let foreground = app.update(|cx| cx.theme().foreground);
            let scene: Scene = Box::new(move |shown, _, _| {
                let button = Button::new("glyph")
                    .ghost()
                    .with_size(px(32.))
                    .icon(Icon::default().data(OFF_CENTRE_ART))
                    .text_color(foreground)
                    .trim_to_ink();
                let button = match style {
                    "sized" => button.size(px(48.)),
                    "padded" => button.size(px(48.)).pl(px(12.)).pt(px(6.)),
                    _ => button.min_h(px(48.)),
                };
                h_flex()
                    .items_center()
                    .mt(px(TOP))
                    .p_4()
                    .child(show(div().size(px(8.)).bg(foreground), 0, shown))
                    .child(show(button, 1, shown))
                    .into_any_element()
            });
            let window = (140., TOP + 80.);
            let inks = measure(app, scale, window, Some(foreground.to_rgb()), 2, scene);
            let case = format!("{case}, {style}");
            assert_near(
                "ink centre",
                &case,
                inks[0].center_y(),
                &[("glyph", inks[1].center_y())],
            );
            if style == "at least 48 px tall" {
                assert!(inks[1].left > inks[0].right + 1., "{case}: {inks:?}");
            } else {
                assert_near("ink left", &case, inks[0].right, &[("glyph", inks[1].left)]);
            }
        });
    }
}
