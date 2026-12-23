//! What tells a person how things are, such as notifications.

mod common;

use std::{cell::Cell, rc::Rc, time::Duration};

use common::scene::{act, draw, open};
use sitka_gpui::base::test_support::snapshots;
use sitka_gpui::component::{
    Placement, WindowExt as _, button::Button, notification::Notification,
};
use sitka_gpui::test::TestWindowExt as _;
use sitka_gpui::{AnyWindowHandle, Bounds, Pixels, TestAppContext, div, prelude::*};

/// The names, focus, and places of the close buttons.
fn close_buttons(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
) -> Vec<(Option<String>, Option<bool>, Bounds<Pixels>)> {
    act(cx, window, |window, _| {
        let mut elements = snapshots(window);
        elements.retain(|element| element.path().last() == Some(&"close".into()));
        let buttons = elements.iter().map(|button| {
            let name = button.label().map(str::to_string);
            (name, button.focused(), button.bounds())
        });
        buttons.collect()
    })
}

fn open_page(cx: &mut TestAppContext) -> AnyWindowHandle {
    let window = open(cx, |_, _| {
        |_, _| {
            div()
                .child(Button::new("save").label("Save"))
                .into_any_element()
        }
    });
    cx.update(|cx| {
        let behavior = sitka_gpui::base::behavior::Behavior::global_mut(cx);
        behavior.press_guard = false.into();
    });
    window
}

#[sitka_gpui::test]
fn a_sheet_and_a_notification_can_always_be_closed_by_name(cx: &mut TestAppContext) {
    let window = open_page(cx);
    act(cx, window, |window, cx| {
        window.open_sheet_at(Placement::Right, cx, |sheet, _, _| sheet.title("Details"));
    });
    let [(name, _, _)] = &close_buttons(cx, window)[..] else {
        panic!("one button");
    };
    assert_eq!(name.as_deref(), Some("Close"));
    act(cx, window, |window, cx| window.close_sheet(cx));

    act(cx, window, |window, cx| {
        window.push_notification("Saved", cx);
    });
    // The mouse is nowhere near.
    let [(name, focused, _)] = &close_buttons(cx, window)[..] else {
        panic!("one button");
    };
    assert_eq!(name.as_deref(), Some("Close"));
    assert_eq!(*focused, Some(false));
}

#[sitka_gpui::test]
fn a_notification_is_one_text_for_screen_readers(cx: &mut TestAppContext) {
    let window = open_page(cx);
    act(cx, window, |window, cx| {
        let note = Notification::error("The disk is full.").title("Couldn't save");
        window.push_notification(note, cx);
    });
    act(cx, window, |window, _| {
        let elements = snapshots(window);
        let texts = elements.iter().filter_map(|it| it.value());
        let texts: Vec<_> = texts.collect();
        assert_eq!(texts, ["Couldn't save\nThe disk is full."]);
    });
}

#[sitka_gpui::test]
fn the_focus_goes_back_when_its_notification_closes(cx: &mut TestAppContext) {
    let window = open_page(cx);
    let closed = Rc::new(Cell::new(0));
    act(cx, window, |window, cx| {
        for text in ["First", "Second"] {
            let closed = closed.clone();
            let note = Notification::new()
                .message(text)
                .on_close(move |_, _| closed.set(closed.get() + 1));
            window.push_notification(note, cx);
        }
    });
    let is_saved_focused = |cx: &mut TestAppContext| {
        act(cx, window, |window, _| {
            window.find("save").focused() == Some(true)
        })
    };
    act(cx, window, |window, cx| window.press("tab", cx));
    assert!(is_saved_focused(cx));
    // From one notification to the other.
    for _ in 0..2 {
        act(cx, window, |window, cx| window.press("tab", cx));
        assert!(!is_saved_focused(cx));
        let buttons = close_buttons(cx, window);
        let focused = buttons
            .iter()
            .filter(|(_, focused, _)| *focused == Some(true));
        assert_eq!(focused.count(), 1);
    }
    // The time stands still while the focus is there.
    cx.executor().advance_clock(Duration::from_secs(20));
    draw(cx, window);
    assert_eq!(closed.get(), 0);

    act(cx, window, |window, cx| window.press("enter", cx));
    assert!(is_saved_focused(cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    draw(cx, window);
    assert_eq!(closed.get(), 1);
    cx.executor().advance_clock(Duration::from_secs(20));
    draw(cx, window);
    assert_eq!(closed.get(), 2);
    assert!(is_saved_focused(cx));
}
