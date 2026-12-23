//! What a document does by itself: which links open, which images load, and how deep it nests.

use std::sync::{Arc, Mutex};

use gpui::{
    AppContext as _, Context, Entity, Image, ImageFormat, IntoElement, Modifiers,
    ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window, div,
    http_client::{FakeHttpClient, Response},
    point, px,
};

use super::{TextView, TextViewDefaults, TextViewState};

struct Document(Entity<TextViewState>);

impl Document {
    fn open<'a>(markdown: &str, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
        cx.update(crate::init);
        let (_, cx) = cx
            .add_window_view(|_, cx| Document(cx.new(|cx| TextViewState::markdown(markdown, cx))));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        cx
    }
}

impl Render for Document {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(400.)).child(TextView::new(&self.0))
    }
}

/// Clicks the link in `[Release notes](target)` and returns what opened.
fn opened(target: &str, cx: &mut TestAppContext) -> Option<String> {
    let cx = Document::open(&format!("[Release notes](<{target}>)"), cx);
    cx.simulate_click(point(px(10.), px(10.)), Modifiers::default());
    cx.opened_url()
}

#[gpui::test]
fn control_a_web_link_opens(cx: &mut TestAppContext) {
    assert_eq!(
        opened("https://example.com", cx).as_deref(),
        Some("https://example.com")
    );
}

/// Other addresses are for the application's own handler.
#[gpui::test]
fn only_web_and_mail_links_open(cx: &mut TestAppContext) {
    for target in [
        "file:///tmp/notes.txt",
        "file://example.com/notes.txt",
        "C:/notes.txt",
        "vscode://file/tmp/x",
        "ssh://host",
        "//example.com/notes",
        "https:notes.txt",
        "notes.txt",
        "",
    ] {
        assert_eq!(opened(target, cx), None, "{target}");
    }
    for target in ["HTTPS://EXAMPLE.COM/a", "mailto:ada@example.com"] {
        assert_eq!(opened(target, cx).as_deref(), Some(target));
    }
}

/// As in browsers, the characters that a URL can't have are encoded.
#[gpui::test]
fn a_link_opens_as_one_address(cx: &mut TestAppContext) {
    for (target, expected) in [
        (
            r#"https://example.com/"a b"#,
            "https://example.com/%22a%20b",
        ),
        (
            "https://example.com/a%20b?c=d&e#f",
            "https://example.com/a%20b?c=d&e#f",
        ),
        (
            "https://example.com/\u{2028}é",
            "https://example.com/%E2%80%A8é",
        ),
    ] {
        assert_eq!(opened(target, cx).as_deref(), Some(expected));
    }
}

const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

/// An SVG in a `data:` URL shows what it holds itself.
#[gpui::test]
fn an_embedded_svg_draws_without_files(cx: &mut TestAppContext) {
    let picture =
        std::env::temp_dir().join(format!("sitka-gpui-picture-{}.png", std::process::id()));
    let png = data_url::DataUrl::process(&format!("data:image/png;base64,{RED_PNG}"))
        .unwrap()
        .decode_to_vec()
        .unwrap()
        .0;
    std::fs::write(&picture, png).unwrap();
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'><image width='4' height='4' href='{}'/></svg>",
        picture.display()
    );
    // Markdown takes no `<` in a link target.
    let encoded: String = svg.bytes().map(|byte| format!("%{byte:02X}")).collect();
    let cx = Document::open(&format!("![](data:image/svg+xml,{encoded})"), cx);

    // The view would have made this same image from the document.
    let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
    let shown = cx.update(|_, cx| gpui::ImageSource::Image(image.clone()).is_asset_cached(cx));
    let _ = std::fs::remove_file(&picture);
    assert!(!shown, "the document's image was drawn");
}

/// The addresses that are asked for while `document` shows.
fn requested(document: &str, cx: &mut TestAppContext) -> Vec<String> {
    let requested = Arc::new(Mutex::new(Vec::new()));
    let client = FakeHttpClient::create({
        let requested = requested.clone();
        move |request| {
            requested.lock().unwrap().push(request.uri().to_string());
            async { Ok(Response::builder().status(404).body(Default::default())?) }
        }
    });
    cx.update(|cx| cx.set_http_client(client));
    Document::open(document, cx);
    requested.lock().unwrap().clone()
}

/// An application asks for an address once, so each document has one of its own.
fn documents_with_images() -> Vec<(String, String)> {
    [
        "![Chart](ADDRESS)",
        "Before ![](ADDRESS) after",
        "[![Build](ADDRESS)](https://example.com)",
        "<img src=\"ADDRESS\" width=\"100%\">",
        "| Name | Chart |\n| - | - |\n| a | ![Chart](ADDRESS) |",
        "> - ![Chart](ADDRESS)",
        "`code` ![Chart](ADDRESS \"Sales\")",
    ]
    .iter()
    .enumerate()
    .map(|(number, document)| {
        let address = format!("http://192.0.2.1/{number}.png");
        (document.replace("ADDRESS", &address), address)
    })
    .collect()
}

/// An application turns remote images on.
#[gpui::test]
fn showing_a_document_makes_no_request(cx: &mut TestAppContext) {
    for (document, _) in documents_with_images() {
        assert_eq!(requested(&document, cx), Vec::<String>::new(), "{document}");
    }
}

#[gpui::test]
fn control_an_application_can_load_images(cx: &mut TestAppContext) {
    cx.update(|cx| TextViewDefaults::new().with_remote_images(true).install(cx));
    for (document, address) in documents_with_images() {
        assert_eq!(requested(&document, cx), [address], "{document}");
    }
}

/// Draws `document` on a thread with a 1 MB stack, as the main thread has on Windows.
fn draws(document: String) {
    let drawing = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let mut cx = TestAppContext::single();
            Document::open(&document, &mut cx);
        });
    drawing.unwrap().join().unwrap();
}

/// A debug build takes several times as much stack.
const STACK: usize = if cfg!(debug_assertions) {
    8 << 20
} else {
    1 << 20
};

/// A document can nest as deep as it's long, and the stack stays small.
#[test]
fn a_deep_document_draws() {
    let depth = 3_000;
    for level in [
        ">", "- ", "1. ", "> - ", "*a **b ", "_a __b ", "[", "![", "~~a ",
    ] {
        draws(format!("{} x", level.repeat(depth)));
    }
    let nested = |open: &str, close: &str| {
        draws(format!("{}x{}", open.repeat(depth), close.repeat(depth)));
    };
    nested("*a **b ", " b** a*");
    nested("$*", "*$");
    nested("<blockquote>", "</blockquote>");
    nested("<ul><li>", "</li></ul>");
    nested("<div>", "</div>");
    nested("text <b><i>", "</i></b>");
    nested("text <span>", "</span>");
    nested("<table><tr><td>", "</td></tr></table>");
}

/// What's deeper than the limit still shows.
#[gpui::test]
fn a_deep_document_keeps_its_text(cx: &mut TestAppContext) {
    let text = |document: &str, cx: &mut TestAppContext| {
        cx.update(crate::init);
        let state = cx.new(|cx| TextViewState::markdown(document, cx));
        cx.run_until_parked();
        state.read_with(cx, |state, _| state.rendered_text().as_str().to_owned())
    };
    let quotes = format!("{} *deep* **text**\n\nAfter", ">".repeat(90));
    assert_eq!(
        text(&quotes, cx).split_whitespace().collect::<Vec<_>>(),
        ["deep", "text", "After"]
    );
    // Past a hundred in one line, they're text.
    let more = format!("{} deep", ">".repeat(500));
    let expected = format!("{} deep", ">".repeat(400));
    assert_eq!(text(&more, cx).trim(), expected);
    let html = format!("{}deep{}", "<div>".repeat(500), "</div>".repeat(500));
    assert_eq!(text(&html, cx).trim(), "deep");
}

/// Marks that are opened and never closed take no longer than other text.
#[test]
fn a_long_document_is_read_soon() {
    let documents = [
        format!("{}x{}", "*a **b ".repeat(20_000), " b** a*".repeat(20_000)),
        "a <!-- ".repeat(20_000),
        "a <? ".repeat(20_000),
        "a <![CDATA[ ".repeat(20_000),
        "a <!x ".repeat(20_000),
        "> - ".repeat(20_000),
        "- a *b **c <!-- d\n".repeat(5_000),
        format!("${}$", "*a **b <!-- ".repeat(5_000)),
    ];
    for document in documents {
        let start = std::time::Instant::now();
        let mut cx = super::node::NodeContext::default();
        super::format::markdown::parse(&document, &mut cx).unwrap();
        let seconds = start.elapsed().as_secs_f64();
        assert!(seconds < 20., "{}…: {seconds} s", &document[..20]);
    }
}
