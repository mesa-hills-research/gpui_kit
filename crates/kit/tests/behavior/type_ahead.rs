use super::*;

use sitka_gpui::{KeyBinding, actions};

actions!(type_ahead_test, [Archive]);

/// The components where letters find a row. The rest have a search field.
const LISTS: [Component; 4] = [
    Component::Menu,
    Component::Select,
    Component::List,
    Component::Tree,
];

/// Types the letters 100 ms apart.
fn type_text(driver: &mut Driver, text: &str) {
    for letter in text.chars() {
        let key = if letter == ' ' {
            "space".into()
        } else {
            letter.to_string()
        };
        driver.press(&key);
        driver.wait(100);
    }
}

#[sitka_gpui::test]
fn letters_find_a_row(cx: &mut TestAppContext) {
    for component in LISTS {
        let mut driver = Driver::open(cx, component, Own::default());
        type_text(&mut driver, "row 27");
        driver.press("enter");
        if matches!(component, Component::Tree) {
            let tree = driver
                .scene
                .read_with(driver.cx, |scene, _| scene.tree.clone());
            let selected = tree.read_with(driver.cx, |tree, _| tree.selected_index());
            assert_eq!(selected, Some(27));
        } else {
            assert_eq!(driver.chosen(), Some(27), "{component:?}");
        }
    }
}

/// A letter opens a closed Select at the first option that starts with it.
#[sitka_gpui::test]
fn a_letter_opens_a_select(cx: &mut TestAppContext) {
    for (own, opens) in [(Setting::Inherit, true), (false.into(), false)] {
        let own = Own {
            type_ahead: own,
            ..Own::default()
        };
        let mut driver = Driver::closed(cx, Component::Select, own);
        let select = (driver.scene).read_with(driver.cx, |scene, _| scene.select.clone());
        driver.update(|window, cx| select.read(cx).focus_handle(cx).focus(window, cx));
        driver.press("r");
        assert_eq!(driver.rows().is_empty(), !opens);
        if opens {
            type_text(&mut driver, "ow 12");
            driver.press("enter");
            assert_eq!(driver.chosen(), Some(12));
        }
    }
}

/// A row that letters find has the rows around it in sight, as after an arrow key.
#[sitka_gpui::test]
fn a_row_found_by_letters_shows_with_its_neighbors(cx: &mut TestAppContext) {
    for component in LISTS {
        let mut driver = Driver::open(cx, component, Own::default());
        type_text(&mut driver, "row 27");
        assert_eq!(driver.around().1, 2, "{component:?}");
    }
}

#[sitka_gpui::test]
fn a_pause_starts_a_new_search(cx: &mut TestAppContext) {
    for component in LISTS {
        for (pause, own, row) in [
            (800, Setting::Inherit, 23),
            (1000, Setting::Inherit, 2),
            (300, Duration::from_millis(300).into(), 2),
        ] {
            let own = Own {
                type_ahead: own,
                ..Own::default()
            };
            let mut driver = Driver::open(cx, component, own);
            type_text(&mut driver, "row 2");
            let two = driver.highlighted();
            driver.wait(pause);
            // "row 23" is a row, and no row starts with "3".
            driver.press("3");
            assert_eq!(
                driver.highlighted() == two,
                row == 2,
                "{component:?}, {pause} ms"
            );
        }
    }
}

/// With the setting off, letters go on to the application.
#[sitka_gpui::test]
fn an_application_can_keep_the_letters(cx: &mut TestAppContext) {
    for component in LISTS {
        for is_off in [false, true] {
            let own = Own {
                type_ahead: if is_off {
                    false.into()
                } else {
                    Setting::Inherit
                },
                ..Own::default()
            };
            let mut driver = Driver::open(cx, component, own);
            let heard = Rc::new(Cell::new(0));
            let counter = heard.clone();
            driver.cx.update(|cx| {
                cx.on_action(move |_: &Archive, _| counter.set(counter.get() + 1));
                cx.bind_keys([KeyBinding::new("r", Archive, None)]);
            });
            driver.press("r");
            // A popup has the letters to itself. In a list on a page, the application's own binding
            // comes first.
            let is_popup = matches!(component, Component::Menu | Component::Select);
            let expected = usize::from(is_off || !is_popup);
            assert_eq!(heard.get(), expected, "{component:?}, off: {is_off}");
            driver.cx.update(|cx| cx.clear_key_bindings());
        }
    }
}
