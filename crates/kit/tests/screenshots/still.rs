use super::*;
use sitka_gpui::component::Size;

/// What shows that something is loading, in a window without motion.
struct Loading;

impl Render for Loading {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx)
            .child(Progress::new("bar").loading(true).loading_delay(false))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        ProgressCircle::new("small")
                            .loading(true)
                            .loading_delay(false),
                    )
                    .child(
                        ProgressCircle::new("large")
                            .loading(true)
                            .loading_delay(false)
                            .with_size(Size::Size(px(48.))),
                    ),
            )
    }
}

/// With reduced motion, a still part of the bar and of the ring says that it's not at 0%.
#[test]
fn loading_without_motion() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (160., 88.), SCALE, |_, _| Loading);
    goldens().assert("loading-still", &app.capture(window).unwrap());
}
