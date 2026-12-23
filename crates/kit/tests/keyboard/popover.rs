use super::*;
use sitka_gpui::{Entity, KeyBinding, actions};

actions!(keyboard_test, [OpenFolder]);
use sitka_gpui::component::{
    WindowExt as _,
    button::Button,
    checkbox::Checkbox,
    input::{Input, InputState},
    popover::Popover,
};

/// A popover with a button and a checkbox in it.
fn share(log: &Log) -> Popover {
    let changes = log.clone();
    let (copy, notify) = (log.clone(), log.clone());
    Popover::new("popover")
        .trigger(Button::new("share").label("Share"))
        .on_open_change(move |open, _, _| say(&changes, if *open { "open" } else { "close" }))
        .content(move |_, _, _| {
            let (copy, notify) = (copy.clone(), notify.clone());
            div()
                .child(
                    Button::new("copy")
                        .label("Copy link")
                        .on_click(move |_, _, _| say(&copy, "copy")),
                )
                .child(
                    Checkbox::new("notify")
                        .label("Tell people")
                        .on_click(move |_, _, _| say(&notify, "notify")),
                )
        })
}

#[sitka_gpui::test]
fn enter_and_space_open_a_popover_and_reach_the_controls_in_it(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let log = Log::default();
        let window = open(cx, {
            let log = log.clone();
            move |_, _| share(&log)
        });
        press(cx, window, &["tab", key, "tab", key, "tab", "space"]);
        assert_eq!(*log.borrow(), ["open", "copy", "notify"], "{key}");

        press(cx, window, &["escape"]);
        assert_eq!(log.borrow().last(), Some(&"close"), "{key}");
        cx.update_window(window, |_, window, _| {
            assert_eq!(window.find("share").focused(), Some(true), "{key}");
        })
        .unwrap();
        press(cx, window, &[key]);
        assert_eq!(log.borrow().last(), Some(&"open"), "{key}");
    }
}

/// Enter in a popover is the popover's, even when nothing in it uses the key. A dialog around
/// the popover doesn't confirm.
#[sitka_gpui::test]
fn enter_in_a_popover_leaves_the_dialog_around_it_alone(cx: &mut TestAppContext) {
    let log = Log::default();
    let window = open(cx, |_, _| div().size_full());
    cx.update_window(window, |_, window, cx| {
        let name: Entity<InputState> = cx.new(|cx| InputState::new(window, cx));
        let log = log.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let (ok, changes, name) = (log.clone(), log.clone(), name.clone());
            dialog
                .title("New folder")
                .close_button(false)
                .on_ok(move |_, _, _| {
                    say(&ok, "confirm");
                    true
                })
                .child(
                    Popover::new("popover")
                        .trigger(Button::new("name").label("Name"))
                        .on_open_change(move |open, _, _| {
                            say(&changes, if *open { "open" } else { "close" })
                        })
                        .content(move |_, _, _| Input::new(&name).id("field").w(px(200.))),
                )
        });
    })
    .unwrap();
    settle(cx, window);

    // On the trigger, on the popover itself, and in its field.
    press(cx, window, &["tab", "enter", "enter", "tab", "enter"]);
    assert_eq!(*log.borrow(), ["open"]);

    press(cx, window, &["escape"]);
    assert_eq!(*log.borrow(), ["open", "close"]);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("dialog").is_some());
    })
    .unwrap();
}

/// An application's own Enter around a popover doesn't hear what's pressed inside.
#[sitka_gpui::test]
fn enter_stays_inside_a_popover(cx: &mut TestAppContext) {
    let log = Log::default();
    let window = open(cx, {
        let log = log.clone();
        move |_, _| {
            let opened = log.clone();
            div()
                .key_context("Folders")
                .on_action(move |_: &OpenFolder, _, _| say(&opened, "open folder"))
                .child(share(&log))
        }
    });
    cx.update(|cx| cx.bind_keys([KeyBinding::new("enter", OpenFolder, Some("Folders"))]));
    press(cx, window, &["tab", "space", "tab", "enter"]);
    assert_eq!(*log.borrow(), ["open", "copy"]);
}

/// Holding Enter on the trigger opens the popover once, and presses nothing in it.
#[sitka_gpui::test]
fn a_held_enter_opens_a_popover_once(cx: &mut TestAppContext) {
    let log = Log::default();
    let window = open_with(cx, |_, cx| {
        let inside = cx.focus_handle();
        let log = log.clone();
        move |_, _| {
            let (changes, copy) = (log.clone(), log.clone());
            let (focus, inside) = (inside.clone(), inside.clone());
            Popover::new("popover")
                .trigger(Button::new("share").label("Share"))
                .on_open_change(move |open, window, cx| {
                    say(&changes, if *open { "open" } else { "close" });
                    focus.focus(window, cx);
                })
                .content(move |_, _, _| {
                    let log = copy.clone();
                    sitka_gpui::base::Button::new("copy")
                        .track_focus(&inside)
                        .on_click(move |_, _, _| say(&log, "copy"))
                })
        }
    });
    press(cx, window, &["tab"]);
    hold(cx, window, "enter");
    assert_eq!(*log.borrow(), ["open"]);
    press(cx, window, &["enter"]);
    assert_eq!(*log.borrow(), ["open", "copy"]);
}
