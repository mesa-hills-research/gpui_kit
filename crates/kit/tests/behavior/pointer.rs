//! The pointer beside the rows, and the pointer after a key.

use super::*;

use sitka_gpui::component::behavior::{FillGaps, PointerSlack};

/// The components whose list has padding around its rows. The highlight follows the pointer in them.
const POPUPS: [Component; 4] = [
    Component::Menu,
    Component::Select,
    Component::Combobox,
    Component::Command,
];

fn center(row: &ElementSnapshot) -> Point<Pixels> {
    row.bounds().center()
}

/// The place of the highlighted row among the drawn ones, from the top.
fn lit(driver: &mut Driver) -> Option<usize> {
    let mut rows = driver.rows();
    rows.retain(ElementSnapshot::visible);
    rows.iter().position(is_highlighted)
}

/// The pointer goes from the list's edge to the rows and back.
#[sitka_gpui::test]
fn the_space_around_the_rows_belongs_to_the_nearest_one(cx: &mut TestAppContext) {
    for component in POPUPS {
        let mut driver = Driver::open(cx, component, Own::default());
        let rows = driver.rows();
        let (first, second) = (&rows[0], &rows[1]);
        driver.move_to(center(second));
        assert_eq!(lit(&mut driver), Some(1), "{component:?}");
        let above = point(center(first).x, first.bounds().top() - px(2.));
        driver.move_to(above);
        assert_eq!(
            lit(&mut driver),
            Some(0),
            "{component:?}, above the first row"
        );
        let beside = point(second.bounds().left() - px(2.), center(second).y);
        driver.move_to(beside);
        assert_eq!(lit(&mut driver), Some(1), "{component:?}, beside a row");

        assert_eq!(driver.chosen(), None);
        driver.mouse_down(above);
        driver.mouse_up(above);
        assert_eq!(
            driver.chosen(),
            Some(0),
            "{component:?}, a click above the first row"
        );
    }
}

/// A list can be shorter than the place it's in. Below its last row, there's nothing to choose.
#[sitka_gpui::test]
fn the_place_below_a_short_list_belongs_to_no_row(cx: &mut TestAppContext) {
    let mut driver = Driver::open(cx, Component::List, Own::default());
    let list = (driver.scene).read_with(driver.cx, |scene, _| scene.list.clone());
    list.update(driver.cx, |list, _| list.delegate_mut().count = 3);
    driver.settle();
    let last = driver.rows()[2].bounds();
    driver.click(last.center());
    assert_eq!(driver.chosen(), Some(2));
    let frame = driver.update(|window, _| window.find("frame").bounds());
    let mut place = point(last.center().x, last.bottom());
    while frame.contains(&place) {
        driver.click(place);
        assert_eq!(driver.chosen(), None, "{place:?}");
        place.y += px(15.);
    }
}

#[sitka_gpui::test]
fn the_space_between_two_menu_items_is_split(cx: &mut TestAppContext) {
    let mut driver = Driver::open(cx, Component::Menu, Own::default());
    let rows = driver.rows();
    let gap = rows[1].bounds().top() - rows[0].bounds().bottom();
    assert_eq!(gap, px(2.));
    let x = center(&rows[0]).x;
    driver.move_to(point(x, rows[0].bounds().bottom() + px(0.5)));
    assert_eq!(lit(&mut driver), Some(0));
    let below = point(x, rows[1].bounds().top() - px(0.5));
    driver.move_to(below);
    assert_eq!(lit(&mut driver), Some(1));
    driver.click(below);
    assert_eq!(driver.chosen(), Some(1));
}

/// With the setting off, the space belongs to no row.
#[sitka_gpui::test]
fn an_application_can_leave_the_space_to_no_row(cx: &mut TestAppContext) {
    for component in POPUPS {
        let own = Own {
            fill_gaps: false.into(),
            ..Own::default()
        };
        let mut driver = Driver::open(cx, component, own);
        let rows = driver.rows();
        let above = point(center(&rows[0]).x, rows[0].bounds().top() - px(2.));
        driver.move_to(center(&rows[1]));
        driver.move_to(above);
        assert_ne!(lit(&mut driver), Some(0), "{component:?}");
        driver.mouse_down(above);
        driver.mouse_up(above);
        assert_eq!(driver.chosen(), None, "{component:?}");
        driver.click(center(&rows[0]));
        assert_eq!(
            driver.chosen(),
            Some(0),
            "{component:?}, a click on the row"
        );
    }
}

/// Rows that a key scrolls under a pointer that lies still leave the keyboard's row alone, and so
/// does a bump.
#[sitka_gpui::test]
fn the_pointer_takes_the_highlight_back_when_it_moves_away(cx: &mut TestAppContext) {
    for component in POPUPS {
        let mut driver = Driver::open(cx, component, Own::default());
        let rows = driver.rows();
        let place = center(&rows[3]);
        driver.move_to(place);
        for _ in 0..15 {
            driver.press("down");
        }
        let chosen = driver.highlighted();
        assert!(!chosen.contains(&place), "{component:?}");
        for bump in [
            point(px(0.), px(0.)),
            point(px(3.), px(0.)),
            point(px(3.), px(2.)),
        ] {
            driver.move_to(place + bump);
            assert_eq!(driver.highlighted(), chosen, "{component:?}, {bump:?}");
        }
        let away = place + point(px(5.), px(0.));
        driver.move_to(away);
        assert!(driver.highlighted().contains(&away), "{component:?}");
        // And from there on, any move counts.
        let next = away + point(px(0.), rows[4].bounds().top() - rows[3].bounds().top());
        driver.move_to(next);
        assert!(driver.highlighted().contains(&next), "{component:?}");
    }
}

/// With the setting off, the smallest move takes the highlight.
#[sitka_gpui::test]
fn an_application_can_give_the_highlight_to_any_move(cx: &mut TestAppContext) {
    for component in POPUPS {
        let mut driver = Driver::open(cx, component, Own::default());
        driver.behavior(|behavior| behavior.pointer_slack = false.into());
        driver.settle();
        let rows = driver.rows();
        let place = center(&rows[3]);
        driver.move_to(place);
        for _ in 0..15 {
            driver.press("down");
        }
        let nudged = place + point(px(1.), px(0.));
        driver.move_to(nudged);
        assert!(driver.highlighted().contains(&nudged), "{component:?}");
    }
}

/// A press counts at once, however little the pointer moved.
#[sitka_gpui::test]
fn a_press_after_a_key_chooses_the_row_under_it(cx: &mut TestAppContext) {
    for component in POPUPS {
        let mut driver = Driver::open(cx, component, Own::default());
        let place = center(&driver.rows()[3]);
        driver.move_to(place);
        driver.press("down");
        driver.click(place + point(px(1.), px(0.)));
        assert_eq!(driver.chosen(), Some(3), "{component:?}");
    }
}

/// No number that an application gives makes a list panic.
#[sitka_gpui::test]
fn odd_slacks_do_no_harm(cx: &mut TestAppContext) {
    for component in COMPONENTS {
        for slack in [f32::NAN, -5., f32::INFINITY] {
            let own = Own {
                pointer_slack: px(slack).into(),
                ..Own::default()
            };
            let mut driver = Driver::open(cx, component, own);
            let rows = driver.rows();
            driver.press("down");
            driver.move_to(center(&rows[2]));
            driver.move_to(center(&rows[4]));
        }
    }
}

#[allow(dead_code)]
fn settings_take_what_the_documentation_says() -> (Setting<FillGaps>, Setting<PointerSlack>) {
    (true.into(), px(8.).into())
}
