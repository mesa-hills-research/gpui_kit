use super::*;
use sitka_gpui::component::{
    IndexPath, WindowExt as _,
    button::Button,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
};
use sitka_gpui::{Entity, SharedString};

#[derive(Clone)]
struct Choice(&'static str, bool);

impl SearchableListItem for Choice {
    type Value = &'static str;

    fn title(&self) -> SharedString {
        self.0.into()
    }
    fn value(&self) -> &Self::Value {
        &self.0
    }
    fn disabled(&self) -> bool {
        self.1
    }
}

type Choices = SelectState<SearchableVec<Choice>>;

/// "High contrast" and "Off" are disabled.
fn choices(
    chosen: Option<usize>,
    searchable: bool,
    log: &Log,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Choices> {
    let items = SearchableVec::new(vec![
        Choice("Off", true),
        Choice("Light", false),
        Choice("High contrast", true),
        Choice("Dark blue", false),
    ]);
    let state = cx.new(|cx| {
        SelectState::new(items, chosen.map(IndexPath::new), window, cx).searchable(searchable)
    });
    let log = log.clone();
    cx.subscribe(&state, move |_, event: &SelectEvent<_>, _| {
        let SelectEvent::Confirm(value) = event;
        say(&log, value.unwrap_or("nothing"));
    })
    .detach();
    state
}

/// Opens a window with a select in it.
fn open_select(
    cx: &mut TestAppContext,
    searchable: bool,
    chosen: Option<usize>,
) -> (AnyWindowHandle, Log) {
    let log = Log::default();
    let window = open_with(cx, |window, cx| {
        let state = choices(chosen, searchable, &log, window, cx);
        move |_, _| div().w(px(200.)).child(Select::new(&state).id("theme"))
    });
    (window, log)
}

fn is_expanded(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, _| {
        window.find("theme").expanded() == Some(true)
    })
    .unwrap()
}

fn click_row(cx: &mut TestAppContext, window: AnyWindowHandle, row: usize) {
    cx.update_window(window, |_, window, cx| {
        window.within("theme").click(
            SharedString::from(format!("list-item-{}", IndexPath::new(row))),
            cx,
        );
    })
    .unwrap();
    settle(cx, window);
}

#[sitka_gpui::test]
fn the_arrow_keys_pass_over_disabled_options(cx: &mut TestAppContext) {
    for (keys, expected) in [
        // From the first enabled option, over "High contrast".
        (&["down", "enter"][..], "Dark blue"),
        // Past the end and over "Off".
        (&["down", "down", "enter"][..], "Light"),
        (&["up", "enter"][..], "Dark blue"),
        (&["up", "up", "enter"][..], "Light"),
    ] {
        let (window, log) = open_select(cx, false, Some(1));
        press(cx, window, &["tab", "enter"]);
        press(cx, window, keys);
        assert_eq!(*log.borrow(), [expected], "{keys:?}");
    }

    // With nothing chosen, the first key goes to the first enabled option.
    let (window, log) = open_select(cx, false, None);
    press(cx, window, &["tab", "enter", "down", "enter"]);
    assert_eq!(*log.borrow(), ["Light"]);
}

#[sitka_gpui::test]
fn a_disabled_option_cant_be_chosen(cx: &mut TestAppContext) {
    // The value was set by the application and is disabled now.
    let (window, log) = open_select(cx, false, Some(2));
    press(cx, window, &["tab", "enter", "enter"]);
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    assert!(is_expanded(cx, window));

    let (window, log) = open_select(cx, false, Some(1));
    press(cx, window, &["tab", "enter"]);
    click_row(cx, window, 2);
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    assert!(is_expanded(cx, window));
    click_row(cx, window, 3);
    assert_eq!(*log.borrow(), ["Dark blue"]);
}

/// A search highlights its first match that can be chosen.
#[sitka_gpui::test]
fn a_search_starts_at_an_enabled_option(cx: &mut TestAppContext) {
    let (window, log) = open_select(cx, true, None);
    press(cx, window, &["tab", "enter"]);
    cx.update_window(window, |_, window, cx| window.input("a", cx))
        .unwrap();
    settle(cx, window);
    press(cx, window, &["enter"]);
    assert_eq!(*log.borrow(), ["Dark blue"]);
}

/// The key that opens a select stops there. A dialog around it stays as it is.
#[sitka_gpui::test]
fn the_key_that_opens_a_select_doesnt_reach_the_dialog(cx: &mut TestAppContext) {
    for key in ["enter", "secondary-enter", "space", "down", "up"] {
        let log = Log::default();
        let window = open(cx, |_, _| div().size_full());
        cx.update_window(window, |_, window, cx| {
            let state = choices(Some(1), false, &log, window, cx);
            let log = log.clone();
            window.open_dialog(cx, move |dialog, _, _| {
                let ok = log.clone();
                dialog
                    .title("New window")
                    .close_button(false)
                    .on_ok(move |_, _, _| {
                        say(&ok, "confirm");
                        true
                    })
                    .child(Select::new(&state).id("theme"))
            });
        })
        .unwrap();
        settle(cx, window);
        press(cx, window, &["tab", key]);

        assert!(log.borrow().is_empty(), "{key}: {:?}", log.borrow());
        cx.update_window(window, |_, window, _| {
            let dialog = window.within("dialog");
            assert_eq!(dialog.find("theme").expanded(), Some(true), "{key}");
        })
        .unwrap();

        // Enter chooses, and still leaves the dialog alone.
        press(cx, window, &["enter"]);
        assert!(!log.borrow().contains(&"confirm"), "{key}");
    }
}

/// Space is a letter in the search field.
#[sitka_gpui::test]
fn space_in_the_search_field_types(cx: &mut TestAppContext) {
    let (window, log) = open_select(cx, true, None);
    press(cx, window, &["tab", "space"]);
    assert!(is_expanded(cx, window));
    cx.update_window(window, |_, window, cx| window.input("k b", cx))
        .unwrap();
    settle(cx, window);
    press(cx, window, &["enter"]);
    assert_eq!(*log.borrow(), ["Dark blue"]);
}

#[sitka_gpui::test]
fn a_held_enter_opens_the_list_or_chooses_once(cx: &mut TestAppContext) {
    let (window, log) = open_select(cx, false, Some(1));
    press(cx, window, &["tab"]);
    hold(cx, window, "enter");
    assert!(is_expanded(cx, window));
    assert!(log.borrow().is_empty());

    press(cx, window, &["down"]);
    hold(cx, window, "enter");
    assert!(!is_expanded(cx, window));
    assert_eq!(*log.borrow(), ["Dark blue"]);
}

/// The control keeps the chosen option while the arrow keys go through the others.
#[sitka_gpui::test]
fn the_control_shows_the_chosen_option_until_another_is_chosen(cx: &mut TestAppContext) {
    let shown = |cx: &mut TestAppContext, keys: &[&str]| {
        let (window, _) = open_select(cx, false, Some(1));
        press(cx, window, keys);
        cx.update_window(window, |_, window, _| window.painted_text())
            .unwrap()
            .into_iter()
            .filter(|run| run.text == "Light")
            .count()
    };
    let closed = shown(cx, &["tab"]);
    let highlighted_another = shown(cx, &["tab", "enter", "down"]);
    // Once in the control, and once in the list.
    assert_eq!((closed, highlighted_another), (1, 2));
}

/// Tab goes on from the control and closes the list.
#[sitka_gpui::test]
fn tab_leaves_an_open_list(cx: &mut TestAppContext) {
    for searchable in [false, true] {
        for (key, next) in [("tab", "after"), ("shift-tab", "before")] {
            let log = Log::default();
            let window = open_with(cx, |window, cx| {
                let state = choices(Some(1), searchable, &log, window, cx);
                move |_, _| {
                    let button = |id: &'static str| Button::new(id).label(id);
                    div()
                        .w(px(200.))
                        .child(button("before"))
                        .child(Select::new(&state).id("theme"))
                        .child(button("after"))
                }
            });
            press(cx, window, &["tab", "tab", "enter", "down"]);
            assert!(is_expanded(cx, window));
            press(cx, window, &[key]);
            assert!(!is_expanded(cx, window), "{key}");
            assert!(log.borrow().is_empty(), "{key}: {:?}", log.borrow());
            let focused = cx.update_window(window, |_, window, _| window.find(next).focused());
            assert_eq!(focused.unwrap(), Some(true), "{key}");
        }
    }
}
