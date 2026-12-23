use sitka_gpui::component::{
    TitleBar,
    button::{Button, ButtonVariants},
    h_flex, v_flex,
};
use sitka_gpui::*;

pub struct Example;
impl Render for Example {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(
                // Render custom title bar on top of Root view.
                TitleBar::new().child(
                    h_flex()
                        .w_full()
                        .pr_2()
                        .justify_between()
                        .child("App with Custom title bar")
                        .child("Right Item"),
                ),
            )
            .child(
                div()
                    .id("window-body")
                    .p_5()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child("Hello, World!")
                    .child(
                        Button::new("ok")
                            .primary()
                            .label("Let's Go!")
                            .on_click(|_, _, _| println!("Clicked!")),
                    ),
            )
    }
}

fn main() {
    let app = sitka_gpui::application().with_assets(sitka_gpui::assets::Assets);

    app.run(move |cx| {
        sitka_gpui::init(cx);

        // Setup GPUI to use custom title bar
        let window_options = TitleBar::window_options();

        sitka_gpui::open_window(window_options, cx, |_, cx| cx.new(|_| Example))
            .expect("Failed to open window");
    });
}
