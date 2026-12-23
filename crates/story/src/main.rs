use gpui_component_story::{Gallery, create_new_window, init};
use sitka_gpui::assets::AllAssets;

fn main() {
    let app = sitka_gpui::application().with_assets(AllAssets);

    // Parse `cargo run -- <story_name>`
    let name = std::env::args().nth(1);

    app.run(move |cx| {
        init(cx);
        // Windows requires an app identity for system notifications. macOS
        // shows them only for bundled `.app` applications.
        cx.set_app_identity("com.longbridge.gpui-component.story", "GPUI Component");
        cx.activate(true);

        create_new_window(
            "GPUI Component",
            move |window, cx| Gallery::view(name.as_deref(), window, cx),
            cx,
        );
    });
}
