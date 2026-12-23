use super::*;

/// Holds `key` down for `times` presses. X11 sends the repeats as new presses, and the other systems
/// mark them.
fn hold(driver: &mut Driver, key: &str, times: usize, marks_repeats: bool) {
    for ix in 0..times {
        driver.key_down(key, marks_repeats && ix > 0);
    }
}

#[sitka_gpui::test]
fn a_held_arrow_stops_at_the_end_and_a_new_press_goes_around(cx: &mut TestAppContext) {
    for component in COMPONENTS {
        for marks_repeats in [false, true] {
            let case = format!("{component:?}, marked: {marks_repeats}");
            let mut driver = Driver::open(cx, component, Own::default());
            hold(&mut driver, "down", ROWS + 5, marks_repeats);
            let last = driver.highlighted();
            assert_eq!(driver.around().1, 0, "{case}, down");
            driver.key_up("down");
            driver.press("down");
            assert_eq!(driver.around().0, 0, "{case}, a new press of down");

            hold(&mut driver, "down", 5, marks_repeats);
            driver.key_up("down");
            hold(&mut driver, "up", 8, marks_repeats);
            assert_eq!(driver.around().0, 0, "{case}, up");
            driver.key_up("up");
            driver.press("up");
            assert_eq!(driver.highlighted(), last, "{case}, a new press of up");
        }
    }
}

/// Letting go of the key can go to another window. After a while the key counts as pressed anew.
#[sitka_gpui::test]
fn a_press_long_after_the_last_one_is_a_new_one(cx: &mut TestAppContext) {
    let mut driver = Driver::open(cx, Component::List, Own::default());
    hold(&mut driver, "down", ROWS + 5, false);
    driver.wait(3000);
    driver.key_down("down", false);
    assert_eq!(driver.around().0, 0);
}
