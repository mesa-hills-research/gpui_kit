use super::*;
use sitka_gpui::component::{
    button::Button,
    input::{Input, InputState},
    menu::{AppMenuBar, DropdownMenu as _, PopupMenu, PopupMenuItem},
};
use sitka_gpui::{Entity, KeyBinding, Menu, MenuItem, SharedString, actions};

actions!(keyboard_test, [New, Copy]);

fn row(label: &'static str, log: &Log) -> PopupMenuItem {
    let log = log.clone();
    PopupMenuItem::new(label).on_click(move |_, _, _| say(&log, label))
}

/// Opens a window with a menu button, and opens its menu with Enter.
fn open_menu(
    cx: &mut TestAppContext,
    items: impl Fn(PopupMenu, &Log, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> (AnyWindowHandle, Log) {
    let log = Log::default();
    let items = Rc::new(items);
    let window = open(cx, {
        let log = log.clone();
        move |_, _| {
            let (items, log) = (items.clone(), log.clone());
            Button::new("edit")
                .label("Edit")
                .dropdown_menu(move |menu, window, cx| items(menu, &log, window, cx))
        }
    });
    press(cx, window, &["tab", "enter"]);
    (window, log)
}

fn share_menu(
    menu: PopupMenu,
    log: &Log,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let inner = log.clone();
    menu.item(row("Open", log))
        .submenu("Share", window, cx, move |menu, _, _| {
            menu.item(row("Email", &inner).disabled(true))
                .item(row("Message", &inner))
                .item(row("Copy link", &inner))
        })
        .item(row("Rename", log))
}

/// The highlighted row of `menu`, by its label.
fn highlighted(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    menu: &'static str,
) -> Option<SharedString> {
    cx.update_window(window, |_, window, _| {
        let menu = window.within(menu);
        (0..10usize)
            .map_while(|ix| menu.try_find(ix))
            .find(|row| row.active())
            .and_then(|row| row.label().map(|label| label.to_owned().into()))
    })
    .unwrap()
}

fn is_shown(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.update_window(window, |_, window, _| window.try_find(id).is_some())
        .unwrap()
}

fn has_focus(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.update_window(window, |_, window, _| {
        window.find(id).focused() == Some(true)
    })
    .unwrap()
}

/// Rests the mouse on a row of the menu.
fn point_at(cx: &mut TestAppContext, window: AnyWindowHandle, row: usize) {
    cx.update_window(window, |_, window, cx| {
        window.within("popup-menu").hover(row, cx)
    })
    .unwrap();
    settle(cx, window);
}

#[sitka_gpui::test]
fn a_key_never_lands_on_a_disabled_row(cx: &mut TestAppContext) {
    let items = |menu: PopupMenu, log: &Log, _: &mut Window, _: &mut Context<PopupMenu>| {
        menu.label("Edit")
            .item(row("Undo", log).disabled(true))
            .item(row("Redo", log))
            .separator()
            .item(row("Copy", log))
            .item(row("Paste", log).disabled(true))
    };
    let (window, log) = open_menu(cx, items);
    for (key, expected) in [
        ("down", "Redo"),
        ("down", "Copy"),
        ("down", "Redo"),
        ("up", "Copy"),
        ("home", "Redo"),
        ("end", "Copy"),
        ("p", "Copy"),
    ] {
        press(cx, window, &[key]);
        assert_eq!(
            highlighted(cx, window, "popup-menu").as_deref(),
            Some(expected),
            "{key}"
        );
    }

    // The pointer can rest on a disabled row, and a key still doesn't run it.
    point_at(cx, window, 1);
    press(cx, window, &["enter", "space"]);
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    assert!(is_shown(cx, window, "popup-menu"));

    let (window, log) = open_menu(cx, |menu, log, _, _| {
        menu.item(row("Undo", log).disabled(true))
    });
    for key in ["down", "up", "home", "end", "u"] {
        press(cx, window, &[key]);
        assert_eq!(highlighted(cx, window, "popup-menu"), None, "{key}");
    }
    press(cx, window, &["enter"]);
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
}

#[sitka_gpui::test]
fn space_runs_a_row_and_letters_find_one(cx: &mut TestAppContext) {
    let items = |menu: PopupMenu, log: &Log, _: &mut Window, _: &mut Context<PopupMenu>| {
        ["Save", "Select all", "Sort by name", "Sort by date"]
            .into_iter()
            .fold(menu, |menu, label| menu.item(row(label, log)))
    };
    let (window, log) = open_menu(cx, items);
    press(cx, window, &["down", "space"]);
    assert_eq!(*log.borrow(), ["Save"]);
    assert!(!is_shown(cx, window, "popup-menu"));

    let (window, _) = open_menu(cx, items);
    let mut typed = |keys: &[&str], expected: &str| {
        cx.update_window(window, |_, window, cx| {
            for key in keys {
                window.press(key, cx);
            }
        })
        .unwrap();
        assert_eq!(
            highlighted(cx, window, "popup-menu").as_deref(),
            Some(expected),
            "{keys:?}"
        );
        // Long enough for the next letter to start a new word.
        settle(cx, window);
        settle(cx, window);
    };
    typed(&["s"], "Save");
    // The same letter goes on to the next row that starts with it, and around.
    typed(&["s"], "Select all");
    typed(&["s", "s"], "Sort by date");
    typed(&["s"], "Save");
    // Letters in a row spell a name, and Space is one of them.
    typed(
        &["s", "o", "r", "t", "space", "b", "y", "space", "d"],
        "Sort by date",
    );
}

#[sitka_gpui::test]
fn left_closes_a_submenu_and_right_enters_it(cx: &mut TestAppContext) {
    let (window, _) = open_menu(cx, share_menu);
    press(cx, window, &["down", "down"]);
    assert!(is_shown(cx, window, "submenu"));
    assert_eq!(highlighted(cx, window, "submenu"), None);

    for enter in ["right", "enter", "space"] {
        press(cx, window, &[enter]);
        assert_eq!(
            highlighted(cx, window, "submenu").as_deref(),
            Some("Message"),
            "{enter}"
        );
        press(cx, window, &["left"]);
        assert!(!is_shown(cx, window, "submenu"), "{enter}");
        assert_eq!(
            highlighted(cx, window, "popup-menu").as_deref(),
            Some("Share"),
            "{enter}"
        );
    }

    // Pointing at the row opens it again.
    point_at(cx, window, 1);
    assert!(is_shown(cx, window, "submenu"));
}

#[sitka_gpui::test]
fn a_disabled_submenu_stays_closed(cx: &mut TestAppContext) {
    let (window, _) = open_menu(cx, |menu, log, window, cx| {
        let inner = log.clone();
        let share = PopupMenu::build(window, cx, move |menu, _, _| {
            menu.item(row("Email", &inner))
        });
        menu.item(PopupMenuItem::submenu("Share", share).disabled(true))
            .item(row("Rename", log))
    });
    point_at(cx, window, 0);
    assert!(!is_shown(cx, window, "submenu"));
    press(cx, window, &["right", "enter"]);
    assert!(!is_shown(cx, window, "submenu"));
    assert!(is_shown(cx, window, "popup-menu"));
}

#[sitka_gpui::test]
fn a_held_key_goes_one_step(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let log = Log::default();
        let window = open(cx, {
            let log = log.clone();
            move |_, _| {
                let log = log.clone();
                Button::new("edit")
                    .label("Edit")
                    .dropdown_menu(move |menu, window, cx| share_menu(menu, &log, window, cx))
            }
        });
        press(cx, window, &["tab"]);
        hold(cx, window, key);
        assert!(is_shown(cx, window, "popup-menu"), "{key}");

        // Into the submenu, and no item of it runs.
        press(cx, window, &["down", "down"]);
        hold(cx, window, key);
        assert_eq!(
            highlighted(cx, window, "submenu").as_deref(),
            Some("Message"),
            "{key}"
        );
        assert!(log.borrow().is_empty(), "{key}: {:?}", log.borrow());

        // The item runs once, and the trigger, which has the focus again, isn't pressed.
        hold(cx, window, key);
        assert_eq!(*log.borrow(), ["Message"], "{key}");
        assert!(!is_shown(cx, window, "popup-menu"), "{key}");
    }
}

/// The application binds Space and a letter around the menu, and a field is one of its items.
#[sitka_gpui::test]
fn typing_in_a_menu_stays_in_the_menu(cx: &mut TestAppContext) {
    let log = Log::default();
    let window = open_with(cx, |window, cx| {
        let filter = cx.new(|cx| InputState::new(window, cx));
        let log = log.clone();
        move |_, _| {
            let (heard, log, filter) = (log.clone(), log.clone(), filter.clone());
            div()
                .key_context("Folders")
                .on_action(move |_: &New, _, _| say(&heard, "the application"))
                .child(
                    Button::new("edit")
                        .label("Edit")
                        .dropdown_menu(move |menu, _, _| {
                            let filter = filter.clone();
                            menu.item(PopupMenuItem::element(move |_, _| {
                                Input::new(&filter).id("filter").w(px(120.))
                            }))
                            .item(row("Cut", &log))
                            .item(row("Delete", &log))
                        }),
                )
        }
    });
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("space", New, Some("Folders")),
            KeyBinding::new("d", New, Some("Folders")),
        ])
    });
    press(cx, window, &["tab", "enter", "d"]);
    assert_eq!(
        highlighted(cx, window, "popup-menu").as_deref(),
        Some("Delete")
    );

    // The field takes every letter, the ones that name an item included.
    cx.update_window(window, |_, window, cx| {
        window.within("popup-menu").click("filter", cx);
        window.input("cut up", cx);
        assert_eq!(
            window.within("popup-menu").find("filter").value(),
            Some("cut up")
        );
    })
    .unwrap();
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());

    press(cx, window, &["escape", "enter", "down", "down", "space"]);
    assert_eq!(*log.borrow(), ["Cut"]);
}

/// Rows keep their height when a long menu scrolls.
#[sitka_gpui::test]
fn rows_keep_their_height_in_a_menu_that_scrolls(cx: &mut TestAppContext) {
    let height = |cx: &mut TestAppContext, scrolls: bool| {
        let (window, _) = open_menu(cx, move |menu, log, _, _| {
            let menu = menu.scrollable(scrolls).max_h(px(100.));
            ["Cut", "Copy", "Paste", "Undo", "Redo", "Find"]
                .into_iter()
                .fold(menu, |menu, label| menu.item(row(label, log)))
        });
        cx.update_window(window, |_, window, _| {
            window
                .within("popup-menu")
                .find(0usize)
                .bounds()
                .size
                .height
        })
        .unwrap()
    };
    assert_eq!(height(cx, true), height(cx, false));
}

#[sitka_gpui::test]
fn a_row_of_a_submenu_gives_the_focus_back(cx: &mut TestAppContext) {
    let (window, log) = open_menu(cx, share_menu);
    press(cx, window, &["down", "down", "right", "down", "enter"]);
    assert_eq!(*log.borrow(), ["Copy link"]);
    assert!(!is_shown(cx, window, "popup-menu"));
    assert!(has_focus(cx, window, "edit"));
}

fn open_menu_bar(cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.update(sitka_gpui::init);
    cx.update(|cx| {
        sitka_gpui::component::GlobalState::global_mut(cx).set_app_menus(vec![
            Menu::new("File")
                .items([MenuItem::action("New", New)])
                .owned(),
            Menu::new("Edit")
                .items([MenuItem::action("Copy", Copy)])
                .owned(),
        ]);
    });
    open_with(cx, |_, cx| {
        let bar: Entity<AppMenuBar> = AppMenuBar::new(cx);
        move |_, _| div().h(px(32.)).child(bar.clone())
    })
}

/// Tab reaches a title as it reaches any button.
#[sitka_gpui::test]
fn a_menu_bar_title_opens_its_menu_from_the_keyboard(cx: &mut TestAppContext) {
    for (keys, expected) in [
        (&["tab", "enter"][..], "New"),
        (&["tab", "space"][..], "New"),
        (&["tab", "down"][..], "New"),
        (&["tab", "tab", "enter"][..], "Copy"),
        (&["tab", "right", "enter"][..], "Copy"),
        (&["tab", "left", "down"][..], "Copy"),
    ] {
        let window = open_menu_bar(cx);
        press(cx, window, keys);
        cx.update_window(window, |_, window, _| {
            let label = window.try_find("popup-menu").and_then(|_| {
                window
                    .within("popup-menu")
                    .find(0usize)
                    .label()
                    .map(str::to_owned)
            });
            assert_eq!(label.as_deref(), Some(expected), "{keys:?}");
        })
        .unwrap();
    }
}
