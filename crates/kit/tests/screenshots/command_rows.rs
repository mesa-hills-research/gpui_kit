//! The rows of a Command on screens of different scales.
use super::*;
use sitka_gpui::component::command::{Command, CommandItem, CommandState};
use sitka_gpui::{Role, base::test_support::snapshots};

struct Palette(Entity<CommandState>);

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items = ["New file", "Find in files", "Settings"];
        page(cx)
            .child(Command::new(&self.0).items(items.map(|label| CommandItem::new().label(label))))
    }
}

/// Heights are rounded to the pixels of the screen. In a window that moves to another one, the rows would
/// lie over each other by a part of a pixel, or stand apart.
#[test]
fn rows_are_measured_again_on_another_screen() {
    for scale in [1., 1.25, 1.5, 2., 3.] {
        let mut app = app(ThemeMode::Light);
        // The window is drawn once at another scale before it gets this one.
        let window = open(&mut app, (300., 200.), scale, |window, cx| {
            Palette(cx.new(|cx| CommandState::new(window, cx)))
        });
        for _ in 0..3 {
            app.capture(window).unwrap();
        }
        act(&mut app, window, |window, _| {
            let mut rows = snapshots(window);
            rows.retain(|row| row.role() == Some(Role::ListBoxOption));
            rows.sort_by_key(|row| row.bounds().top());
            assert_eq!(rows.len(), 3);
            for pair in rows.windows(2) {
                let gap = pair[1].bounds().top() - pair[0].bounds().bottom();
                assert!(gap.abs() < px(0.01), "{gap:?} at {scale}x");
            }
        });
    }
}
