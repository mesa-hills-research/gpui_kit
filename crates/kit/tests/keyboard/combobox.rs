use super::*;
use sitka_gpui::component::{
    IndexPath,
    button::Button,
    combobox::{Combobox, ComboboxEvent, ComboboxState},
    input::{Input, InputState},
    searchable_list::SearchableVec,
};
use sitka_gpui::{Entity, SharedString, test::TestSupportExt as _};

type Themes = ComboboxState<SearchableVec<&'static str>>;

const THEMES: [&str; 4] = ["Same as the system", "Light", "Dark", "High contrast"];

/// Opens a window with a combobox of [`THEMES`] in it. The log has the values that are chosen after
/// each change, and "closed" when the list closes.
fn open_combobox(
    cx: &mut TestAppContext,
    chosen: &[usize],
    multiple: bool,
) -> (AnyWindowHandle, Entity<Themes>, Rc<RefCell<Vec<String>>>) {
    let log = Rc::<RefCell<Vec<String>>>::default();
    let chosen = chosen.iter().copied().map(IndexPath::new).collect();
    let mut made = None;
    let window = open_with(cx, |window, cx| {
        let state = cx.new(|cx| {
            ComboboxState::new(SearchableVec::new(THEMES.to_vec()), chosen, window, cx)
                .multiple(multiple)
                .searchable(true)
        });
        made = Some(state.clone());
        let log = log.clone();
        cx.subscribe(&state, move |_, event: &ComboboxEvent<_>, _| {
            log.borrow_mut().push(match event {
                ComboboxEvent::Change(values) => values.join(" + "),
                ComboboxEvent::Confirm(_) => "closed".into(),
            });
        })
        .detach();
        move |_, _| {
            let button = |id: &'static str| Button::new(id).label(id);
            div()
                .w(px(200.))
                .child(button("before"))
                .child(Combobox::new(&state))
                .child(button("after"))
        }
    });
    (window, made.unwrap(), log)
}

fn type_text(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .unwrap();
    settle(cx, window);
}

fn is_open(cx: &mut TestAppContext, window: AnyWindowHandle, state: &Entity<Themes>) -> bool {
    cx.update_window(window, |_, window, _| {
        window
            .find(("multi-combo-box", state.entity_id()))
            .expanded()
            == Some(true)
    })
    .unwrap()
}

/// Choosing the option that's chosen already closes the list, as in a Select. Nothing changes.
#[sitka_gpui::test]
fn choosing_the_chosen_option_closes_the_list(cx: &mut TestAppContext) {
    let (window, state, log) = open_combobox(cx, &[1], false);
    press(cx, window, &["tab", "tab", "enter", "enter"]);
    assert!(!is_open(cx, window, &state));
    assert_eq!(*log.borrow(), ["closed"]);
}

/// The first option of a search can stand where the chosen one stood.
#[sitka_gpui::test]
fn a_search_result_in_the_chosen_ones_place_is_chosen(cx: &mut TestAppContext) {
    let (window, state, log) = open_combobox(cx, &[0], false);
    press(cx, window, &["tab", "tab", "enter"]);
    type_text(cx, window, "dark");
    press(cx, window, &["enter"]);
    assert!(!is_open(cx, window, &state));
    assert_eq!(*log.borrow(), ["Dark", "closed"]);
}
/// The options in the open list, from the top, with `>` in front of the highlighted one.
fn options(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<String> {
    let mut rows = cx
        .update_window(window, |_, window, _| {
            sitka_gpui::base::test_support::snapshots(window)
        })
        .unwrap();
    rows.retain(|row| row.role() == Some(sitka_gpui::Role::ListItem));
    rows.sort_by_key(|row| row.bounds().top());
    let name = |row: &sitka_gpui::test::ElementSnapshot| {
        let mark = if row.selected() == Some(true) {
            "> "
        } else {
            ""
        };
        format!("{mark}{}", row.label().unwrap_or_default())
    };
    rows.iter().map(name).collect()
}

/// However the list closes, it shows every option when it opens again.
#[sitka_gpui::test]
fn the_list_opens_without_the_last_search(cx: &mut TestAppContext) {
    for (multiple, closes) in [(false, "enter"), (false, "escape"), (true, "escape")] {
        let (window, state, _) = open_combobox(cx, &[1], multiple);
        press(cx, window, &["tab", "tab", "enter"]);
        type_text(cx, window, "dark");
        assert_eq!(options(cx, window), ["> Dark"]);
        press(cx, window, &[closes]);
        assert!(!is_open(cx, window, &state), "{closes}");
        let query = state.read_with(cx, |state, cx| state.query(cx));
        assert_eq!(query, "", "{closes}");

        cx.update_window(window, |_, window, cx| {
            state.update(cx, |state, cx| state.focus(window, cx))
        })
        .unwrap();
        press(cx, window, &["enter"]);
        let chosen = if closes == "enter" { 2 } else { 1 };
        let mut all = THEMES.map(String::from);
        all[chosen].insert_str(0, "> ");
        assert_eq!(options(cx, window), all, "{closes}");
    }
}

/// A search that the application sets before the list opens is there.
#[sitka_gpui::test]
fn an_application_can_open_the_list_with_a_search(cx: &mut TestAppContext) {
    let (window, state, _) = open_combobox(cx, &[1], false);
    cx.update_window(window, |_, window, cx| {
        state.update(cx, |state, cx| state.set_query("dark", window, cx))
    })
    .unwrap();
    settle(cx, window);
    press(cx, window, &["tab", "tab", "enter"]);
    assert_eq!(options(cx, window), ["> Dark"]);
}
/// The list opens at the first chosen option in it, in whatever order they were chosen.
#[sitka_gpui::test]
fn the_list_opens_at_the_first_chosen_option(cx: &mut TestAppContext) {
    let (window, state, log) = open_combobox(cx, &[2, 1], true);
    press(cx, window, &["tab", "tab", "enter"]);
    assert_eq!(
        options(cx, window),
        ["Same as the system", "> Light", "Dark", "High contrast"]
    );
    // Taking it away and closing the list leaves the next one.
    press(cx, window, &["enter", "up", "escape"]);
    assert_eq!(*log.borrow(), ["Dark", "closed"]);
    press(cx, window, &["enter"]);
    assert_eq!(
        options(cx, window),
        ["Same as the system", "Light", "> Dark", "High contrast"]
    );
    press(cx, window, &["escape"]);

    // The application chose another one meanwhile, and then none.
    for (values, highlighted) in [(&["High contrast"][..], Some(3)), (&[][..], None)] {
        cx.update_window(window, |_, window, cx| {
            state.update(cx, |state, cx| {
                state.set_selected_values(values, window, cx)
            })
        })
        .unwrap();
        press(cx, window, &["enter"]);
        let mut all = THEMES.map(String::from);
        if let Some(ix) = highlighted {
            all[ix].insert_str(0, "> ");
        }
        assert_eq!(options(cx, window), all);
        press(cx, window, &["escape"]);
    }
}

/// Options chosen in a search stay chosen, and the list finds them again among all of them.
#[sitka_gpui::test]
fn an_option_chosen_in_a_search_is_found_again(cx: &mut TestAppContext) {
    let (window, state, log) = open_combobox(cx, &[], true);
    press(cx, window, &["tab", "tab", "enter"]);
    type_text(cx, window, "dark");
    press(cx, window, &["enter", "escape"]);
    assert_eq!(*log.borrow(), ["Dark", "closed"]);
    let places = state.read_with(cx, |state, _| {
        state
            .selection()
            .iter()
            .map(|(ix, _)| ix.row)
            .collect::<Vec<_>>()
    });
    assert_eq!(places, [2]);
    press(cx, window, &["enter"]);
    assert_eq!(
        options(cx, window),
        ["Same as the system", "Light", "> Dark", "High contrast"]
    );
}

#[sitka_gpui::test]
fn a_combobox_without_a_placeholder_says_please_select(cx: &mut TestAppContext) {
    let (window, _, _) = open_combobox(cx, &[], false);
    let shown = cx
        .update_window(window, |_, window, _| window.painted_text())
        .unwrap();
    assert!(shown.iter().any(|run| run.text == "Please select"));
}

/// Tab goes on from the control and closes the list, as in the lists of browsers and desktops.
#[sitka_gpui::test]
fn tab_leaves_an_open_list(cx: &mut TestAppContext) {
    for multiple in [false, true] {
        for (key, next) in [("tab", "after"), ("shift-tab", "before")] {
            let (window, state, log) = open_combobox(cx, &[1], multiple);
            press(cx, window, &["tab", "tab", "enter"]);
            assert!(is_open(cx, window, &state));
            press(cx, window, &[key]);
            assert!(!is_open(cx, window, &state), "{key}");
            assert_eq!(*log.borrow(), ["closed"], "{key}");
            let focused = cx.update_window(window, |_, window, _| window.find(next).focused());
            assert_eq!(focused.unwrap(), Some(true), "{key}");
        }
    }
}

/// Tab goes through what the application put below the list before it leaves, and Enter presses it.
#[sitka_gpui::test]
fn the_keys_reach_what_is_below_the_list(cx: &mut TestAppContext) {
    for searchable in [false, true] {
        let log = Log::default();
        let mut made = None;
        let window = open_with(cx, |window, cx| {
            let options = SearchableVec::new(THEMES.to_vec());
            let state =
                cx.new(|cx| ComboboxState::new(options, vec![], window, cx).searchable(searchable));
            made = Some(state.clone());
            let log = log.clone();
            move |_, _| {
                let log = log.clone();
                let combobox = Combobox::new(&state).footer(move |_, _| {
                    let log = log.clone();
                    let button = Button::new("new").label("New theme");
                    div()
                        .child(button.on_click(move |_, _, _| say(&log, "new")))
                        .child(div().id("hint").test_support().child("4 themes"))
                });
                div()
                    .w(px(200.))
                    .child(combobox)
                    .child(Button::new("after").label("After"))
            }
        });
        // Without this, GPUI doesn't tell which control lost the focus.
        cx.update_window(window, |_, window, _| window.activate_window())
            .unwrap();
        settle(cx, window);
        let state = made.unwrap();
        let has_focus = |cx: &mut TestAppContext, id: &'static str| {
            cx.update_window(window, |_, window, _| {
                window.try_find(id).and_then(|control| control.focused())
            })
            .unwrap()
                == Some(true)
        };

        press(cx, window, &["tab", "enter", "tab"]);
        assert!(is_open(cx, window, &state));
        assert!(has_focus(cx, "new"));
        press(cx, window, &["enter", "space"]);
        assert_eq!(*log.borrow(), ["new", "new"]);

        // Shift and Tab goes back to the list, where the keys choose. A press on a text leaves them there.
        press(cx, window, &["shift-tab"]);
        cx.update_window(window, |_, window, cx| window.click("hint", cx))
            .unwrap();
        press(cx, window, &["down", "enter"]);
        assert!(!is_open(cx, window, &state));
        let chosen = state.read_with(cx, |state, _| state.selected_value());
        assert_eq!(chosen, Some(THEMES[0]));

        press(cx, window, &["enter", "tab", "tab"]);
        assert!(!is_open(cx, window, &state));
        assert!(has_focus(cx, "after"));
    }
}

/// Tab selects the text of a field below the list, as it does anywhere else.
#[sitka_gpui::test]
fn tab_selects_the_text_of_a_field_below_the_list(cx: &mut TestAppContext) {
    let mut made = None;
    let window = open_with(cx, |window, cx| {
        let options = SearchableVec::new(THEMES.to_vec());
        let state = cx.new(|cx| ComboboxState::new(options, vec![], window, cx));
        let field = cx.new(|cx| InputState::new(window, cx).default_value("My theme"));
        made = Some(field.clone());
        move |_, _| {
            let field = field.clone();
            let combobox = Combobox::new(&state).footer(move |_, _| Input::new(&field));
            div().w(px(200.)).child(combobox)
        }
    });
    press(cx, window, &["tab", "enter", "tab"]);
    type_text(cx, window, "Dusk");
    let value = made.unwrap().read_with(cx, |field, _| field.value());
    assert_eq!(value, "Dusk");
}

/// A click on an option leaves the focus in the search field, so the next letters go there.
#[sitka_gpui::test]
fn a_click_on_an_option_leaves_the_search_field_the_focus(cx: &mut TestAppContext) {
    let (window, state, log) = open_combobox(cx, &[], true);
    press(cx, window, &["tab", "tab", "enter"]);
    cx.update_window(window, |_, window, cx| {
        let row = format!("list-item-{}", IndexPath::new(1));
        window.click(SharedString::from(row), cx);
    })
    .unwrap();
    settle(cx, window);
    assert_eq!(*log.borrow(), ["Light"]);
    type_text(cx, window, "dark");
    assert_eq!(options(cx, window), ["> Dark"]);
    assert!(is_open(cx, window, &state));
}

/// The list is drawn above the rest of the window, so Tab from it would go around to the first field.
#[sitka_gpui::test]
fn tab_from_the_list_leaves_other_fields_alone(cx: &mut TestAppContext) {
    use sitka_gpui::component::select::{Select, SelectState};

    for (is_combobox, key) in [
        (true, "tab"),
        (true, "shift-tab"),
        (false, "tab"),
        (false, "shift-tab"),
    ] {
        let mut made = None;
        let window = open_with(cx, |window, cx| {
            let options = || SearchableVec::new(THEMES.to_vec());
            let combobox =
                cx.new(|cx| ComboboxState::new(options(), vec![], window, cx).searchable(true));
            let select =
                cx.new(|cx| SelectState::new(options(), None, window, cx).searchable(true));
            let fields = ["Ada", "Grace"]
                .map(|name| cx.new(|cx| InputState::new(window, cx).default_value(name)));
            made = Some(fields.clone());
            match is_combobox {
                true => combobox.update(cx, |state, cx| state.focus(window, cx)),
                false => select.update(cx, |state, cx| state.focus(window, cx)),
            }
            move |_, _| {
                div()
                    .w(px(200.))
                    .child(Input::new(&fields[0]))
                    .child(Button::new("before").label("before"))
                    .child(match is_combobox {
                        true => Combobox::new(&combobox).into_any_element(),
                        false => Select::new(&select).into_any_element(),
                    })
                    .child(Button::new("after").label("after"))
                    .child(Input::new(&fields[1]))
            }
        });
        press(cx, window, &["enter", key]);
        for field in made.unwrap() {
            let selected = field.read_with(cx, |field, _| field.selected_range());
            assert!(selected.is_empty(), "{is_combobox} {key}: {selected:?}");
        }
        let reached = if key == "tab" { "after" } else { "before" };
        let focused = cx
            .update_window(window, |_, window, _| window.find(reached).focused())
            .unwrap();
        assert_eq!(focused, Some(true), "{is_combobox} {key}");
    }
}
