//! Plays crates/component/tests/dialog-presses, the presses that a dialog has to ignore when it has
//! just appeared, and the ones it mustn't.
mod common;

use serde_json::Value;
use sitka_gpui::component::{
    WindowExt as _,
    behavior::{Behavior, Setting},
    button::Button,
    dialog::{AlertDialog, Dialog},
    input::{Input, InputState},
    notification::Notification,
};
use sitka_gpui::test::{TestSupportExt as _, TestWindowExt as _};
use sitka_gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, InputEvent as _,
    KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, Render, TestAppContext, Window, div, point, prelude::*, px, size,
};
use std::{cell::RefCell, path::Path, rc::Rc, time::Duration};

type Log = Rc<RefCell<Vec<String>>>;

/// A page that opens the dialog on the step that says so.
struct Page {
    focus: FocusHandle,
    draft: Entity<InputState>,
    opens: Rc<RefCell<Option<Log>>>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (by_click, by_key) = (self.opens.clone(), self.opens.clone());
        div()
            .id("page")
            .size_full()
            .track_focus(&self.focus)
            .on_click(move |_, window, cx| open_dialog(&by_click, window, cx))
            .on_key_down(move |_, window, cx| open_dialog(&by_key, window, cx))
            .child(Input::new(&self.draft).id("draft"))
    }
}

/// Opens a dialog that says what reaches it. It fills most of the window, so a press in the middle
/// is on it.
fn open_dialog(opens: &Rc<RefCell<Option<Log>>>, window: &mut Window, cx: &mut App) {
    let Some(log) = opens.borrow_mut().take() else {
        return;
    };
    window.open_dialog(cx, move |dialog, _, _| {
        let (press, key) = (log.clone(), log.clone());
        dialog
            .title("Delete this folder?")
            .on_ok(move |_, _, _| {
                key.borrow_mut().push("enter".into());
                false
            })
            .child(
                div()
                    .id("control")
                    .test_support()
                    .h(px(200.))
                    .on_mouse_down(MouseButton::Left, move |event, _, _| {
                        press
                            .borrow_mut()
                            .push(format!("press {}", event.click_count));
                    }),
            )
    });
}

struct Player<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    opens: Rc<RefCell<Option<Log>>>,
    log: Log,
    at: u64,
}

impl<'a> Player<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        cx.update(sitka_gpui::init);
        let opens = Rc::default();
        let (window, _) = common::open_window(cx, Some(size(px(600.), px(500.))), {
            let opens = Rc::clone(&opens);
            |window, cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                cx.new(|cx| Page {
                    focus,
                    draft: cx.new(|cx| InputState::new(window, cx)),
                    opens,
                })
            }
        });
        let mut this = Self {
            cx,
            window: window.into(),
            opens,
            log: Log::default(),
            at: 0,
        };
        this.draw();
        this
    }

    fn draw(&mut self) {
        self.cx
            .update_window(self.window, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }

    /// Lets time pass until `at`, in ms.
    fn wait_until(&mut self, at: u64) {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(at - self.at));
        self.cx.run_until_parked();
        self.at = at;
        self.draw();
    }

    fn send(&mut self, event: PlatformInput) {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_event(event, cx);
            })
            .unwrap();
        self.cx.run_until_parked();
    }

    fn press(&mut self, position: Point<Pixels>, click_count: usize) {
        self.send(
            MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count,
                ..Default::default()
            }
            .to_platform_input(),
        );
    }

    fn release(&mut self, position: Point<Pixels>) {
        self.send(
            MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
        );
    }

    fn key_down(&mut self, key: &str) {
        self.send(
            KeyDownEvent {
                keystroke: Keystroke::parse(key).unwrap(),
                // X11 sends a repeat as a new press.
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
        );
    }

    fn key_up(&mut self, key: &str) {
        self.send(
            KeyUpEvent {
                keystroke: Keystroke::parse(key).unwrap(),
            }
            .to_platform_input(),
        );
    }

    /// Opens the dialog without a press or a key.
    fn open(&mut self) {
        let opens = self.opens.clone();
        *opens.borrow_mut() = Some(self.log.clone());
        self.cx
            .update_window(self.window, |_, window, cx| open_dialog(&opens, window, cx))
            .unwrap();
        self.cx.run_until_parked();
    }

    fn play(&mut self, file: &Value) {
        let name = file["name"].as_str().expect("a name");
        let drawn = file["drawn"].as_u64().expect("when the dialog is drawn");
        let steps = file["steps"].as_array().expect("steps");
        let middle = point(px(300.), px(200.));
        let mut is_drawn = false;
        if file["typing"] == true {
            self.cx
                .update_window(self.window, |_, window, cx| window.click("draft", cx))
                .unwrap();
            // The first key comes long after that click.
            self.wait_until(5000);
            self.at = 0;
        }
        for step in steps {
            let at = step["at"].as_u64().expect("a time");
            if at >= drawn && !is_drawn {
                is_drawn = true;
                if !steps.iter().any(|step| step["opens"] == true) {
                    self.wait_until(drawn);
                    self.open();
                }
                self.wait_until(drawn);
            }
            self.wait_until(at);
            if step["opens"] == true {
                *self.opens.borrow_mut() = Some(self.log.clone());
            }
            let sent = if let Some(count) = step["press"].as_u64() {
                self.press(middle, count as usize);
                format!("press {count}")
            } else if step["release"] == true {
                self.release(middle);
                continue;
            } else if let Some(key) = step["key"].as_str() {
                self.key_down(key);
                key.to_owned()
            } else {
                self.key_up(step["key_up"].as_str().expect("a key"));
                continue;
            };
            let got = self.log.take();
            match step["counts"].as_bool() {
                Some(true) => assert_eq!(got, [sent], "{name}, at {at} ms"),
                Some(false) => assert!(got.is_empty(), "{name}, at {at} ms: {got:?}"),
                None => assert!(at < drawn, "{name}: say whether the step at {at} ms counts"),
            }
        }
        assert!(is_drawn, "{name}: no step after the dialog is drawn");
    }
}

#[sitka_gpui::test]
fn a_new_dialog_ignores_presses_meant_for_something_else(cx: &mut TestAppContext) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../component/tests/dialog-presses");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    files.sort();
    assert!(!files.is_empty());
    for path in files {
        let file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(file["version"], 1, "{path:?}");
        Player::new(cx).play(&file);
    }
}

/// Both clicks of a double click are in the same place, on the page and on what appears there.
#[sitka_gpui::test]
fn a_double_click_neither_confirms_nor_dismisses(cx: &mut TestAppContext) {
    let corner = point(px(20.), px(400.));
    for (own, application, at, stays_open) in [
        (None, None, point(px(300.), px(100.)), true),
        // On the backdrop, whose press closes the dialog.
        (None, None, corner, true),
        // Turned off for the dialog, and for the application.
        (Some(false), None, corner, false),
        (None, Some(false), corner, false),
        (Some(true), Some(false), corner, true),
    ] {
        let mut player = Player::new(cx);
        player.cx.update(|cx| {
            if let Some(application) = application {
                Behavior::global_mut(cx).press_guard = application.into();
            }
        });
        player
            .cx
            .update_window(player.window, |_, window, cx| {
                window.open_dialog(cx, move |dialog: Dialog, _, _| {
                    let dialog = dialog.title("Rename folder");
                    match own {
                        Some(own) => dialog.press_guard(own),
                        None => dialog,
                    }
                })
            })
            .unwrap();
        player.wait_until(100);
        player.press(at, 2);
        player.release(at);
        player.wait_until(700);
        let is_open = player
            .cx
            .update_window(player.window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap();
        assert_eq!(is_open, stays_open, "{own:?} {application:?} {at:?}");
        player.cx.update(|cx| {
            Behavior::global_mut(cx).press_guard = Default::default();
        });
    }
}

/// Enter confirms the dialog and is still down when the focus is back on the button that opened it.
/// Its repeats and its release don't press the button.
#[sitka_gpui::test]
fn a_held_enter_doesnt_open_the_dialog_again(cx: &mut TestAppContext) {
    let log = Log::default();
    cx.update(sitka_gpui::init);
    let (window, _) = common::open_window(cx, Some(size(px(600.), px(500.))), {
        let log = log.clone();
        |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                Asks { focus, log }
            })
        }
    });
    let mut player = Player {
        cx,
        window: window.into(),
        opens: Rc::default(),
        log,
        at: 0,
    };
    player.draw();
    for key in ["tab", "enter"] {
        player.key_down(key);
        player.key_up(key);
        player.draw();
    }
    player.key_down("enter");
    assert_eq!(player.log.take(), ["asked", "confirmed"]);
    for at in [500, 533, 566] {
        player.wait_until(at);
        player.key_down("enter");
    }
    player.key_up("enter");
    player.draw();
    assert!(player.log.take().is_empty());

    // The next press is a new one.
    player.key_down("enter");
    player.key_up("enter");
    assert_eq!(player.log.take(), ["asked"]);
}

struct Asks {
    focus: FocusHandle,
    log: Log,
}

impl Render for Asks {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let log = self.log.clone();
        div().size_full().track_focus(&self.focus).child(
            Button::new("delete")
                .label("Delete")
                .on_click(move |_, window, cx| {
                    log.borrow_mut().push("asked".into());
                    let log = log.clone();
                    window.open_alert_dialog(cx, move |dialog: AlertDialog, _, _| {
                        let log = log.clone();
                        dialog.title("Delete this folder?").on_ok(move |_, _, _| {
                            log.borrow_mut().push("confirmed".into());
                            true
                        })
                    });
                }),
        )
    }
}

struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

/// A sheet and a notification can come up under the second click of a double click too.
#[sitka_gpui::test]
fn a_new_sheet_or_notification_ignores_presses(cx: &mut TestAppContext) {
    cx.update(|cx| {
        sitka_gpui::init(cx);
        cx.set_reduce_motion(true);
    });
    for (guard, waits) in [(None, true), (Some(false), false)] {
        cx.update(|cx| {
            let guard = guard.map_or(Setting::Inherit, Setting::from);
            Behavior::global_mut(cx).press_guard = guard;
        });
        let (window, _) = common::open_window(cx, Some(size(px(800.), px(600.))), |_, cx| {
            cx.new(|_| Empty)
        });
        let window: AnyWindowHandle = window.into();
        let pressed: Rc<RefCell<usize>> = Rc::default();
        let update = |cx: &mut TestAppContext, act: &dyn Fn(&mut Window, &mut App)| {
            cx.update_window(window, |_, window, cx| {
                act(window, cx);
                window.render_frame(cx);
            })
            .unwrap();
            cx.run_until_parked();
        };
        let click = |cx: &mut TestAppContext, id: &'static str| {
            update(cx, &|window, cx| window.click(id, cx));
        };
        let wait = |cx: &mut TestAppContext| {
            cx.background_executor
                .advance_clock(Duration::from_millis(500));
            update(cx, &|_, _| {});
        };

        let count = pressed.clone();
        update(cx, &move |window, cx| {
            let count = count.clone();
            let note = Notification::new()
                .message("Moved to the trash")
                .autohide(false)
                .action(move |_, _, _| {
                    let count = count.clone();
                    let undo = Button::new("undo").label("Undo");
                    undo.on_click(move |_, _, _| *count.borrow_mut() += 1)
                });
            window.push_notification(note, cx);
        });
        update(cx, &|_, _| {});
        click(cx, "undo");
        assert_eq!(*pressed.borrow(), usize::from(!waits), "a notification");
        wait(cx);
        click(cx, "undo");
        assert_eq!(*pressed.borrow(), 1 + usize::from(!waits));

        pressed.replace(0);
        let count = pressed.clone();
        update(cx, &move |window, cx| {
            let count = count.clone();
            window.open_sheet(cx, move |sheet, _, _| {
                let count = count.clone();
                let delete = Button::new("delete").label("Delete");
                sheet.child(delete.on_click(move |_, _, _| *count.borrow_mut() += 1))
            });
        });
        update(cx, &|_, _| {});
        click(cx, "delete");
        assert_eq!(*pressed.borrow(), usize::from(!waits), "a sheet");
        wait(cx);
        click(cx, "delete");
        assert_eq!(*pressed.borrow(), 1 + usize::from(!waits));
    }
}

/// A notification that's pushed again, such as for progress, has been on the screen all the while.
#[sitka_gpui::test]
fn an_updated_notification_takes_presses(cx: &mut TestAppContext) {
    struct Copying;

    cx.update(|cx| {
        sitka_gpui::init(cx);
        cx.set_reduce_motion(true);
    });
    let (window, _) = common::open_window(cx, Some(size(px(800.), px(600.))), |_, cx| {
        cx.new(|_| Empty)
    });
    let canceled: Rc<RefCell<usize>> = Rc::default();
    for percent in 0..10 {
        let count = canceled.clone();
        cx.update_window(window.into(), |_, window, cx| {
            let note = Notification::new()
                .id::<Copying>()
                .message(format!("{percent} %"))
                .action(move |_, _, _| {
                    let count = count.clone();
                    let cancel = Button::new("cancel").label("Cancel");
                    cancel.on_click(move |_, _, _| *count.borrow_mut() += 1)
                });
            window.push_notification(note, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.background_executor
            .advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("cancel", cx);
    })
    .unwrap();
    assert_eq!(*canceled.borrow(), 1);
}
