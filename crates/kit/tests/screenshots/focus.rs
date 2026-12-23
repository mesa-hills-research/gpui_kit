//! When a control shows that it has the focus, or that it's pressed. These compare pictures of the
//! same window with each other, so they have no goldens.
use super::*;
use sitka_gpui::component::{
    FocusableExt as _,
    button::Toggle,
    checkbox::Checkbox,
    popover::Popover,
    radio::Radio,
    select::{SearchableVec, Select, SelectState},
    slider::{Slider, SliderState},
    switch::Switch,
};
use sitka_gpui::{AnyElement, FocusHandle, MouseMoveEvent, Pixels, Point, point};

struct Controls {
    focus: FocusHandle,
    build: fn(&Entity<SelectState<SearchableVec<&'static str>>>) -> AnyElement,
    select: Entity<SelectState<SearchableVec<&'static str>>>,
}

impl Render for Controls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx)
            .track_focus(&self.focus)
            .child(div().flex().child((self.build)(&self.select)))
    }
}

type Build = fn(&Entity<SelectState<SearchableVec<&'static str>>>) -> AnyElement;

/// Every control here draws the same after a click as before it.
const CONTROLS: [(&str, Build); 6] = [
    ("button", |_| {
        Button::new("control").label("Save").into_any_element()
    }),
    ("toggle", |_| {
        Toggle::new("control").label("Bold").into_any_element()
    }),
    ("checkbox", |_| {
        Checkbox::new("control").label("Shared").into_any_element()
    }),
    ("radio", |_| {
        Radio::new("control").label("Local").into_any_element()
    }),
    ("switch", |_| {
        Switch::new("control").label("Pinned").into_any_element()
    }),
    ("select", |select| {
        div()
            .w(px(160.))
            .child(Select::new(select))
            .into_any_element()
    }),
];

const AT: Point<Pixels> = Point {
    x: px(30.),
    y: px(26.),
};

fn window(app: &mut ScreenshotApp, build: Build) -> AnyWindowHandle {
    app.update(|cx| cx.set_reduce_motion(true));
    open(app, (260., 200.), SCALE, |window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Controls {
            focus,
            build,
            select: cx.new(|cx| {
                SelectState::new(SearchableVec::new(vec!["Red", "Blue"]), None, window, cx)
            }),
        }
    })
}

fn send(app: &mut ScreenshotApp, window: AnyWindowHandle, event: sitka_gpui::PlatformInput) {
    act(app, window, |window, cx| {
        window.dispatch_event(event, cx);
    });
    app.run_until_parked();
    act(app, window, |window, cx| window.render_frame(cx));
}

fn move_to(app: &mut ScreenshotApp, window: AnyWindowHandle, position: Point<Pixels>) {
    let event = MouseMoveEvent {
        position,
        pressed_button: None,
        modifiers: Modifiers::default(),
    };
    send(app, window, event.to_platform_input());
}

fn press(app: &mut ScreenshotApp, window: AnyWindowHandle, button: MouseButton) {
    let event = MouseDownEvent {
        button,
        position: AT,
        click_count: 1,
        ..Default::default()
    };
    send(app, window, event.to_platform_input());
}

fn release(app: &mut ScreenshotApp, window: AnyWindowHandle, button: MouseButton) {
    let event = MouseUpEvent {
        button,
        position: AT,
        click_count: 1,
        ..Default::default()
    };
    send(app, window, event.to_platform_input());
}

fn picture(app: &mut ScreenshotApp, window: AnyWindowHandle) -> Vec<u8> {
    app.capture(window).unwrap().image.into_raw()
}

#[test]
fn only_the_keyboard_draws_a_focus_ring() {
    let away = point(px(250.), px(190.));
    for (name, build) in CONTROLS {
        let mut app = app(ThemeMode::Light);
        let window = window(&mut app, build);
        move_to(&mut app, window, away);
        let before = picture(&mut app, window);

        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            move_to(&mut app, window, AT);
            press(&mut app, window, button);
            release(&mut app, window, button);
            if name == "select" && button == MouseButton::Left {
                // The list is open. Clicking the same place closes it.
                press(&mut app, window, button);
                release(&mut app, window, button);
            }
            move_to(&mut app, window, away);
            assert!(
                picture(&mut app, window) == before,
                "{name} after {button:?}"
            );
        }

        act(&mut app, window, |window, cx| {
            if window.focused(cx).is_none() {
                window.focus_next(cx);
            }
            window.press("tab", cx);
        });
        let ringed = picture(&mut app, window);
        assert!(ringed != before, "{name} after Tab");
        // The mouse may be nudged by accident. A press isn't.
        move_to(&mut app, window, away + point(px(1.), px(0.)));
        assert!(picture(&mut app, window) == ringed, "{name} after a nudge");
        let blank = MouseDownEvent {
            position: away,
            click_count: 1,
            ..Default::default()
        };
        send(&mut app, window, blank.to_platform_input());
        assert!(picture(&mut app, window) == before, "{name} after a press");
    }
}

struct Level(Entity<SliderState>);

impl Render for Level {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx).child(Slider::new(&self.0).w(px(160.)))
    }
}

/// A slider's ring shows as the other controls' does.
#[test]
fn a_nudge_of_the_mouse_keeps_a_sliders_focus_ring() {
    let away = point(px(250.), px(190.));
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (260., 200.), SCALE, |_, cx| {
        Level(cx.new(|_| SliderState::new()))
    });
    move_to(&mut app, window, away);
    let before = picture(&mut app, window);
    act(&mut app, window, |window, cx| window.press("tab", cx));
    let ringed = picture(&mut app, window);
    assert!(ringed != before);
    move_to(&mut app, window, away + point(px(1.), px(0.)));
    assert!(picture(&mut app, window) == ringed);
    press(&mut app, window, MouseButton::Right);
    assert!(picture(&mut app, window) == before);
}

/// A right or middle press does nothing to a button.
#[test]
fn only_the_left_button_presses_a_button() {
    let mut app = app(ThemeMode::Light);
    let window = window(&mut app, CONTROLS[0].1);
    move_to(&mut app, window, AT);
    let hovered = picture(&mut app, window);
    for (button, is_pressed) in [
        (MouseButton::Right, false),
        (MouseButton::Middle, false),
        (MouseButton::Left, true),
    ] {
        press(&mut app, window, button);
        assert_eq!(
            picture(&mut app, window) != hovered,
            is_pressed,
            "{button:?}"
        );
        release(&mut app, window, button);
    }
}

/// Relief and Connected shade a pressed track, as they shade a pressed button.
#[test]
fn a_pressed_switch_is_shaded() {
    for style in ["relief", "connected"] {
        let mut app = app(ThemeMode::Light);
        app.update(|cx| {
            let config = serde_json::json!({"colors": {"control.style": style}});
            Theme::global_mut(cx).apply_config(&Rc::new(serde_json::from_value(config).unwrap()));
        });
        let window = window(&mut app, |_| {
            Switch::new("control").focus_ring(false).into_any_element()
        });
        move_to(&mut app, window, AT);
        let hovered = picture(&mut app, window);
        press(&mut app, window, MouseButton::Left);
        assert!(picture(&mut app, window) != hovered, "{style}");
    }
}

/// A Select opens with its press, and the press can end outside it. In Relief it's raised again once the
/// list has closed.
#[test]
fn a_select_is_raised_again_after_its_list_was_dragged_away_from() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| {
        let config = serde_json::json!({"colors": {"control.style": "relief"}});
        Theme::global_mut(cx).apply_config(&Rc::new(serde_json::from_value(config).unwrap()));
    });
    let window = window(&mut app, |select| {
        div()
            .w(px(160.))
            .child(Select::new(select))
            .into_any_element()
    });
    let away = point(px(250.), px(190.));
    move_to(&mut app, window, away);
    let before = picture(&mut app, window);

    move_to(&mut app, window, AT);
    press(&mut app, window, MouseButton::Left);
    assert!(picture(&mut app, window) != before);
    let dragged = MouseMoveEvent {
        position: away,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::default(),
    };
    send(&mut app, window, dragged.to_platform_input());
    let released = MouseUpEvent {
        position: away,
        click_count: 1,
        ..Default::default()
    };
    send(&mut app, window, released.to_platform_input());
    assert!(picture(&mut app, window) == before);
}

/// An item's check takes the place of its icon.
#[test]
fn a_checked_item_with_an_icon_shows_the_check() {
    let menu = |icon: Option<IconName>, is_checked| {
        let mut app = app(ThemeMode::Light);
        let window = open(&mut app, (260., 80.), SCALE, |window, cx| Menu {
            menu: PopupMenu::build(window, cx, |menu, _, _| {
                let item = PopupMenuItem::new("Pin").checked(is_checked);
                menu.item(match icon {
                    Some(icon) => item.icon(icon),
                    None => item,
                })
            }),
        });
        picture(&mut app, window)
    };
    let checked = menu(None, true);
    assert!(menu(Some(IconName::Star), true) == checked);
    assert!(menu(Some(IconName::Star), false) != checked);
}

/// A button with a popover.
struct Triggers;

impl Render for Triggers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx).child(
            Popover::new("share")
                .trigger(Button::new("control").ghost().label("Share"))
                .child("Anyone with the link"),
        )
    }
}

/// The mouse leaves the button for its popover, and Escape closes that.
#[test]
fn a_button_whose_popup_closed_isnt_highlighted() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| {
        cx.set_reduce_motion(true);
        let config = serde_json::json!({"colors": {"accent.foreground": "#ff0000"}});
        Theme::global_mut(cx).apply_config(&Rc::new(serde_json::from_value(config).unwrap()));
    });
    let window = open(&mut app, (260., 200.), SCALE, |_, _| Triggers);
    let before = picture(&mut app, window);
    move_to(&mut app, window, AT);
    press(&mut app, window, MouseButton::Left);
    release(&mut app, window, MouseButton::Left);
    move_to(&mut app, window, AT + point(px(0.), px(50.)));
    act(&mut app, window, |window, cx| {
        window.press("escape", cx);
        window.blur(cx);
    });
    app.run_until_parked();
    assert!(picture(&mut app, window) == before);
}
