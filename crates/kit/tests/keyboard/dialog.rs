use super::*;
use sitka_gpui::base::Link;
use sitka_gpui::component::{
    WindowExt as _,
    button::Button,
    checkbox::Checkbox,
    dialog::{AlertDialog, Confirm, Dialog, DialogAction, DialogClose, DialogFooter},
    input::{Input, InputState, NumberInput},
    radio::Radio,
    slider::{Slider, SliderState},
    switch::Switch,
    text::TextView,
    time_field::{TimeField, TimeFieldState},
};
use sitka_gpui::test::TestSupportExt as _;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// A dialog that asks before it deletes, with the kit's own buttons.
fn ask_to_delete(window: &mut Window, cx: &mut App, log: &Log) {
    let log = log.clone();
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let (ok, cancel) = (log.clone(), log.clone());
        dialog
            .title("Delete this folder?")
            .confirm()
            .ok_text("Delete")
            .on_ok(move |_, _, _| {
                say(&ok, "delete");
                true
            })
            .on_cancel(move |_, _, _| {
                say(&cancel, "cancel");
                true
            })
    });
}

fn open_dialog(
    cx: &mut TestAppContext,
    open_it: impl Fn(&mut Window, &mut App, &Log) + 'static,
) -> (AnyWindowHandle, Log) {
    let log = Log::default();
    let window = open(cx, |_, _| div().size_full());
    cx.update_window(window, |_, window, cx| open_it(window, cx, &log))
        .unwrap();
    settle(cx, window);
    (window, log)
}

fn is_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, _| window.try_find("dialog").is_some())
        .unwrap()
}

#[sitka_gpui::test]
fn enter_or_space_on_cancel_cancels(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let (window, log) = open_dialog(cx, ask_to_delete);
        press(cx, window, &["tab"]);
        cx.update_window(window, |_, window, _| {
            assert_eq!(window.find("cancel").focused(), Some(true));
        })
        .unwrap();

        press(cx, window, &[key]);

        assert_eq!(*log.borrow(), ["cancel"], "{key}");
        assert!(!is_open(cx, window), "{key}");
    }
}

#[sitka_gpui::test]
fn enter_confirms_from_the_dialog_and_from_its_ok_button(cx: &mut TestAppContext) {
    for keys in [&["enter"][..], &["tab", "tab", "enter"][..]] {
        let (window, log) = open_dialog(cx, ask_to_delete);
        press(cx, window, keys);

        assert_eq!(*log.borrow(), ["delete"], "{keys:?}");
        assert!(!is_open(cx, window), "{keys:?}");
    }
}

/// The button inside a dialog's part has no click handler, so its key presses the part.
#[sitka_gpui::test]
fn a_key_on_a_button_inside_a_dialog_part_presses_the_part(cx: &mut TestAppContext) {
    for (keys, expected) in [
        (&["tab", "enter"][..], "cancel"),
        (&["tab", "space"][..], "cancel"),
        (&["tab", "tab", "enter"][..], "save"),
        (&["tab", "tab", "space"][..], "save"),
    ] {
        let (window, log) = open_dialog(cx, |window, cx, log| {
            let log = log.clone();
            window.open_dialog(cx, move |dialog, _, _| {
                let (ok, cancel) = (log.clone(), log.clone());
                dialog
                    .title("Rename folder")
                    .close_button(false)
                    .on_ok(move |_, _, _| {
                        say(&ok, "save");
                        true
                    })
                    .on_cancel(move |_, _, _| {
                        say(&cancel, "cancel");
                        true
                    })
                    .footer(
                        DialogFooter::new()
                            .child(DialogClose::new().child(Button::new("back").label("Back")))
                            .child(DialogAction::new().child(Button::new("save").label("Save"))),
                    )
            });
        });
        press(cx, window, keys);

        assert_eq!(*log.borrow(), [expected], "{keys:?}");
        assert!(!is_open(cx, window), "{keys:?}");
    }
}

/// Enter does what the focused control says, and the dialog stays open.
#[sitka_gpui::test]
fn enter_on_a_control_in_a_dialog_presses_the_control(cx: &mut TestAppContext) {
    let (window, log) = open_dialog(cx, |window, cx, log| {
        let log = log.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let (ok, link, more) = (log.clone(), log.clone(), log.clone());
            dialog
                .title("Rename folder")
                .close_button(false)
                .on_ok(move |_, _, _| {
                    say(&ok, "confirm");
                    true
                })
                .child(
                    Link::new("help")
                        .child("Help")
                        .on_activate(move |_, _, _| say(&link, "help")),
                )
                .child(
                    Button::new("more")
                        .label("More")
                        .on_click(move |_, _, _| say(&more, "more")),
                )
        });
    });
    press(cx, window, &["tab", "enter", "tab", "enter"]);

    assert_eq!(*log.borrow(), ["help", "more"]);
    assert!(is_open(cx, window));
}

#[sitka_gpui::test]
fn a_dialogs_trigger_opens_it_from_the_keyboard(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let window = open(cx, |_, cx| {
            div()
                .child(
                    Dialog::new(cx)
                        .trigger(Button::new("rename").label("Rename"))
                        .title("Rename folder"),
                )
                .child(
                    AlertDialog::new(cx)
                        .trigger(Button::new("delete").label("Delete"))
                        .content(|content, _, _| content.child("Delete this folder?")),
                )
        });
        for trigger in ["rename", "delete"] {
            press(cx, window, &["tab"]);
            cx.update_window(window, |_, window, _| {
                assert_eq!(window.find(trigger).focused(), Some(true));
            })
            .unwrap();
            press(cx, window, &[key]);
            assert!(is_open(cx, window), "{key} on {trigger}");

            // Closing gives the focus back.
            press(cx, window, &["escape"]);
            assert!(!is_open(cx, window));
            cx.update_window(window, |_, window, _| {
                assert_eq!(window.find(trigger).focused(), Some(true));
            })
            .unwrap();
        }
    }
}

/// Enter in any field of a form confirms the dialog. A click on its text doesn't change that.
#[sitka_gpui::test]
fn enter_in_a_form_confirms_the_dialog(cx: &mut TestAppContext) {
    // The time field takes two, one for its hour and one for its minute.
    for tabs in 1..=8 {
        let (window, log) = open_dialog(cx, |window, cx, log| {
            let log = log.clone();
            let name = cx.new(|cx| InputState::new(window, cx));
            let size = cx.new(|cx| InputState::new(window, cx));
            let at = cx.new(|cx| TimeFieldState::new(window, cx));
            let level = cx.new(|_| SliderState::new());
            window.open_dialog(cx, move |dialog, _, _| {
                let ok = log.clone();
                dialog
                    .title("New folder")
                    .close_button(false)
                    .on_ok(move |_, _, _| {
                        say(&ok, "confirm");
                        true
                    })
                    .child(Input::new(&name))
                    .child(NumberInput::new(&size))
                    .child(TimeField::new(&at))
                    .child(Checkbox::new("shared").label("Shared"))
                    .child(Switch::new("pinned").label("Pinned"))
                    .child(Radio::new("local").label("On this computer"))
                    .child(Slider::new(&level))
            });
        });
        for _ in 0..tabs {
            press(cx, window, &["tab"]);
        }
        press(cx, window, &["enter"]);
        assert_eq!(*log.borrow(), ["confirm"], "after {tabs} tabs");
    }

    let (window, log) = open_dialog(cx, |window, cx, log| {
        let log = log.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let ok = log.clone();
            dialog
                .title("Read me")
                .on_ok(move |_, _, _| {
                    say(&ok, "confirm");
                    true
                })
                .child(
                    div()
                        .id("text")
                        .test_support()
                        .child(TextView::markdown("body", "Some *text*")),
                )
        });
    });
    cx.update_window(window, |_, window, cx| {
        window.within("dialog").click("text", cx);
    })
    .unwrap();
    press(cx, window, &["enter"]);
    assert_eq!(*log.borrow(), ["confirm"]);
}

/// An application's own handler for the dialog's action, around a field and a button.
#[sitka_gpui::test]
fn an_applications_confirm_handler_hears_only_the_field(cx: &mut TestAppContext) {
    for (keys, expected) in [
        (&["tab", "enter"][..], "save"),
        (&["tab", "tab", "enter"][..], "back"),
    ] {
        let (window, log) = open_dialog(cx, |window, cx, log| {
            let log = log.clone();
            let key = cx.new(|cx| InputState::new(window, cx));
            window.open_dialog(cx, move |dialog, _, _| {
                let (save, back) = (log.clone(), log.clone());
                dialog.title("Key").close_button(false).child(
                    div()
                        .on_action(move |_: &Confirm, _, _| say(&save, "save"))
                        .child(Input::new(&key))
                        .child(
                            Button::new("back")
                                .label("Back")
                                .on_click(move |_, _, _| say(&back, "back")),
                        ),
                )
            });
        });
        press(cx, window, keys);
        assert_eq!(*log.borrow(), [expected], "{keys:?}");
        assert!(is_open(cx, window));
    }
}

/// What the user types right after they answer a dialog goes where they were typing before.
#[sitka_gpui::test]
fn answering_a_dialog_gives_the_focus_back_at_once(cx: &mut TestAppContext) {
    for keys in [
        &["enter"][..],
        &["escape"][..],
        &["tab", "tab", "enter"][..],
    ] {
        let log = Log::default();
        let window = open_with(cx, |window, cx| {
            let draft = cx.new(|cx| InputState::new(window, cx));
            move |_, _| Input::new(&draft).id("draft")
        });
        press(cx, window, &["tab"]);
        cx.update_window(window, |_, window, cx| ask_to_delete(window, cx, &log))
            .unwrap();
        settle(cx, window);
        cx.update_window(window, |_, window, cx| {
            for key in keys {
                window.press(key, cx);
            }
            window.input("hi", cx);
            assert_eq!(window.find("draft").value(), Some("hi"), "{keys:?}");
        })
        .unwrap();
        assert_eq!(log.borrow().len(), 1, "{keys:?}");
    }
}

/// A checkbox's label can hold a link, and text can hold a code block with a Copy button.
#[sitka_gpui::test]
fn a_button_inside_a_field_keeps_enter(cx: &mut TestAppContext) {
    for field in ["checkbox", "radio", "text"] {
        let pressed = Arc::new(AtomicUsize::new(0));
        let (window, log) = open_dialog(cx, {
            let pressed = pressed.clone();
            move |window, cx, log| {
                let (log, pressed) = (log.clone(), pressed.clone());
                window.open_dialog(cx, move |dialog, _, _| {
                    let (ok, pressed) = (log.clone(), pressed.clone());
                    let link = move || {
                        let pressed = pressed.clone();
                        Link::new("terms")
                            .child("the terms")
                            .on_activate(move |_, _, _| _ = pressed.fetch_add(1, Ordering::SeqCst))
                    };
                    dialog
                        .title("Sign up")
                        .close_button(false)
                        .on_ok(move |_, _, _| {
                            say(&ok, "confirm");
                            true
                        })
                        .child(match field {
                            "checkbox" => Checkbox::new("agree").child(link()).into_any_element(),
                            "radio" => Radio::new("agree").child(link()).into_any_element(),
                            _ => TextView::markdown("body", "```sh\nls\n```")
                                .code_block_actions(move |_, _, _| link())
                                .into_any_element(),
                        })
                });
            }
        });
        // Text takes no Tab stop, and the others come before what's inside them.
        let tabs = if field == "text" { 1 } else { 2 };
        for _ in 0..tabs {
            press(cx, window, &["tab"]);
        }
        press(cx, window, &["enter"]);
        assert!(log.borrow().is_empty(), "{field}: {:?}", log.borrow());
        assert_eq!(pressed.load(Ordering::SeqCst), 1, "{field}");
        assert!(is_open(cx, window), "{field}");
    }
}

/// A server took longer to answer than the kit waits for.
#[sitka_gpui::test]
fn a_dialog_that_opens_late_can_say_that_a_key_opened_it(cx: &mut TestAppContext) {
    for by_key in [false, true] {
        let log = Log::default();
        let window = open(cx, |_, _| div().size_full());
        cx.update_window(window, |_, window, cx| {
            let log = log.clone();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let log = log.clone();
                dialog
                    .title("Delete this folder?")
                    .opened_by_key(by_key)
                    .on_ok(move |_, _, _| {
                        say(&log, "delete");
                        true
                    })
            });
            window.render_frame(cx);
            window.press("enter", cx);
        })
        .unwrap();
        assert_eq!(log.borrow().len(), usize::from(by_key));
    }
}
