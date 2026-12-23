use super::*;
use sitka_gpui::component::{
    IndexPath,
    button::Button,
    list::{List, ListDelegate, ListItem, ListState},
};
use sitka_gpui::{Focusable as _, Task};

/// Folders, each with a button in its row.
struct Folders {
    log: Log,
    current: Option<IndexPath>,
}

impl ListDelegate for Folders {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        2
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let log = self.log.clone();
        Some(
            ListItem::new(ix.row).child(
                Button::new(("share", ix.row))
                    .label("Share")
                    .on_click(move |_, _, _| say(&log, "share")),
            ),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.current = ix;
    }

    fn confirm(&mut self, _: bool, _: &mut Window, _: &mut Context<ListState<Self>>) {
        say(&self.log, "open");
    }
}

#[sitka_gpui::test]
fn enter_on_a_button_in_a_list_presses_the_button(cx: &mut TestAppContext) {
    let log = Log::default();
    let window = open_with(cx, |window, cx| {
        let folders = Folders {
            log: log.clone(),
            current: None,
        };
        let list = cx.new(|cx| ListState::new(folders, window, cx));
        list.update(cx, |list, cx| list.focus(window, cx));
        move |_, _| div().size(px(200.)).child(List::new(&list))
    });
    press(cx, window, &["down", "enter"]);
    assert_eq!(*log.borrow(), ["open"]);

    press(cx, window, &["tab", "enter"]);
    assert_eq!(*log.borrow(), ["open", "share"]);
}

/// A search that takes a while. Until it's done, the list shows the rows from before.
struct Fetched {
    log: Log,
    rows: Vec<(&'static str, bool)>,
    current: Option<IndexPath>,
}

impl ListDelegate for Fetched {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.rows.len()
    }

    fn is_item_enabled(&self, ix: IndexPath, _: &App) -> bool {
        self.rows[ix.row].1
    }

    fn perform_search(
        &mut self,
        _: &str,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        cx.spawn(async move |list, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            _ = list.update(cx, |list, cx| {
                list.delegate_mut().rows = vec![("match", true)];
                cx.notify();
            });
        })
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        Some(ListItem::new(ix.row).child(self.rows.get(ix.row)?.0))
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.current = ix;
    }

    fn confirm(&mut self, _: bool, _: &mut Window, _: &mut Context<ListState<Self>>) {
        if let Some(ix) = self.current {
            say(&self.log, self.rows[ix.row].0);
        }
    }
}

#[sitka_gpui::test]
fn a_search_highlights_a_row_of_what_it_found(cx: &mut TestAppContext) {
    let log = Log::default();
    let window = open_with(cx, |window, cx| {
        let rows = Fetched {
            log: log.clone(),
            rows: vec![("off", false), ("on", true)],
            current: None,
        };
        let list = cx.new(|cx| ListState::new(rows, window, cx).searchable(true));
        list.update(cx, |list, cx| list.focus(window, cx));
        move |_, _| div().size(px(200.)).child(List::new(&list))
    });
    cx.update_window(window, |_, window, cx| window.input("m", cx))
        .unwrap();
    settle(cx, window);
    press(cx, window, &["enter"]);
    assert_eq!(*log.borrow(), ["match"]);
}

/// Tab goes to a list, to its search field if it has one, and to a list that says otherwise it doesn't.
#[sitka_gpui::test]
fn tab_reaches_a_list(cx: &mut TestAppContext) {
    for (searchable, selectable, tab_stop, reached) in [
        (false, true, true, true),
        (false, true, false, false),
        (false, false, true, false),
        (true, true, false, true),
    ] {
        let mut focus = None;
        let window = open_with(cx, |window, cx| {
            let rows = Fetched {
                log: Log::default(),
                rows: vec![("one", true)],
                current: None,
            };
            let list = cx.new(|cx| {
                ListState::new(rows, window, cx)
                    .searchable(searchable)
                    .selectable(selectable)
            });
            focus = Some(list.focus_handle(cx));
            move |_, _| {
                let list = List::new(&list).tab_stop(tab_stop);
                div().size(px(200.)).child(list)
            }
        });
        press(cx, window, &["tab"]);
        let is_focused = cx
            .update_window(window, |_, window, _| focus.unwrap().is_focused(window))
            .unwrap();
        let case = format!("search: {searchable}, selects: {selectable}, stop: {tab_stop}");
        assert_eq!(is_focused, reached, "{case}");
    }
}
