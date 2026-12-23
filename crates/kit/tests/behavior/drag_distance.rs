use super::edge_scroll::{Hand, OwnDrag, PLACES, Place};
use super::*;

use sitka_gpui::component::behavior::DragDistance;

/// Presses, moves by `distance`, and lets go. Returns whether that was a drag and whether it was a click.
fn slip(hand: &mut Hand, distance: f32) -> (bool, bool) {
    let clicks = hand.clicks();
    let from = hand.at(150.);
    hand.press(from);
    // At a slant, so that neither axis goes that far by itself.
    let to = from + point(px(distance * 0.6), px(distance * 0.8));
    hand.drag_to(to);
    let is_drag = hand.update(|_, cx| cx.has_active_drag());
    hand.release();
    (is_drag, hand.clicks() > clicks)
}

#[track_caller]
fn assert_becomes_a_drag_after(hand: &mut Hand, place: Place, distance: f32) {
    // Trees and docks choose on the press, or tell nobody.
    let has_clicks = !matches!(place, Place::Tree | Place::Dock);
    let (is_drag, is_click) = slip(hand, distance - 0.5);
    assert!(!is_drag, "{place:?}, before {distance} px");
    assert_eq!(is_click, has_clicks, "{place:?}, before {distance} px");
    let after = slip(hand, distance + 0.5);
    assert_eq!(after, (true, false), "{place:?}, after {distance} px");
}

#[sitka_gpui::test]
fn a_press_becomes_a_drag_after_4_px(cx: &mut TestAppContext) {
    for place in PLACES {
        let mut hand = Hand::open(cx, place, Setting::Inherit);
        assert_becomes_a_drag_after(&mut hand, place, 4.);
    }
}

/// Without the setting, a drag begins after 2 px, as it did before.
#[sitka_gpui::test]
fn a_press_becomes_a_drag_after_2_px_with_the_setting_off(cx: &mut TestAppContext) {
    for place in PLACES {
        let own = OwnDrag {
            drag_distance: false.into(),
            ..Default::default()
        };
        let mut hand = Hand::open_with(cx, place, own);
        assert_becomes_a_drag_after(&mut hand, place, 2.);
    }
}

#[sitka_gpui::test]
fn a_component_has_its_own_distance_over_the_applications(cx: &mut TestAppContext) {
    cx.update(|cx| Behavior::global_mut(cx).drag_distance = px(7.).into());
    for place in PLACES {
        let mut hand = Hand::open(cx, place, Setting::Inherit);
        assert_becomes_a_drag_after(&mut hand, place, 7.);
        for (own, expected) in [(px(10.).into(), 10.), (true.into(), 7.), (false.into(), 2.)] {
            let own: Setting<DragDistance> = own;
            let own = OwnDrag {
                drag_distance: own,
                ..Default::default()
            };
            let mut hand = Hand::open_with(hand.cx, place, own);
            assert_becomes_a_drag_after(&mut hand, place, expected);
        }
    }
}
