//! Links in a document. The pointer and a screen reader learn where they lead.

mod common;

use std::time::Duration;

use sitka_gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton, MouseDownEvent, Pixels,
    Point, Render, TestAppContext, VisualTestContext, Window, WindowHandle,
    base::Root,
    component::{
        WindowExt as _,
        text::{TextView, TextViewState},
    },
    div, point,
    prelude::*,
    px, size,
    test::TestWindowExt as _,
};

const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

struct Document {
    text: Entity<TextViewState>,
    names_targets: bool,
}

impl Render for Document {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = TextView::new(&self.text);
        div().size_full().p_4().child(match self.names_targets {
            true => text.link_target(|url| {
                url.strip_prefix("message:")
                    .map(|name| format!("Message {name}").into())
            }),
            false => text,
        })
    }
}

struct Page {
    window: WindowHandle<Root>,
    document: Entity<Document>,
    cx: VisualTestContext,
}

impl Page {
    fn open(markdown: &str, cx: &mut TestAppContext) -> Self {
        cx.update(|cx| {
            sitka_gpui::init(cx);
            cx.set_reduce_motion(true);
        });
        let (window, document) =
            common::open_window(cx, Some(size(px(400.), px(300.))), |_, cx| {
                cx.new(|cx| Document {
                    text: cx.new(|cx| TextViewState::markdown(markdown, cx)),
                    names_targets: false,
                })
            });
        let cx = VisualTestContext::from_window(window.into(), cx);
        let mut page = Self {
            window,
            document,
            cx,
        };
        page.wait(100);
        page
    }

    fn wait(&mut self, ms: u64) {
        for _ in 0..ms / 50 {
            self.cx.executor().advance_clock(Duration::from_millis(50));
            self.cx.run_until_parked();
            self.cx
                .update_window(self.window.into(), |_, window, cx| window.render_frame(cx))
                .unwrap();
        }
    }

    fn move_to(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, None, Modifiers::default());
        self.wait(50);
    }

    fn rest_on(&mut self, position: Point<Pixels>) {
        self.move_to(position);
        self.wait(600);
    }

    fn tooltip_width(&mut self) -> Option<Pixels> {
        self.cx
            .debug_bounds("tooltip")
            .map(|bounds| bounds.size.width)
    }

    fn has_tooltip(&mut self) -> bool {
        self.tooltip_width().is_some()
    }

    fn set_text(&mut self, markdown: &str) {
        let text = self
            .document
            .read_with(&self.cx, |document, _| document.text.clone());
        text.update(&mut self.cx, |text, cx| text.set_text(markdown, cx));
        self.wait(50);
    }
}

/// The start of the first line of the document.
const START: Point<Pixels> = point(px(22.), px(26.));
/// A place without text.
const EMPTY: Point<Pixels> = point(px(390.), px(290.));

#[sitka_gpui::test]
fn a_link_shows_where_it_leads(cx: &mut TestAppContext) {
    let mut page = Page::open("[Release notes](https://example.com/notes) for 2.0", cx);
    page.move_to(START);
    page.wait(400);
    assert!(!page.has_tooltip(), "only after a rest");
    page.wait(200);
    assert!(page.has_tooltip());

    page.move_to(START + point(px(10.), px(0.)));
    assert!(page.has_tooltip(), "moving on the link keeps it");
    // The plain text beside the link, in the same paragraph.
    page.move_to(START + point(px(130.), px(0.)));
    page.wait(500);
    assert!(!page.has_tooltip());

    page.rest_on(START);
    assert!(page.has_tooltip());
    page.move_to(EMPTY);
    page.wait(500);
    assert!(!page.has_tooltip(), "outside the text");
}

#[sitka_gpui::test]
fn a_link_with_its_own_address_as_text_shows_nothing(cx: &mut TestAppContext) {
    for markdown in [
        "<https://example.com/notes>",
        "[example.com](https://example.com/)",
        "[Below](#notes)",
        "Plain text",
    ] {
        let mut page = Page::open(markdown, cx);
        page.rest_on(START);
        assert!(!page.has_tooltip(), "{markdown}");
    }
    let mut page = Page::open("[https://shop.example](https://other.example)", cx);
    page.rest_on(START);
    assert!(page.has_tooltip());
}

/// Code, an image, and a definition elsewhere in the document each take another way to the screen.
#[sitka_gpui::test]
fn every_kind_of_link_shows_where_it_leads(cx: &mut TestAppContext) {
    let image = format!("[![](data:image/png;base64,{RED_PNG})](https://example.com)");
    for markdown in [
        "[Run `make`](https://example.com) first",
        "[**Bold** and plain](https://example.com)",
        "[Release notes][notes]\n\n[notes]: https://example.com",
        "# [Release notes](https://example.com)",
        "<p><a href=\"https://example.com\">Release notes</a></p>",
        &image,
    ] {
        let mut page = Page::open(markdown, cx);
        let at = match markdown == image {
            // One pixel, at the corner of the document.
            true => point(px(16.5), px(16.5)),
            false => START,
        };
        page.rest_on(at);
        assert!(page.has_tooltip(), "{markdown}");
    }
}

/// An image that isn't loaded is a link to it, or the link around it, named by what the document says about it.
#[sitka_gpui::test]
fn an_image_that_is_not_loaded_is_a_link(cx: &mut TestAppContext) {
    for (markdown, opened, copied) in [
        // Nothing can load it, and nothing opens it.
        ("![Chart](images/chart.png)", None, "Chart"),
        (
            "![Chart](https://example.com/chart.png)",
            Some("https://example.com/chart.png"),
            "Chart",
        ),
        (
            "![Chart](https://example.com/chart.png) of 2026",
            Some("https://example.com/chart.png"),
            "Chart of 2026",
        ),
        (
            "[![Build](https://example.com/badge.svg)](https://example.com/runs)",
            Some("https://example.com/runs"),
            "Build",
        ),
        (
            "![](https://example.com/a/logo.png?size=2)",
            Some("https://example.com/a/logo.png?size=2"),
            "logo.png",
        ),
    ] {
        let mut page = Page::open(markdown, cx);
        page.rest_on(START);
        assert_eq!(page.has_tooltip(), opened.is_some(), "{markdown}");
        page.cx.simulate_click(START, Modifiers::default());
        assert_eq!(page.cx.opened_url().as_deref(), opened, "{markdown}");

        let modifiers = Modifiers::default();
        let start = point(px(16.), START.y);
        page.cx
            .simulate_mouse_down(start, MouseButton::Left, modifiers);
        page.cx
            .simulate_mouse_move(EMPTY, MouseButton::Left, modifiers);
        page.cx
            .simulate_mouse_up(EMPTY, MouseButton::Left, modifiers);
        page.wait(50);
        let text = page.document.read_with(&page.cx, |document, cx| {
            document.text.read(cx).selected_text()
        });
        assert_eq!(text.trim(), copied, "{markdown}");
    }
}

/// The first definition of a name counts, wherever it is, and an unfinished one is read again.
#[sitka_gpui::test]
fn a_link_opens_its_definition(cx: &mut TestAppContext) {
    let opened = |page: &mut Page| {
        page.cx.simulate_click(START, Modifiers::default());
        page.cx.opened_url()
    };
    let text = "[Notes][n]\n\n[n]: https://example.com/a\n\n[n]: https://example.com/b";
    let mut page = Page::open(text, cx);
    assert_eq!(opened(&mut page).as_deref(), Some("https://example.com/a"));

    let mut page = Page::open("[Notes][n]\n\n[n]: https://exam", cx);
    let text = page
        .document
        .read_with(&page.cx, |document, _| document.text.clone());
    for more in [
        "ple.com",
        "/notes\n\n",
        "More.\n\n[n]: https://example.com/b",
    ] {
        text.update(&mut page.cx, |text, cx| text.push_str(more, cx));
        page.wait(200);
    }
    assert_eq!(
        opened(&mut page).as_deref(),
        Some("https://example.com/notes")
    );

    page.set_text("[Notes][n]\n\n[n]: https://example.com/c");
    assert_eq!(opened(&mut page).as_deref(), Some("https://example.com/c"));
}

/// The whole of a link has one tooltip, also where a part of it is bold.
#[sitka_gpui::test]
fn a_tooltip_stays_on_all_of_a_link(cx: &mut TestAppContext) {
    let mut page = Page::open("[**Bold** and plain](https://example.com)", cx);
    page.rest_on(START);
    let first = page.cx.debug_bounds("tooltip").unwrap();
    page.move_to(START + point(px(60.), px(0.)));
    assert_eq!(page.cx.debug_bounds("tooltip"), Some(first));
}

#[sitka_gpui::test]
fn a_press_or_another_text_ends_the_tooltip(cx: &mut TestAppContext) {
    let markdown = "[Release notes](https://example.com/notes)";
    let mut page = Page::open(markdown, cx);
    page.rest_on(START);
    page.cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: START,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    page.wait(50);
    assert!(!page.has_tooltip());

    let mut page = Page::open(markdown, cx);
    page.rest_on(START);
    assert!(page.has_tooltip());
    page.set_text("No links anymore");
    page.wait(50);
    assert!(!page.has_tooltip());

    let mut page = Page::open(markdown, cx);
    page.rest_on(START);
    assert!(page.has_tooltip());
    page.cx
        .update(|window, cx| window.open_dialog(cx, |dialog, _, _| dialog.title("Update")));
    page.wait(600);
    assert!(!page.has_tooltip());
}

/// A reply that's still written is parsed again and again.
#[sitka_gpui::test]
fn a_tooltip_stays_while_the_text_grows(cx: &mut TestAppContext) {
    let mut page = Page::open("See [Release notes](https://example.com)", cx);
    let link = START + point(px(40.), px(0.));
    page.rest_on(link);
    assert!(page.has_tooltip());
    page.set_text("See [Release notes](https://example.com) for more");
    page.wait(500);
    assert!(page.has_tooltip());
}

#[sitka_gpui::test]
fn an_application_says_where_its_own_links_lead(cx: &mut TestAppContext) {
    let mut page = Page::open("[a](message:7) and [b](other:7)", cx);
    page.document
        .update(&mut page.cx, |document, _| document.names_targets = true);
    page.wait(50);
    page.rest_on(START);
    assert!(page.has_tooltip());
    page.move_to(EMPTY);
    page.wait(500);
    page.rest_on(START + point(px(43.), px(0.)));
    assert!(!page.has_tooltip());
}
