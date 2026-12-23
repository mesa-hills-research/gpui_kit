use sitka_gpui::component::button::*;
use sitka_gpui::component::*;
use sitka_gpui::*;

pub struct Example;
impl Render for Example {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .gap_2()
            .size_full()
            .items_center()
            .justify_center()
            .child("Hello, World!")
            .child(
                Button::new("ok")
                    .primary()
                    .label("Let's Go!")
                    .on_click(|_, _, _| println!("Clicked!")),
            )
    }
}

fn main() {
    sitka_gpui::application().run(move |cx| {
        // This must be called before using any GPUI Component features.
        sitka_gpui::init(cx);

        // Opens a window with a `Root` wrapping the view, so dialogs, sheets,
        // notifications, and menus work in it.
        sitka_gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Example))
            .expect("Failed to open window");
    });
}
