//! The handle between two panels.
use super::*;
use sitka_gpui::component::resizable::{h_resizable, resizable_panel, v_resizable};

struct Panels;

impl Render for Panels {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = |text: &'static str| resizable_panel().child(div().p_2().child(text));
        page(cx).child(
            div()
                .size_full()
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    h_resizable("across").child(panel("Files")).child(
                        v_resizable("down")
                            .child(panel("Editor"))
                            .child(panel("Terminal")),
                    ),
                ),
        )
    }
}

/// A key brings the focus to a line, which gets thicker. The arrows move it.
#[test]
fn a_handle_shows_the_focus() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (400., 280.), SCALE, |_, _| Panels);
    for _ in 0..3 {
        app.capture(window).unwrap();
    }
    act(&mut app, window, |window, cx| window.press("tab", cx));
    app.run_until_parked();
    goldens().assert("resizable-focus", &app.capture(window).unwrap());
    act(&mut app, window, |window, cx| window.press("tab", cx));
    app.run_until_parked();
    app.capture(window).unwrap();
    act(&mut app, window, |window, cx| window.press("down", cx));
    app.run_until_parked();
    app.capture(window).unwrap();
    goldens().assert("resizable-focus-down", &app.capture(window).unwrap());
}
