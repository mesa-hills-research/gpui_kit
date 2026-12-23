use super::*;

/// Presses `key` so often that the list has to scroll.
fn go(driver: &mut Driver, key: &str, times: usize) {
    for _ in 0..times {
        driver.press(key);
    }
}

#[sitka_gpui::test]
fn the_next_rows_stay_in_sight(cx: &mut TestAppContext) {
    for component in COMPONENTS {
        let mut driver = Driver::open(cx, component, Own::default());
        go(&mut driver, "down", 20);
        assert_eq!(driver.around().1, 2, "{component:?}, down");
        go(&mut driver, "up", 10);
        assert_eq!(driver.around().0, 2, "{component:?}, up");
    }
}

/// The list scrolls all the way at both ends, so its padding shows.
#[sitka_gpui::test]
fn the_first_and_the_last_row_have_nothing_beyond_them(cx: &mut TestAppContext) {
    for component in COMPONENTS {
        let mut driver = Driver::open(cx, component, Own::default());
        go(&mut driver, "down", ROWS);
        while driver.around().1 > 0 {
            go(&mut driver, "down", 1);
        }
        let bottom = driver.highlighted();
        driver.wheel(bottom.center(), -500.);
        assert_eq!(driver.highlighted(), bottom, "{component:?}, last row");

        go(&mut driver, "up", ROWS - 1);
        let top = driver.highlighted();
        assert_eq!(driver.around().0, 0, "{component:?}");
        driver.wheel(top.center(), 500.);
        assert_eq!(driver.highlighted(), top, "{component:?}, first row");
    }
}

/// A number that nobody would choose still leaves a third of the list to move in.
#[sitka_gpui::test]
fn any_number_of_rows_can_be_asked_for(cx: &mut TestAppContext) {
    for component in COMPONENTS {
        let own = Own {
            context_rows: usize::MAX.into(),
            ..Own::default()
        };
        let mut driver = Driver::open(cx, component, own);
        go(&mut driver, "down", 20);
        let (above, below) = driver.around();
        assert!(
            below >= 2 && above > below,
            "{component:?}: {above}, {below}"
        );
    }
}

/// A cell that a key selects has the rows around it in sight too.
#[sitka_gpui::test]
fn the_rows_around_a_selected_cell_stay_in_sight(cx: &mut TestAppContext) {
    let mut driver = Driver::open(cx, Component::Table, Own::default());
    let table = driver
        .scene
        .read_with(driver.cx, |scene, _| scene.table.clone());
    table.update(driver.cx, |table, cx| {
        table.cell_selectable = true;
        table.set_selected_cell(0, 0, cx);
    });
    driver.settle();
    let row_height = driver.rows()[0].bounds().size.height;
    go(&mut driver, "down", 20);
    let bottom = table.read_with(driver.cx, |table, _| {
        assert_eq!(table.selected_cell(), Some((20, 0)));
        let handle = table.vertical_scroll_handle.0.borrow().base_handle.clone();
        handle.bounds().size.height - handle.offset().y
    });
    assert_eq!(bottom, row_height * 23.);
}

/// A list that opens shows its chosen row at once.
#[sitka_gpui::test]
fn a_select_opens_with_the_chosen_option_in_sight(cx: &mut TestAppContext) {
    let mut driver = Driver::open(cx, Component::Select, Own::default());
    driver.press("escape");
    let scene = driver.scene.clone();
    driver.update(|window, cx| {
        scene.update(cx, |scene, cx| {
            let options = SearchableVec::new((0..ROWS).map(label).collect::<Vec<_>>());
            let chosen = Some(IndexPath::new(30));
            scene.select = cx.new(|cx| SelectState::new(options, chosen, window, cx));
        });
    });
    driver.settle();
    let frame = driver.update(|window, _| window.find("frame").bounds());
    driver.click(frame.origin + point(px(20.), px(16.)));
    assert_eq!(driver.around().1, 2);
}

/// A key that goes to another column, and a click, leave the table where it is.
#[sitka_gpui::test]
fn a_table_scrolls_only_for_a_new_row(cx: &mut TestAppContext) {
    let mut driver = Driver::open(cx, Component::Table, Own::default());
    let table = driver
        .scene
        .read_with(driver.cx, |scene, _| scene.table.clone());
    table.update(driver.cx, |table, _| table.cell_selectable = true);
    let frame = driver.update(|window, _| window.find("frame").bounds());
    driver.wheel(frame.center(), -50.);
    let view = |driver: &mut Driver| {
        table.read_with(driver.cx, |table, _| {
            let handle = table.vertical_scroll_handle.0.borrow().base_handle.clone();
            (handle.offset(), handle.bounds())
        })
    };
    let (before, bounds) = view(&mut driver);
    // The last row in sight is cut off.
    driver.click(point(bounds.left() + px(60.), bounds.bottom() - px(4.)));
    let selected = table.read_with(driver.cx, |table, _| table.selected_cell());
    let (row_ix, col_ix) = selected.expect("a click selects a cell");
    assert_eq!(view(&mut driver).0, before);

    // The row above it is whole.
    driver.press("up");
    let settled = view(&mut driver).0;
    driver.press(if col_ix == 0 { "right" } else { "left" });
    let selected = table.read_with(driver.cx, |table, _| table.selected_cell());
    assert_eq!(selected, Some((row_ix - 1, 1 - col_ix)));
    assert_eq!(view(&mut driver).0, settled);
}

/// Only keys scroll. A row that's clicked at the edge stays under the pointer.
#[sitka_gpui::test]
fn a_click_leaves_the_list_where_it_is(cx: &mut TestAppContext) {
    let mut driver = Driver::open(cx, Component::List, Own::default());
    let frame = driver.update(|window, _| window.find("frame").bounds());
    driver.wheel(frame.center(), -50.);
    let list = driver
        .scene
        .read_with(driver.cx, |scene, _| scene.list.clone());
    let offset =
        |driver: &mut Driver| list.read_with(driver.cx, |list, _| list.scroll_handle().offset());
    let before = offset(&mut driver);
    driver.click(point(frame.center().x, frame.bottom() - px(2.)));
    assert_eq!(offset(&mut driver), before);
    assert_eq!(driver.around().1, 0);
}

/// Without the setting, the list scrolls only for the highlighted row itself. A sliver of the next
/// one shows in the padding of some lists.
#[sitka_gpui::test]
fn an_application_can_let_the_highlight_go_to_the_edge(cx: &mut TestAppContext) {
    for component in COMPONENTS {
        let mut driver = Driver::open(cx, component, Own::default());
        driver.behavior(|behavior| behavior.context_rows = false.into());
        go(&mut driver, "down", 20);
        assert!(driver.around().1 <= 1, "{component:?}, down");
        go(&mut driver, "up", 10);
        assert!(driver.around().0 <= 1, "{component:?}, up");
    }
}

#[sitka_gpui::test]
fn a_component_has_its_own_number_of_rows_in_sight(cx: &mut TestAppContext) {
    for component in COMPONENTS {
        let own = Own {
            context_rows: 1.into(),
            ..Own::default()
        };
        let mut driver = Driver::open(cx, component, own);
        driver.behavior(|behavior| behavior.context_rows = false.into());
        go(&mut driver, "down", 20);
        assert_eq!(driver.around().1, 1, "{component:?}");
    }
}
