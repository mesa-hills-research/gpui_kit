//! A List where several items can be chosen.
use super::*;

struct Mail;

impl ListDelegate for Mail {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        6
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let item = ListItem::new("mail").child(format!("Message {}", ix.row + 1));
        Some(item.disabled(ix.row == 4))
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }

    fn item_key(&self, ix: IndexPath, _: &App) -> Option<SharedString> {
        Some(ix.row.to_string().into())
    }
}

struct Inbox(Entity<ListState<Mail>>);

impl Render for Inbox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx).child(List::new(&self.0).checkboxes(true))
    }
}

/// The chosen items are checked and filled, a disabled one too, and the one that the keys are at has an
/// outline.
#[test]
fn chosen_items_are_checked() {
    for (mode, name) in [
        (ThemeMode::Light, "list-choice"),
        (ThemeMode::Dark, "list-choice-dark"),
    ] {
        let mut app = app(mode);
        app.update(|cx| cx.set_reduce_motion(true));
        let window = open(&mut app, (280., 250.), SCALE, |window, cx| {
            let list = cx.new(|cx| ListState::new(Mail, window, cx).multiple(true));
            list.update(cx, |list, cx| {
                list.set_chosen_keys(["1", "2", "4"], cx);
                list.set_selected_index(Some(IndexPath::new(3)), window, cx);
            });
            Inbox(list)
        });
        app.capture(window).unwrap();
        goldens().assert(name, &app.capture(window).unwrap());
    }
}

/// Tab reaches a List, and while no item is selected the list itself shows the focus.
#[test]
fn a_list_without_a_selected_item_shows_the_focus() {
    for (mode, name) in [
        (ThemeMode::Light, "list-focus"),
        (ThemeMode::Dark, "list-focus-dark"),
    ] {
        let mut app = app(mode);
        app.update(|cx| cx.set_reduce_motion(true));
        let window = open(&mut app, (280., 250.), SCALE, |window, cx| {
            Inbox(cx.new(|cx| ListState::new(Mail, window, cx)))
        });
        app.capture(window).unwrap();
        act(&mut app, window, |window, cx| window.press("tab", cx));
        app.run_until_parked();
        goldens().assert(name, &app.capture(window).unwrap());
    }
}
