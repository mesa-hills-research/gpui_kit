//! A press that opens a list, goes on to a row, and chooses it by letting go.

use super::*;

const LEFT: MouseButton = MouseButton::Left;

/// The components where a press that opens the list can choose.
const DRAGGED: [Component; 3] = [Component::Menu, Component::Select, Component::Combobox];

fn off() -> Own {
    Own {
        drag_to_choose: false.into(),
        ..Own::default()
    }
}

fn is_open(driver: &mut Driver) -> bool {
    !driver.rows().is_empty()
}

/// Presses the control and returns where.
fn press_trigger(driver: &mut Driver) -> Point<Pixels> {
    let trigger = driver.trigger();
    driver.move_to(trigger);
    driver.mouse_down(trigger);
    trigger
}

#[sitka_gpui::test]
fn letting_go_over_a_row_chooses_it(cx: &mut TestAppContext) {
    for component in DRAGGED {
        let mut driver = Driver::closed(cx, component, Own::default());
        press_trigger(&mut driver);
        assert!(is_open(&mut driver), "{component:?}, on press");
        let row = driver.rows()[4].bounds();
        driver.drag_to(LEFT, row.center());
        assert_eq!(driver.highlighted(), row, "{component:?}");
        driver.mouse_up(row.center());
        assert_eq!(driver.chosen(), Some(4), "{component:?}");
        assert!(!is_open(&mut driver), "{component:?}, after choosing");
    }
}

/// A click that slips a few pixels is a click, and so is a long press.
#[sitka_gpui::test]
fn a_click_leaves_the_list_open(cx: &mut TestAppContext) {
    for component in DRAGGED {
        for (slip, hold) in [(0., 0), (0., 2000), (8., 0)] {
            let mut driver = Driver::closed(cx, component, Own::default());
            let trigger = press_trigger(&mut driver);
            driver.wait(hold);
            let to = trigger + point(px(slip), px(slip));
            driver.drag_to(LEFT, to);
            driver.mouse_up(to);
            assert_eq!(driver.chosen(), None, "{component:?}, {slip} px, {hold} ms");
            assert!(is_open(&mut driver), "{component:?}, {slip} px, {hold} ms");
        }
    }
}

#[sitka_gpui::test]
fn letting_go_outside_closes_the_list(cx: &mut TestAppContext) {
    for component in DRAGGED {
        let mut driver = Driver::closed(cx, component, Own::default());
        let trigger = press_trigger(&mut driver);
        // On the trigger it stays open.
        driver.drag_to(LEFT, trigger + point(px(15.), px(0.)));
        driver.mouse_up(trigger + point(px(15.), px(0.)));
        assert!(is_open(&mut driver), "{component:?}, on the trigger");
        driver.press("escape");

        press_trigger(&mut driver);
        let outside = point(px(500.), px(600.));
        driver.drag_to(LEFT, outside);
        driver.mouse_up(outside);
        assert_eq!(driver.chosen(), None, "{component:?}");
        assert!(!is_open(&mut driver), "{component:?}, outside");
    }
}

/// A press that begins in the open list chooses the row it's let go on. The first press that slips
/// across the border between two rows runs the one that's lit.
#[sitka_gpui::test]
fn a_press_in_the_list_chooses_the_row_it_is_let_go_on(cx: &mut TestAppContext) {
    for component in DRAGGED {
        let mut driver = Driver::open(cx, component, Own::default());
        let rows = driver.rows();
        let from = point(
            rows[2].bounds().center().x,
            rows[2].bounds().bottom() - px(1.),
        );
        driver.move_to(from);
        driver.mouse_down(from);
        let to = from + point(px(0.), px(5.));
        driver.drag_to(LEFT, to);
        driver.mouse_up(to);
        assert_eq!(driver.chosen(), Some(3), "{component:?}");

        let mut driver = Driver::open(cx, component, Own::default());
        driver.move_to(from);
        driver.mouse_down(from);
        let outside = point(px(500.), px(600.));
        driver.drag_to(LEFT, outside);
        driver.mouse_up(outside);
        assert_eq!(driver.chosen(), None, "{component:?}, outside");
        assert!(is_open(&mut driver), "{component:?}, outside");
    }
}

/// The scrollbar scrolls. A press on it that ends beside it chooses nothing.
#[sitka_gpui::test]
fn a_press_on_the_scrollbar_chooses_nothing(cx: &mut TestAppContext) {
    for component in DRAGGED {
        let mut driver = Driver::open(cx, component, Own::default());
        let row = driver.rows()[1].bounds();
        driver.wheel(row.center(), -20.);
        let bar = point(row.right(), row.center().y);
        driver.move_to(bar);
        driver.mouse_down(bar);
        let beside = bar + point(px(-60.), px(90.));
        driver.drag_to(LEFT, beside);
        driver.mouse_up(beside);
        assert_eq!(driver.chosen(), None, "{component:?}");
    }
}

/// With the setting off, a list needs a click to open and a click to choose, and a Select or Combobox
/// opens when the press is let go.
#[sitka_gpui::test]
fn an_application_can_ask_for_two_clicks(cx: &mut TestAppContext) {
    for component in DRAGGED {
        let mut driver = Driver::closed(cx, component, off());
        let trigger = press_trigger(&mut driver);
        let opens_on_press = component == Component::Menu;
        assert_eq!(
            is_open(&mut driver),
            opens_on_press,
            "{component:?}, on press"
        );
        driver.mouse_up(trigger);
        assert!(is_open(&mut driver), "{component:?}, on release");

        // A press on one row that ends on another chooses nothing.
        let rows = driver.rows();
        let (from, to) = (rows[2].bounds().center(), rows[4].bounds().center());
        driver.move_to(from);
        driver.mouse_down(from);
        driver.drag_to(LEFT, to);
        driver.mouse_up(to);
        assert_eq!(driver.chosen(), None, "{component:?}");
        assert!(is_open(&mut driver), "{component:?}");
        driver.click(to);
        assert_eq!(driver.chosen(), Some(4), "{component:?}");
    }

    let mut driver = Driver::closed(cx, Component::Menu, off());
    press_trigger(&mut driver);
    let row = driver.rows()[4].bounds().center();
    driver.drag_to(LEFT, row);
    driver.mouse_up(row);
    assert_eq!(driver.chosen(), None);
    assert!(is_open(&mut driver));
}

/// With several options to choose, letting go over one leaves the list open for the next.
#[sitka_gpui::test]
fn a_drag_adds_an_option_where_there_can_be_several(cx: &mut TestAppContext) {
    let mut driver = Driver::closed(cx, Component::Combobox, Own::default());
    let combobox = (driver.scene).read_with(driver.cx, |scene, _| scene.combobox.clone());
    driver.update(|window, cx| {
        combobox.update(cx, |state, cx| {
            let options = SearchableVec::new((0..ROWS).map(label).collect::<Vec<_>>());
            *state = ComboboxState::new(options, vec![], window, cx).multiple(true);
        })
    });
    driver.settle();
    press_trigger(&mut driver);
    let row = driver.rows()[4].bounds().center();
    driver.drag_to(LEFT, row);
    driver.mouse_up(row);
    assert_eq!(driver.chosen(), Some(4));
    assert!(is_open(&mut driver));
    // A click adds another one.
    let row = driver.rows()[2].bounds().center();
    driver.click(row);
    assert_eq!(driver.chosen(), Some(2));
    assert!(is_open(&mut driver));
}

#[sitka_gpui::test]
fn the_control_closes_the_list_it_opened(cx: &mut TestAppContext) {
    for component in DRAGGED {
        let mut driver = Driver::closed(cx, component, Own::default());
        let trigger = driver.trigger();
        for opens in [true, false, true, false] {
            driver.click(trigger);
            assert_eq!(is_open(&mut driver), opens, "{component:?}");
        }
    }
}
