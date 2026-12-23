use super::*;
use sitka_gpui::{
    KeyBinding, actions,
    component::{Disableable as _, WindowExt as _, button::Button, image_viewer::ImageViewerItem},
};

actions!(focus_test, [Indent]);

/// Clicking an empty place takes the focus from every control. The keyboard still finds its way
/// back.
#[sitka_gpui::test]
fn tab_reaches_a_control_when_nothing_has_the_focus(cx: &mut TestAppContext) {
    let window = open(cx, |_, _| {
        div()
            .child(Button::new("back").label("Back"))
            .child(Button::new("next").label("Next"))
    });
    for (key, id) in [("tab", "back"), ("shift-tab", "next")] {
        cx.update_window(window, |_, window, cx| window.blur(cx))
            .unwrap();
        press(cx, window, &[key]);
        cx.update_window(window, |_, window, _| {
            assert_eq!(window.find(id).focused(), Some(true), "{key}");
        })
        .unwrap();
    }
}

/// An application such as a drawing canvas may use Tab for itself.
#[sitka_gpui::test]
fn an_applications_own_tab_comes_first(cx: &mut TestAppContext) {
    let log = Log::default();
    let window = open(cx, |_, _| Button::new("back").label("Back"));
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new("tab", Indent, None)]);
        let log = log.clone();
        cx.on_action(move |_: &Indent, _| say(&log, "indent"));
    });
    cx.update_window(window, |_, window, cx| window.blur(cx))
        .unwrap();
    press(cx, window, &["tab"]);
    assert_eq!(*log.borrow(), ["indent"]);
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("back").focused(), Some(false));
    })
    .unwrap();
}

/// Without the focus, a dialog wouldn't hear Escape.
#[sitka_gpui::test]
fn the_keys_stay_in_a_dialog_when_its_button_is_disabled(cx: &mut TestAppContext) {
    let log = Log::default();
    let window = open(cx, |_, _| div());
    cx.update_window(window, |_, window, cx| {
        let log = log.clone();
        let sent = Rc::new(RefCell::new(false));
        window.open_dialog(cx, move |dialog, _, _| {
            let (ok, click, send) = (log.clone(), log.clone(), sent.clone());
            dialog
                .title("Send the report?")
                .on_ok(move |_, _, _| {
                    say(&ok, "ok");
                    true
                })
                .child(
                    Button::new("send")
                        .label("Send")
                        .disabled(*sent.borrow())
                        .on_click(move |_, window, _| {
                            say(&click, "send");
                            *send.borrow_mut() = true;
                            window.refresh();
                        }),
                )
        });
    })
    .unwrap();
    settle(cx, window);
    focus_with_tab(cx, window, "send");
    hold(cx, window, "enter");
    assert_eq!(*log.borrow(), ["send"], "the same Enter doesn't answer it");
    press(cx, window, &["escape"]);
    cx.update_window(window, |_, window, cx| {
        assert!(!window.has_active_dialog(cx));
    })
    .unwrap();
}

/// The button to the next image is disabled at the last one.
#[sitka_gpui::test]
fn the_keys_stay_in_an_image_viewer_at_its_last_image(cx: &mut TestAppContext) {
    let window = open(cx, |_, _| div());
    cx.update_window(window, |_, window, cx| {
        let items = ["a.png", "b.png"].map(ImageViewerItem::new);
        window.open_image_viewer(items, 0, cx);
    })
    .unwrap();
    settle(cx, window);
    focus_with_tab(cx, window, "image-viewer-next");
    press(cx, window, &["enter"]);
    cx.update_window(window, |_, window, _| {
        let place = window.find("image-viewer-stage").label().map(String::from);
        assert_eq!(place.as_deref(), Some("Image 2 of 2"));
        assert_eq!(window.find("image-viewer").focused(), Some(true));
    })
    .unwrap();
    press(cx, window, &["escape"]);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("image-viewer").is_none());
    })
    .unwrap();
}

/// Presses Tab until the control called `id` has the focus.
fn focus_with_tab(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    for _ in 0..9 {
        press(cx, window, &["tab"]);
        let focused = cx.update_window(window, |_, window, _| window.find(id).focused());
        if focused.unwrap() == Some(true) {
            return;
        }
    }
    panic!("Tab doesn't reach {id}");
}
