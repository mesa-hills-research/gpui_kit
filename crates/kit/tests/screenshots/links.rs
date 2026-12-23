use super::*;

/// The pointer rests on a link.
struct Links(Entity<TextViewState>);

impl Render for Links {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx).child(TextView::new(&self.0))
    }
}

fn hovered_link(name: &str, mode: ThemeMode, target: &str) {
    let mut app = app(mode);
    app.update(|cx| cx.set_reduce_motion(true));
    let markdown = format!("Read the [release notes]({target}) before you update.");
    let window = open(&mut app, (440., 130.), SCALE, |_, cx| {
        Links(cx.new(|cx| TextViewState::markdown(&markdown, cx)))
    });
    app.run_until_parked();
    act(&mut app, window, |window, cx| {
        window.dispatch_event(
            sitka_gpui::MouseMoveEvent {
                position: sitka_gpui::point(px(120.), px(26.)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }
            .to_platform_input(),
            cx,
        );
    });
    app.run_until_parked();
    app.advance_clock(Duration::from_secs(2));
    goldens().assert(name, &app.capture(window).unwrap());
}

#[test]
fn a_link_shows_where_it_leads() {
    let target = "https://example.com/notes/2.0";
    hovered_link("link-target", ThemeMode::Light, target);
    hovered_link("link-target-dark", ThemeMode::Dark, target);
}

/// A long address wraps, and loses the middle of its path.
#[test]
fn a_long_link_shows_whose_it_is() {
    let target = format!(
        "https://downloads.example.com/releases/{}/notes.html",
        "2.0/archive/".repeat(20)
    );
    hovered_link("link-target-long", ThemeMode::Light, &target);
}

/// Images that aren't loaded, alone, in a text, and in a table.
#[test]
fn an_image_that_is_not_loaded_is_text() {
    let markdown = "![Sales by month, with a dip in March](https://example.com/chart.png)\n\n\
        By ![Ada](https://example.com/ada.png) and [![Build](https://example.com/b.svg)](https://example.com). \
        Run `make` first.\n\n| Name | Photo |\n| - | - |\n| Ada | ![](https://example.com/ada.png) |";
    for (name, mode) in [
        ("image-not-loaded", ThemeMode::Light),
        ("image-not-loaded-dark", ThemeMode::Dark),
    ] {
        let mut app = app(mode);
        let window = open(&mut app, (440., 180.), SCALE, |_, cx| {
            Links(cx.new(|cx| TextViewState::markdown(markdown, cx)))
        });
        app.run_until_parked();
        goldens().assert(name, &app.capture(window).unwrap());
    }
}
