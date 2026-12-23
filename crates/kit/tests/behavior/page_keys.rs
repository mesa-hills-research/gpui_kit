//! Page Up and Page Down in the components with rows.

use super::*;

/// How many rows a list of 300 px shows as a whole.
fn rows_in_sight(driver: &mut Driver) -> usize {
    let row = driver.rows()[1].bounds().size.height;
    (px(300.) / row).floor() as usize
}

/// One row of the last page stays in sight, and at the ends the keys stop at the last row.
#[sitka_gpui::test]
fn the_page_keys_go_a_page_less_one_row(cx: &mut TestAppContext) {
    for component in [
        Component::List,
        Component::Select,
        Component::Combobox,
        Component::Command,
    ] {
        for (keys, pages) in [
            (&["pagedown"][..], 1),
            (&["pagedown", "pagedown"], 2),
            (&["pagedown", "pagedown", "pageup"], 1),
            (&["pagedown", "pageup", "pageup"], 0),
        ] {
            let mut driver = Driver::open(cx, component, Own::default());
            let page = rows_in_sight(&mut driver) - 1;
            for key in keys {
                driver.press(key);
            }
            driver.press("enter");
            assert_eq!(
                driver.chosen(),
                Some(pages * page),
                "{component:?}, {keys:?}"
            );
        }
        let mut driver = Driver::open(cx, component, Own::default());
        for _ in 0..ROWS {
            driver.key_down("pagedown", true);
        }
        driver.key_up("pagedown");
        driver.press("enter");
        assert_eq!(driver.chosen(), Some(ROWS - 1), "{component:?}, to the end");
    }
}

/// The header of a table isn't one of its rows.
#[sitka_gpui::test]
fn the_page_keys_go_through_a_table(cx: &mut TestAppContext) {
    let mut driver = Driver::open(cx, Component::Table, Own::default());
    let row = driver.rows()[0].bounds();
    let frame = driver.update(|window, _| window.find("frame").bounds());
    let page = ((frame.bottom() - row.top()) / row.size.height).floor() as usize - 1;
    let table = (driver.scene).read_with(driver.cx, |scene, _| scene.table.clone());
    driver.press("down");
    for (key, expected) in [
        ("pagedown", page),
        ("pagedown", 2 * page),
        ("pageup", page),
        ("pageup", 0),
    ] {
        driver.press(key);
        let selected = table.read_with(driver.cx, |table, _| table.selected_row());
        assert_eq!(selected, Some(expected), "{key}");
    }
}
