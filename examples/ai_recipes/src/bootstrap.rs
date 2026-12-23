use sitka_gpui::{
    AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, Window,
    WindowOptions, div,
};

pub fn run() {
    sitka_gpui::application()
        .with_assets(sitka_gpui::assets::Assets)
        .run(|cx| {
            sitka_gpui::init(cx);
            // The window's root view is a `Root` wrapping the view, which
            // renders dialogs, sheets, and notifications above it.
            sitka_gpui::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| BootstrapView)
            })
            .expect("failed to open window");
        });
}

struct BootstrapView;

impl Render for BootstrapView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child("My application")
    }
}
