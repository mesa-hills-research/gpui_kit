//! A slider's range, steps, keys, and focus in a real window.
mod common;
use std::{cell::RefCell, rc::Rc};

use sitka_gpui::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use sitka_gpui::component::{Theme, WindowExt as _};
use sitka_gpui::test::TestWindowExt;
use sitka_gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Entity, Focusable as _, InputEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Role, Subscription,
    TestAppContext, TouchDragEvent, TouchPhase, Window, div, point, prelude::*, px, size,
};

/// The values a slider emitted, with whether each was a release.
type Heard = Rc<RefCell<Vec<(bool, SliderValue)>>>;

struct Price {
    slider: Entity<SliderState>,
    disabled: bool,
    released: bool,
    _heard: Subscription,
}

impl Render for Price {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().child(
            Slider::new(&self.slider)
                .accessibility_label("Price")
                .disabled(self.disabled)
                .w(px(200.)),
        )
    }
}

fn open(
    cx: &mut TestAppContext,
    disabled: bool,
    state: SliderState,
) -> (AnyWindowHandle, Entity<SliderState>, Heard) {
    cx.update(sitka_gpui::init);
    let heard = Heard::default();
    let (window, view) = common::open_window(cx, Some(size(px(400.), px(200.))), |_, cx| {
        let slider = cx.new(|_| state);
        let heard = heard.clone();
        cx.new(|cx| Price {
            _heard: cx.subscribe(&slider, move |_, _, event, _| {
                heard.borrow_mut().push(match event {
                    SliderEvent::Change(value) => (false, *value),
                    SliderEvent::Release(value) => (true, *value),
                });
            }),
            slider,
            disabled,
            released: false,
        })
    });
    let slider = cx.read(|cx| view.read(cx).slider.clone());
    (window.into(), slider, heard)
}

/// Presses each key on the focused slider and returns the value after it.
fn press_each(
    window: AnyWindowHandle,
    slider: &Entity<SliderState>,
    keys: &[&str],
    cx: &mut TestAppContext,
) -> Vec<f32> {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        keys.iter()
            .map(|key| {
                window.press(key, cx);
                slider.read(cx).value().end()
            })
            .collect()
    })
    .unwrap()
}

#[sitka_gpui::test]
fn tab_reaches_a_slider_and_the_keys_move_it(cx: &mut TestAppContext) {
    let state = SliderState::new().max(200.).step(5.).default_value(100.);
    let (window, slider, heard) = open(cx, false, state);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.focus_next(cx);
        window.render_frame(cx);
        assert!(slider.focus_handle(cx).is_focused(window));
        let found = window.find(("slider", slider.entity_id()));
        assert_eq!(found.role(), Some(Role::Slider));
        assert_eq!(found.label(), Some("Price"));
        assert_eq!(found.focused(), Some(true));
    })
    .unwrap();
    assert_eq!(
        press_each(
            window,
            &slider,
            &[
                "right", "up", "left", "down", "pageup", "pagedown", "end", "right", "home",
                "left",
            ],
            cx,
        ),
        [105., 110., 105., 100., 120., 100., 200., 200., 0., 0.],
    );
    // A key says what it did as a drag does, and one with no effect is silent.
    let heard = heard.borrow();
    assert_eq!(heard.len(), 16);
    assert_eq!(heard[0], (false, SliderValue::Single(105.)));
    assert_eq!(heard[1], (true, SliderValue::Single(105.)));
}

#[sitka_gpui::test]
fn a_press_focuses_the_slider(cx: &mut TestAppContext) {
    let (window, slider, _) = open(cx, false, SliderState::new());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click_at("slider-bar-container", point(px(100.), px(12.)), cx);
        assert!(slider.focus_handle(cx).is_focused(window));
        let value = slider.read(cx).value().end();
        window.press("right", cx);
        assert_eq!(slider.read(cx).value().end(), value + 1.);
    })
    .unwrap();
}

#[sitka_gpui::test]
fn a_disabled_slider_takes_neither_focus_nor_keys(cx: &mut TestAppContext) {
    let (window, slider, heard) = open(cx, true, SliderState::new().default_value(50.));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.focus_next(cx);
        assert!(!slider.focus_handle(cx).is_focused(window));
        slider.focus_handle(cx).focus(window, cx);
        window.press("right", cx);
        assert_eq!(slider.read(cx).value(), SliderValue::Single(50.));
    })
    .unwrap();
    assert!(heard.borrow().is_empty());
}

#[sitka_gpui::test]
fn each_thumb_of_a_range_has_its_own_focus(cx: &mut TestAppContext) {
    let state = SliderState::new().default_value((20., 30.));
    let (window, slider, _) = open(cx, false, state);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find(("slider", slider.entity_id())).role(),
            Some(Role::Group)
        );
        window.focus_next(cx);
        window.render_frame(cx);
        assert_eq!(window.find(("slider-thumb", 1u32)).focused(), Some(true));
        window.press("right", cx);
        assert_eq!(slider.read(cx).value(), SliderValue::Range(21., 30.));
        // A thumb stops at the other one.
        window.press("end", cx);
        assert_eq!(slider.read(cx).value(), SliderValue::Range(30., 30.));
        window.press("tab", cx);
        assert_eq!(window.find(("slider-thumb", 0u32)).focused(), Some(true));
        window.press("right", cx);
        assert_eq!(slider.read(cx).value(), SliderValue::Range(30., 31.));
    })
    .unwrap();
}

/// Presses the track at each fraction of its length and returns the values.
fn click_each(
    window: AnyWindowHandle,
    slider: &Entity<SliderState>,
    fractions: &[f32],
    cx: &mut TestAppContext,
) -> Vec<f32> {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let track = window.find("slider-bar-container").bounds();
        fractions
            .iter()
            .map(|fraction| {
                let at = point(track.size.width * *fraction, track.size.height / 2.);
                window.click_at("slider-bar-container", at, cx);
                slider.read(cx).value().end()
            })
            .collect()
    })
    .unwrap()
}

#[sitka_gpui::test]
fn steps_count_from_the_minimum(cx: &mut TestAppContext) {
    let state = SliderState::new()
        .min(1.)
        .max(10.)
        .step(2.)
        .default_value(5.);
    let (window, slider, _) = open(cx, false, state);
    assert_eq!(
        click_each(window, &slider, &[0.01, 0.3, 0.55, 0.99], cx),
        [1., 3., 5., 9.]
    );
    assert_eq!(
        press_each(window, &slider, &["right", "home", "right"], cx),
        [9., 1., 3.]
    );
}

#[sitka_gpui::test]
fn a_fractional_step_gives_the_values_it_names(cx: &mut TestAppContext) {
    let state = SliderState::new().max(15.).step(0.1).default_value(0.7);
    let (window, slider, _) = open(cx, false, state);
    cx.update_window(window, |_, window, cx| {
        slider.focus_handle(cx).focus(window, cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(
        press_each(window, &slider, &["right", "right", "end", "left"], cx),
        [0.8, 0.9, 15., 14.9]
    );
}

#[sitka_gpui::test]
fn a_step_of_zero_takes_any_value(cx: &mut TestAppContext) {
    let (window, slider, _) = open(cx, false, SliderState::new().step(0.));
    let values = click_each(window, &slider, &[0.333, 0.99], cx);
    assert!((values[0] - 33.3).abs() < 1., "{values:?}");
    assert!((values[1] - 99.).abs() < 1., "{values:?}");
    assert_eq!(
        press_each(window, &slider, &["home", "right"], cx),
        [0., 1.]
    );
}

#[sitka_gpui::test]
fn the_range_of_a_slider_on_screen_can_change(cx: &mut TestAppContext) {
    let (window, slider, _) = open(cx, false, SliderState::new().default_value(80.));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let before = window.find(("slider-thumb", 0u32)).bounds();
        slider.update(cx, |slider, cx| slider.set_range(0., 160., cx));
        window.render_frame(cx);
        let after = window.find(("slider-thumb", 0u32)).bounds();
        assert!(after.left() < before.left());
        assert_eq!(slider.read(cx).value(), SliderValue::Single(80.));
        slider.update(cx, |slider, cx| slider.set_step(10., cx));
        slider.focus_handle(cx).focus(window, cx);
        window.press("right", cx);
        assert_eq!(slider.read(cx).value(), SliderValue::Single(90.));
        // An empty range holds only its minimum.
        slider.update(cx, |slider, cx| slider.set_range(5., 1., cx));
        window.render_frame(cx);
        window.press("right", cx);
        assert_eq!(slider.read(cx).value(), SliderValue::Single(5.));
    })
    .unwrap();
}

#[sitka_gpui::test]
fn the_thumb_is_centred_on_the_track_at_every_font_size(cx: &mut TestAppContext) {
    let (window, _, _) = open(cx, false, SliderState::new().default_value(50.));
    for font_size in [12., 16., 24., 32.] {
        cx.update(|cx| Theme::global_mut(cx).font_size = px(font_size));
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.render_frame(cx);
            let track = window.find("slider-bar-container").bounds().center();
            let thumb = window.find(("slider-thumb", 0u32)).bounds();
            assert_eq!(thumb.size, size(px(font_size), px(font_size)));
            let off = thumb.center() - track;
            assert!(
                off.x.abs() < px(0.6) && off.y.abs() < px(0.6),
                "{off:?} at {font_size} px"
            );
        })
        .unwrap();
    }
}

/// The thumb is on the value's step and not between two of them, and only a new value is reported.
#[sitka_gpui::test]
fn a_dragged_thumb_goes_from_step_to_step(cx: &mut TestAppContext) {
    let state = SliderState::new().max(100.).step(10.);
    let (window, slider, heard) = open(cx, false, state);
    let hand = Hand::on(window, &slider, cx);
    hand.press(hand.at(21., 0.), cx);
    for percent in [22., 24., 27., 29., 33.] {
        hand.drag(hand.at(percent, 0.), cx);
        let (value, thumb) = slider.read_with(cx, |slider, _| {
            (slider.value().end(), slider.percentage().end * 100.)
        });
        assert!((value - thumb).abs() < 0.01, "{value} at {thumb}%");
    }
    let changes: Vec<_> = heard
        .borrow()
        .iter()
        .map(|(_, value)| value.end())
        .collect();
    assert_eq!(changes, [20., 30.]);
}

/// A pointer on a slider that's drawn after each of its events.
struct Hand {
    window: AnyWindowHandle,
    track: Bounds<Pixels>,
}

impl Hand {
    fn on(window: AnyWindowHandle, slider: &Entity<SliderState>, cx: &mut TestAppContext) -> Self {
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        let track = slider.read_with(cx, |slider, _| slider.bounds());
        Self { window, track }
    }

    /// `percent` of the way along the track, and `below` px under its middle.
    fn at(&self, percent: f32, below: f32) -> Point<Pixels> {
        let along = self.track.size.width * (percent / 100.);
        point(self.track.left() + along, self.track.center().y + px(below))
    }

    fn send(&self, event: impl InputEvent, cx: &mut TestAppContext) {
        cx.update_window(self.window, |_, window, cx| {
            window.dispatch_event(event.to_platform_input(), cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn press(&self, at: Point<Pixels>, cx: &mut TestAppContext) {
        let press = MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            click_count: 1,
            ..Default::default()
        };
        self.send(press, cx);
    }

    fn drag(&self, to: Point<Pixels>, cx: &mut TestAppContext) {
        let moved = MouseMoveEvent {
            position: to,
            pressed_button: Some(MouseButton::Left),
            modifiers: Default::default(),
        };
        self.send(moved, cx);
    }

    fn release(&self, at: Point<Pixels>, cx: &mut TestAppContext) {
        let release = MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            click_count: 1,
            ..Default::default()
        };
        self.send(release, cx);
    }
}

const fn change(value: f32) -> (bool, SliderValue) {
    (false, SliderValue::Single(value))
}

const fn release(value: f32) -> (bool, SliderValue) {
    (true, SliderValue::Single(value))
}

#[sitka_gpui::test]
fn a_thumb_keeps_its_distance_from_the_pointer(cx: &mut TestAppContext) {
    let state = SliderState::new().step(1.).default_value(50.);
    let (window, slider, heard) = open(cx, false, state);
    let hand = Hand::on(window, &slider, cx);
    // 3% is 6 px from the middle of the thumb, which is 16 px wide.
    hand.press(hand.at(53., 0.), cx);
    hand.drag(hand.at(53.2, 100.), cx);
    assert!(heard.borrow().is_empty());
    hand.drag(hand.at(63., 200.), cx);
    hand.drag(hand.at(400., 200.), cx);
    hand.release(hand.at(400., 200.), cx);
    assert_eq!(*heard.borrow(), [change(60.), change(100.), release(100.)]);
    // What comes after the release moves nothing.
    hand.drag(hand.at(10., 0.), cx);
    assert_eq!(heard.borrow().len(), 3);
}

#[sitka_gpui::test]
fn a_press_on_the_track_of_a_range_goes_on_as_a_drag(cx: &mut TestAppContext) {
    let state = SliderState::new().step(10.).default_value((20., 70.));
    let (window, slider, heard) = open(cx, false, state);
    let hand = Hand::on(window, &slider, cx);
    hand.press(hand.at(50., 0.), cx);
    hand.drag(hand.at(61., 0.), cx);
    hand.release(hand.at(61., 0.), cx);
    hand.press(hand.at(31., 0.), cx);
    // It stops at the other thumb.
    hand.drag(hand.at(90., 0.), cx);
    hand.release(hand.at(90., 0.), cx);
    let range = |is_release, start, end| (is_release, SliderValue::Range(start, end));
    assert_eq!(
        *heard.borrow(),
        [
            range(false, 20., 50.),
            range(false, 20., 60.),
            range(true, 20., 60.),
            range(false, 30., 60.),
            range(false, 60., 60.),
            range(true, 60., 60.),
        ]
    );
}

#[sitka_gpui::test]
fn thumbs_in_one_place_come_apart_in_either_direction(cx: &mut TestAppContext) {
    let state = SliderState::new().step(10.).default_value((50., 50.));
    let (window, slider, _) = open(cx, false, state);
    let hand = Hand::on(window, &slider, cx);
    for (to, expected, is_start) in [(20., (20., 50.), true), (80., (50., 80.), false)] {
        hand.press(hand.at(50., 0.), cx);
        hand.drag(hand.at(51., 0.), cx);
        hand.drag(hand.at(to, 0.), cx);
        hand.release(hand.at(to, 0.), cx);
        cx.update_window(window, |_, window, cx| {
            let slider = slider.read(cx);
            assert_eq!(slider.value(), expected.into());
            let thumb = slider.thumb_focus_handle(is_start, cx);
            assert!(thumb.is_focused(window), "{to}");
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            slider.update(cx, |slider, cx| slider.set_value((50., 50.), window, cx));
        })
        .unwrap();
    }
}

#[sitka_gpui::test]
fn escape_puts_back_the_value_from_before_a_drag(cx: &mut TestAppContext) {
    let state = SliderState::new().step(10.).default_value(40.);
    let (window, slider, heard) = open(cx, false, state);
    let hand = Hand::on(window, &slider, cx);
    for start in [40., 70.] {
        heard.borrow_mut().clear();
        hand.press(hand.at(start, 0.), cx);
        hand.drag(hand.at(80., 0.), cx);
        assert_eq!(press_each(window, &slider, &["escape"], cx), [40.]);
        assert_eq!(heard.borrow().last(), Some(&change(40.)));
        let before = heard.borrow().len();
        hand.drag(hand.at(20., 0.), cx);
        hand.release(hand.at(20., 0.), cx);
        assert_eq!(heard.borrow().len(), before);
    }
    // Without a new value there's nothing to put back.
    heard.borrow_mut().clear();
    hand.press(hand.at(40., 0.), cx);
    assert_eq!(press_each(window, &slider, &["escape"], cx), [40.]);
    hand.release(hand.at(40., 0.), cx);
    assert!(heard.borrow().is_empty());
}

#[sitka_gpui::test]
fn escape_during_a_drag_leaves_the_dialog_open(cx: &mut TestAppContext) {
    struct Page;
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }
    cx.update(sitka_gpui::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (window, _) = common::open_window(cx, None, |_, cx| cx.new(|_| Page));
    let window = window.into();
    let slider = cx.new(|_| SliderState::new().default_value(40.));
    let in_dialog = slider.clone();
    cx.update_window(window, |_, window, cx| {
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("Copies")
                .press_guard(false)
                .child(Slider::new(&in_dialog))
        });
    })
    .unwrap();
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
    let hand = Hand::on(window, &slider, cx);
    hand.press(hand.at(40., 0.), cx);
    hand.drag(hand.at(80., 0.), cx);
    assert_eq!(press_each(window, &slider, &["escape"], cx), [40.]);
    let is_open = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    };
    assert!(is_open(cx));
    hand.release(hand.at(80., 0.), cx);
    press_each(window, &slider, &["escape"], cx);
    assert!(!is_open(cx));
}

#[sitka_gpui::test]
fn a_drag_ends_when_its_release_is_missed(cx: &mut TestAppContext) {
    let (window, slider, heard) = open(cx, false, SliderState::new().default_value(40.));
    let hand = Hand::on(window, &slider, cx);
    hand.press(hand.at(40., 0.), cx);
    hand.drag(hand.at(60., 0.), cx);
    let hover = MouseMoveEvent {
        position: hand.at(90., 0.),
        ..Default::default()
    };
    hand.send(hover, cx);
    assert_eq!(*heard.borrow(), [change(60.), release(60.)]);
    assert!(!cx.read(|cx| slider.read(cx).is_thumb_held(false)));
}

#[sitka_gpui::test]
fn a_finger_that_the_system_takes_puts_the_value_back(cx: &mut TestAppContext) {
    let state = SliderState::new().step(10.).default_value(40.);
    let (window, slider, heard) = open(cx, false, state);
    let hand = Hand::on(window, &slider, cx);
    let start_position = hand.at(43., 0.);
    for (phase, percent) in [
        (TouchPhase::Started, 43.),
        (TouchPhase::Moved, 73.),
        (TouchPhase::Cancelled, 73.),
        (TouchPhase::Moved, 90.),
    ] {
        let finger = TouchDragEvent {
            phase,
            start_position,
            position: hand.at(percent, 0.),
        };
        hand.send(finger, cx);
    }
    assert_eq!(*heard.borrow(), [change(70.), change(40.)]);
}

/// A pointer that lets go after its slider was disabled tells it nothing. The value stays and is reported.
#[sitka_gpui::test]
fn a_slider_that_is_disabled_during_a_drag_stays_where_it_is(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (window, view) = common::open_window(cx, None, |_, cx| {
        let slider = cx.new(|_| SliderState::new().default_value(40.));
        cx.new(|cx| Price {
            _heard: cx.subscribe(&slider, |price: &mut Price, _, event, _| {
                price.released |= matches!(event, SliderEvent::Release(_));
            }),
            slider,
            disabled: false,
            released: false,
        })
    });
    let slider = cx.read(|cx| view.read(cx).slider.clone());
    let hand = Hand::on(window.into(), &slider, cx);
    hand.press(hand.at(40., 0.), cx);
    hand.drag(hand.at(60., 0.), cx);
    view.update(cx, |price, cx| {
        price.disabled = true;
        cx.notify();
    });
    hand.drag(hand.at(80., 0.), cx);
    hand.release(hand.at(80., 0.), cx);
    cx.read(|cx| {
        assert_eq!(slider.read(cx).value(), SliderValue::Single(60.));
        assert!(view.read(cx).released);
    });
}
