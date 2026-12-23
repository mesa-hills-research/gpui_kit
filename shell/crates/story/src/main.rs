//! Runs the Shell story in its own window. Keeping it in the shell workspace
//! keeps Git dependencies out of the gallery's workspace.

use gpui_component_story::{StoryContainer, create_new_window, init};
use sitka_gpui::assets::AllAssets;

mod shell_story;

fn main() {
    sitka_gpui::application().with_assets(AllAssets).run(|cx| {
        init(cx);
        cx.activate(true);
        create_new_window(
            "GPUI Shell",
            |window, cx| StoryContainer::panel::<shell_story::ShellStory>(window, cx),
            cx,
        );
    });
}
