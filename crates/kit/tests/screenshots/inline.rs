use super::*;
use sitka_gpui::Keystroke;
use sitka_gpui::TestSupportExt as _;
use sitka_gpui::component::{
    ColorName, h_flex, kbd::Kbd, label::Label, link::Link, separator::Separator, tag::Tag, v_flex,
};

const SIZES: [f32; 4] = [12., 14., 16., 24.];

fn key(keys: &str) -> Kbd {
    Kbd::new(Keystroke::parse(keys).unwrap())
}

/// Links, one with the focus and one that's disabled.
struct Links;

impl Render for Links {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let links = h_flex()
            .gap_4()
            .child(
                Link::new("terms")
                    .href("https://example.com")
                    .child("Terms"),
            )
            .child(Link::new("help").href("https://example.com").child("Help"))
            .child(Link::new("privacy").disabled(true).child("Privacy"));
        page(cx).child(links)
    }
}

/// Labels with a highlight, and with large letters on two lines.
struct Labels;

impl Render for Labels {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx)
            .child(Label::new("São Paulo").highlights("sao"))
            .child(
                Label::new("Two lines of words")
                    .text_size(px(32.))
                    .w(px(200.)),
            )
    }
}

/// Lines with a label, on a surface of another color than the page.
struct Lines;

impl Render for Lines {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = v_flex()
            .w_full()
            .p_3()
            .gap_3()
            .rounded(cx.theme().radius)
            .bg(cx.theme().muted)
            .child(Separator::horizontal().label("Or"))
            .child(Separator::horizontal_dashed().label("Dashed"))
            .child(
                h_flex()
                    .h(px(64.))
                    .gap_4()
                    .child(Separator::vertical().label("Or"))
                    .child(Separator::vertical_dashed()),
            );
        page(cx).child(card)
    }
}

/// Tags with an icon, with little room, and in the colors that have one shade.
struct Tags;

impl Render for Tags {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = [ColorName::White, ColorName::Black];
        let narrow = |tag: Tag| div().flex().w(px(90.)).child(tag);
        page(cx)
            .child(
                h_flex()
                    .gap_2()
                    .child(Tag::new().child(IconName::Check).child("Done"))
                    .children(colors.map(|color| Tag::color(color).child("Review")))
                    .children(colors.map(|color| Tag::color(color).outline().child("Review")))
                    .child(Tag::color(ColorName::Amber).child("Review")),
            )
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .children(
                        ["Two or three words", "Internationalization"]
                            .map(|words| narrow(Tag::new().child(IconName::Check).child(words))),
                    )
                    .child(narrow(Tag::new().small().child("Short"))),
            )
    }
}

/// Sentences with a key cap in them, in several sizes.
struct Sentences;

impl Render for Sentences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx).children(SIZES.map(|size| {
            h_flex()
                .gap_1()
                .text_size(px(size))
                .child(
                    div()
                        .id(("words", size as usize))
                        .test_support()
                        .child("Hold THE"),
                )
                .child(
                    div()
                        .id(("key", size as usize))
                        .test_support()
                        .child(key("ctrl-h").inline()),
                )
                .child("to save")
        }))
    }
}

fn sentences(scale: f32) -> (ScreenshotApp, AnyWindowHandle) {
    let mut app = app(ThemeMode::Light);
    let window = open(&mut app, (300., 180.), scale, |_, _| Sentences);
    (app, window)
}

#[test]
fn links() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (220., 56.), SCALE, |_, _| Links);
    act(&mut app, window, |window, cx| window.press("tab", cx));
    goldens().assert("links", &app.capture(window).unwrap());
}

#[test]
fn labels() {
    let mut app = app(ThemeMode::Light);
    let window = open(&mut app, (240., 150.), SCALE, |_, _| Labels);
    goldens().assert("labels", &app.capture(window).unwrap());
}

#[test]
fn separators_with_a_label() {
    let mut app = app(ThemeMode::Light);
    let window = open(&mut app, (240., 200.), SCALE, |_, _| Lines);
    goldens().assert("separator-labels", &app.capture(window).unwrap());
}

#[test]
fn tags() {
    for (mode, name) in [(ThemeMode::Light, "tags"), (ThemeMode::Dark, "tags-dark")] {
        let mut app = app(mode);
        let window = open(&mut app, (440., 130.), SCALE, |_, _| Tags);
        goldens().assert(name, &app.capture(window).unwrap());
    }
}

#[test]
fn key_caps_in_sentences() {
    let (mut app, window) = sentences(SCALE);
    goldens().assert("key-caps", &app.capture(window).unwrap());
}

/// The first and the last row of `area` (left, top, right, bottom) with a pixel at least as dark as `level`.
fn ink(gray: impl Fn(i32, i32) -> u8, area: [i32; 4], level: u8) -> (i32, i32) {
    let [left, top, right, bottom] = area;
    let dark = |y: &i32| (left..right).any(|x| gray(x, *y) <= level);
    let rows: Vec<_> = (top..bottom).filter(dark).collect();
    (rows[0], *rows.last().unwrap())
}

/// The letters of a key cap stand on the sentence's baseline, and the space above and below them is even.
#[test]
fn a_key_cap_stands_on_the_line_of_its_sentence() {
    for scale in [1., 2.] {
        let (mut app, window) = sentences(scale);
        let image = app.capture(window).unwrap().image;
        let gray = |x: i32, y: i32| image.get_pixel(x as u32, y as u32).0[0];
        let mut area = |id: &'static str, size: f32| {
            let bounds = app
                .update_window(window, |_, window, _| {
                    window.find((id, size as usize)).bounds()
                })
                .unwrap();
            let edges = [
                bounds.left(),
                // The cap can reach out of its place in the row.
                bounds.top() - px(4.),
                bounds.right(),
                bounds.bottom() + px(4.),
            ];
            edges.map(|edge| (f32::from(edge) * scale).round() as i32)
        };
        for size in SIZES {
            let (_, baseline) = ink(gray, area("words", size), 110);
            let mut cap = area("key", size);
            // The H at the end, because some of the other letters are higher than a capital.
            cap[0] = cap[2] - ((size * 0.86 + 1.) * scale) as i32;
            let (top, bottom) = ink(gray, cap, 160);
            let (edge_top, edge_bottom) = ink(gray, cap, 225);
            let (above, below) = (top - edge_top, edge_bottom - bottom);
            let place = format!("{size} px at {scale}x: {baseline} {bottom}, {above} {below}");
            assert!((bottom - baseline).abs() <= 1, "{place}");
            assert!((above - below).abs() <= 1, "{place}");
        }
    }
}
